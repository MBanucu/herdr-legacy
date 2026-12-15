//! Per-pane capture of the active native Freebuff chat.
//!
//! Process detection only tells us that a pane runs Freebuff. The active chat
//! id comes from the resolver in [`crate::freebuff_session`], which needs the
//! full foreground job (the Node launcher and the native `freebuff` child) and
//! the real process working directory. Resolution is expensive compared to a
//! detection tick, and a chat can change without the PID set changing (`/new`),
//! so the pane keeps a small cache and refreshes it on a throttle.
//!
//! The cache remembers the foreground PID set and the last emitted chat id. A
//! PID-set change or detection reset forces a fresh resolution; otherwise the
//! resolver runs at most once per [`FREEBUFF_CAPTURE_REFRESH_INTERVAL`] while
//! Freebuff is the detected agent. Resolver misses leave the persisted session
//! alone: only a successfully resolved, changed chat id produces an event.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tracing::warn;

use crate::detect::{self, Agent};
use crate::events::AppEvent;
use crate::freebuff_session::resolve_active_chat_for_pane;
use crate::layout::PaneId;
use crate::platform::ForegroundJob;

/// How often a running Freebuff pane re-resolves its active chat while the
/// foreground PID set is unchanged. `/new` creates a chat directory lazily on
/// the next log write, so a short refresh eventually observes the new chat.
pub(super) const FREEBUFF_CAPTURE_REFRESH_INTERVAL: Duration = Duration::from_secs(1);

/// Identity of the foreground job for cache purposes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FreebuffForegroundKey {
    process_group_id: u32,
    pids: Vec<u32>,
}

impl FreebuffForegroundKey {
    pub(super) fn from_job(job: &ForegroundJob) -> Self {
        let mut pids: Vec<u32> = job
            .processes
            .iter()
            .map(|process| process.pid)
            .filter(|pid| *pid != 0)
            .collect();
        pids.sort_unstable();
        pids.dedup();
        Self {
            process_group_id: job.process_group_id,
            pids,
        }
    }
}

/// Cache and throttle state for one pane's native Freebuff capture.
#[derive(Debug, Default)]
pub(super) struct NativeFreebuffCapture {
    key: Option<FreebuffForegroundKey>,
    last_chat_id: Option<String>,
    last_attempt_at: Option<Instant>,
}

impl NativeFreebuffCapture {
    /// Forget all state, for example after a detection reset or after the pane
    /// stopped being a Freebuff pane. The persisted app session is not touched.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether a resolver attempt is due. `force` is used for an agent change or
    /// replacement so a new process is captured immediately.
    pub(super) fn should_attempt(&self, now: Instant, force: bool) -> bool {
        force
            || self.last_attempt_at.is_none_or(|last| {
                now.saturating_duration_since(last) >= FREEBUFF_CAPTURE_REFRESH_INTERVAL
            })
    }

    /// Record that a resolver attempt is starting, whether or not it resolves.
    /// This throttles retries after transient misses and background jobs.
    pub(super) fn mark_attempt(&mut self, now: Instant) {
        self.last_attempt_at = Some(now);
    }

    /// Adopt the current foreground job. A different PID set invalidates the
    /// remembered chat id so the new process reports its own chat even if the
    /// id text happens to match.
    fn observe_job(&mut self, key: FreebuffForegroundKey) {
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.last_chat_id = None;
        }
    }

    /// Convert one resolver result into the session ref that should be emitted,
    /// or `None` when the result is missing, malformed, or unchanged.
    fn note_resolution(
        &mut self,
        chat: Option<&crate::freebuff_session::ActiveFreebuffChat>,
    ) -> Option<crate::agent_resume::AgentSessionRef> {
        let chat = chat?;
        if self.last_chat_id.as_deref() == Some(chat.chat_id.as_str()) {
            return None;
        }
        let session_ref = crate::agent_resume::AgentSessionRef::id(chat.chat_id.clone())?;
        self.last_chat_id = Some(chat.chat_id.clone());
        Some(session_ref)
    }
}

/// Return true only for a foreground job that detection identifies as Freebuff.
fn is_freebuff_job(job: &ForegroundJob) -> bool {
    detect::identify_agent_in_job(job).is_some_and(|(agent, _)| agent == Agent::Freebuff)
}

/// Candidate PIDs for the Freebuff process cwd, in preference order: the agent
/// process named by the probe, native `freebuff` processes, every foreground
/// member, and finally the group leader. Reading the cwd of the actual process
/// keeps `cd`-before-launch and symlinked directories correct; a saved pane cwd
/// may be stale.
fn freebuff_cwd_pids(job: &ForegroundJob, agent_pid: Option<u32>) -> Vec<u32> {
    let mut pids = Vec::with_capacity(job.processes.len() + 2);
    if let Some(pid) = agent_pid {
        pids.push(pid);
    }
    pids.extend(
        job.processes
            .iter()
            .filter(|process| crate::detect::identify_agent(&process.name) == Some(Agent::Freebuff))
            .map(|process| process.pid),
    );
    pids.extend(job.processes.iter().map(|process| process.pid));
    pids.push(job.process_group_id);

    let mut seen = std::collections::BTreeSet::new();
    pids.into_iter()
        .filter(|pid| *pid != 0)
        .filter(|pid| seen.insert(*pid))
        .collect()
}

fn freebuff_cwd_with(
    job: &ForegroundJob,
    agent_pid: Option<u32>,
    mut read_cwd: impl FnMut(u32) -> Option<PathBuf>,
) -> Option<PathBuf> {
    freebuff_cwd_pids(job, agent_pid)
        .into_iter()
        .find_map(|pid| read_cwd(pid).filter(|cwd| cwd.is_absolute()))
}

fn freebuff_cwd(job: &ForegroundJob, agent_pid: Option<u32>) -> Option<PathBuf> {
    freebuff_cwd_with(job, agent_pid, crate::platform::process_cwd)
}

/// Resolve a Freebuff job's active chat, update the cache, and emit an app event
/// when the chat changed. Production callers pass `None` as the config-dir
/// override so the resolver honors `FREEBUFF_CONFIG_DIR` or the default.
pub(super) async fn publish_freebuff_chat_for_job(
    pane_id: PaneId,
    job: &ForegroundJob,
    cwd: &Path,
    config_dir_override: Option<&Path>,
    capture: &mut NativeFreebuffCapture,
    state_events: &mpsc::Sender<AppEvent>,
) {
    if !is_freebuff_job(job) {
        // Non-Freebuff jobs are a normal observation, not an authoritative
        // clear. Keep any previously captured chat and let terminal lifecycle
        // clear it on process exit or replacement.
        return;
    }

    let key = FreebuffForegroundKey::from_job(job);
    capture.observe_job(key);
    let chat = resolve_active_chat_for_pane(cwd, config_dir_override, job);
    let Some(session_ref) = capture.note_resolution(chat.as_ref()) else {
        return;
    };

    if let Err(err) = state_events
        .send(AppEvent::NativeFreebuffSessionResolved {
            pane_id,
            session_ref: Some(session_ref),
        })
        .await
    {
        warn!(
            pane = pane_id.raw(),
            err = %err,
            "failed to deliver native Freebuff session event"
        );
    }
}

/// Refresh the pane's native Freebuff chat on a throttle. This is called from
/// the detection loops and returns without probing the process table when no
/// attempt is due.
#[allow(clippy::too_many_arguments)]
pub(super) async fn refresh_native_freebuff_session(
    pane_id: PaneId,
    shell_pid: u32,
    agent_pid: Option<u32>,
    active_agent: Option<Agent>,
    force: bool,
    now: Instant,
    capture: &mut NativeFreebuffCapture,
    state_events: &mpsc::Sender<AppEvent>,
) {
    if active_agent != Some(Agent::Freebuff) {
        capture.reset();
        return;
    }
    if shell_pid == 0 || !capture.should_attempt(now, force) {
        return;
    }

    capture.mark_attempt(now);
    let Some(job) = detect::foreground_job(shell_pid) else {
        return;
    };
    if !is_freebuff_job(&job) {
        // The detected agent may be held in the background while another job
        // owns the terminal, or a transient probe may be mid-transition.
        return;
    }
    let Some(cwd) = freebuff_cwd(&job, agent_pid) else {
        return;
    };

    publish_freebuff_chat_for_job(pane_id, &job, &cwd, None, capture, state_events).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::platform::ForegroundProcess;

    fn process(pid: u32, name: &str) -> ForegroundProcess {
        ForegroundProcess {
            pid,
            name: name.to_string(),
            argv0: Some(name.to_string()),
            argv: Some(vec![name.to_string()]),
            cmdline: None,
        }
    }

    fn freebuff_job(launcher_pid: u32, native_pid: u32) -> ForegroundJob {
        ForegroundJob {
            process_group_id: launcher_pid,
            processes: vec![
                process(launcher_pid, "node"),
                process(native_pid, "freebuff"),
            ],
        }
    }

    fn shell_job(pid: u32) -> ForegroundJob {
        ForegroundJob {
            process_group_id: pid,
            processes: vec![process(pid, "bash")],
        }
    }

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "herdr-pane-freebuff-{name}-{}-{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_log(config_dir: &Path, cwd: &Path, chat_id: &str, pid: u32, timestamp: &str) {
        let slug = cwd
            .file_name()
            .and_then(|name| name.to_str())
            .expect("cwd basename");
        let chat_dir = config_dir
            .join("projects")
            .join(slug)
            .join("chats")
            .join(chat_id);
        fs::create_dir_all(&chat_dir).expect("create chat dir");
        let line = serde_json::json!({
            "level": "INFO",
            "timestamp": timestamp,
            "pid": pid,
            "hostname": "test",
            "msg": "Main prompt finished"
        });
        fs::write(chat_dir.join("log.jsonl"), format!("{line}\n")).expect("write chat log");
    }

    fn chat(chat_id: &str) -> crate::freebuff_session::ActiveFreebuffChat {
        crate::freebuff_session::ActiveFreebuffChat {
            chat_id: chat_id.to_string(),
            chat_dir: PathBuf::from("/tmp/unused"),
        }
    }

    fn received_session_ref(
        receiver: &mut mpsc::Receiver<AppEvent>,
    ) -> Option<crate::agent_resume::AgentSessionRef> {
        match receiver.try_recv() {
            Ok(AppEvent::NativeFreebuffSessionResolved {
                session_ref: Some(session_ref),
                ..
            }) => Some(session_ref),
            Ok(other) => panic!("unexpected app event: {other:?}"),
            Err(mpsc::error::TryRecvError::Empty) => None,
            Err(err) => panic!("unexpected channel error: {err:?}"),
        }
    }

    #[test]
    fn first_chat_emits_and_same_chat_is_suppressed() {
        let mut capture = NativeFreebuffCapture::default();
        let first = chat("2026-12-15T04-11-45.643Z");

        let session_ref = capture
            .note_resolution(Some(&first))
            .expect("first capture should emit");
        assert_eq!(
            session_ref.kind,
            crate::agent_resume::AgentSessionRefKind::Id
        );
        assert_eq!(session_ref.value, first.chat_id);

        assert!(
            capture.note_resolution(Some(&first)).is_none(),
            "same chat id should not emit a duplicate"
        );

        let second = chat("2026-12-15T04-12-11.102Z");
        let session_ref = capture
            .note_resolution(Some(&second))
            .expect("chat switch should emit");
        assert_eq!(session_ref.value, second.chat_id);
    }

    #[test]
    fn pid_set_change_resets_remembered_chat() {
        let mut capture = NativeFreebuffCapture::default();
        let key_one = FreebuffForegroundKey::from_job(&freebuff_job(100, 101));
        capture.observe_job(key_one);
        let first = chat("chat");
        assert!(capture.note_resolution(Some(&first)).is_some());

        let key_two = FreebuffForegroundKey::from_job(&freebuff_job(200, 201));
        capture.observe_job(key_two);
        assert!(
            capture.note_resolution(Some(&first)).is_some(),
            "a replacement Freebuff process must report its chat again"
        );
    }

    #[test]
    fn resolver_miss_preserves_last_chat_without_emitting() {
        let mut capture = NativeFreebuffCapture::default();
        let first = chat("chat");
        assert!(capture.note_resolution(Some(&first)).is_some());

        assert!(
            capture.note_resolution(None).is_none(),
            "resolver misses must be ignored"
        );
        assert!(
            capture.note_resolution(Some(&first)).is_none(),
            "a miss must not cause the same chat to be re-emitted"
        );
    }

    #[test]
    fn malformed_chat_id_is_ignored() {
        let mut capture = NativeFreebuffCapture::default();

        assert!(capture.note_resolution(Some(&chat("bad\nchat"))).is_none());
        assert!(capture.note_resolution(Some(&chat(""))).is_none());
        assert!(capture.note_resolution(Some(&chat("good-chat"))).is_some());
    }

    #[test]
    fn refresh_is_throttled_until_interval_or_forced() {
        let now = Instant::now();
        let mut capture = NativeFreebuffCapture::default();

        assert!(capture.should_attempt(now, false), "first attempt is due");
        capture.mark_attempt(now);
        assert!(!capture.should_attempt(
            now + FREEBUFF_CAPTURE_REFRESH_INTERVAL - Duration::from_millis(1),
            false
        ));
        assert!(capture.should_attempt(now + FREEBUFF_CAPTURE_REFRESH_INTERVAL, false));
        assert!(
            capture.should_attempt(now + Duration::from_millis(1), true),
            "agent changes force an immediate attempt"
        );

        capture.reset();
        assert!(
            capture.should_attempt(now, false),
            "a detection reset clears the throttle"
        );
    }

    #[test]
    fn cwd_selection_prefers_the_native_freebuff_process() {
        let job = freebuff_job(100, 101);
        let cwd = freebuff_cwd_with(&job, None, |pid| match pid {
            100 => Some(PathBuf::from("/launcher")),
            101 => Some(PathBuf::from("/native")),
            _ => None,
        });
        assert_eq!(cwd.as_deref(), Some(Path::new("/native")));
    }

    #[test]
    fn cwd_selection_prefers_the_probed_agent_pid_and_skips_relative_paths() {
        let job = freebuff_job(100, 101);
        let cwd = freebuff_cwd_with(&job, Some(100), |pid| match pid {
            100 => Some(PathBuf::from("relative")),
            101 => Some(PathBuf::from("/native")),
            _ => None,
        });
        assert_eq!(
            cwd.as_deref(),
            Some(Path::new("/native")),
            "relative agent cwd must fall through to the next foreground process"
        );
    }

    #[test]
    fn non_freebuff_jobs_are_not_capture_targets() {
        assert!(is_freebuff_job(&freebuff_job(100, 101)));
        assert!(!is_freebuff_job(&shell_job(100)));
    }

    #[tokio::test]
    async fn capture_emits_on_new_chats_and_ignores_missing_data() {
        let temp = TestDir::new("events");
        let config = temp.path().join("config");
        let cwd = temp.path().join("workspace").join("alpha");
        fs::create_dir_all(&cwd).expect("create cwd");
        fs::create_dir_all(&config).expect("create config");
        let native_pid = std::process::id();
        let launcher_pid = native_pid.saturating_add(1);
        let job = freebuff_job(launcher_pid, native_pid);
        let first_chat = "2026-12-15T04-11-45.643Z";
        write_log(
            &config,
            &cwd,
            first_chat,
            native_pid,
            "2026-12-15T04:11:46.000Z",
        );

        let pane_id = PaneId::from_raw(42);
        let (tx, mut rx) = mpsc::channel(8);
        let mut capture = NativeFreebuffCapture::default();

        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), &mut capture, &tx).await;
        assert_eq!(
            received_session_ref(&mut rx).map(|session_ref| session_ref.value),
            Some(first_chat.to_string())
        );

        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), &mut capture, &tx).await;
        assert!(received_session_ref(&mut rx).is_none(), "duplicate chat");

        let second_chat = "2026-12-15T04-12-11.102Z";
        write_log(
            &config,
            &cwd,
            second_chat,
            native_pid,
            "2026-12-15T04:12:12.000Z",
        );
        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), &mut capture, &tx).await;
        assert_eq!(
            received_session_ref(&mut rx).map(|session_ref| session_ref.value),
            Some(second_chat.to_string())
        );

        fs::remove_dir_all(config.join("projects")).expect("remove chat data");
        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), &mut capture, &tx).await;
        assert!(
            received_session_ref(&mut rx).is_none(),
            "missing resolver data must be ignored"
        );

        publish_freebuff_chat_for_job(
            pane_id,
            &shell_job(launcher_pid),
            &cwd,
            Some(&config),
            &mut capture,
            &tx,
        )
        .await;
        assert!(
            received_session_ref(&mut rx).is_none(),
            "non-Freebuff jobs must be ignored"
        );
    }
}
