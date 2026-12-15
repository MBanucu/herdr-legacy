//! Per-pane capture of the active native Freebuff chat.
//!
//! Process detection only tells us that a pane runs Freebuff. The active chat
//! id comes from the resolver in [`crate::freebuff_session`], which needs the
//! full foreground job (the Node launcher and the native `freebuff` child) and
//! the real process working directory. Resolution is expensive compared to a
//! detection tick, and a chat can change without the PID set changing (`/new`),
//! so the pane keeps a small cache and refreshes it on a throttle.
//!
//! The cache remembers the foreground PID set, the last emitted chat id, and
//! the last Freebuff terminal title. A PID-set change or detection reset forces
//! a fresh resolution; otherwise the resolver runs at most once per
//! [`FREEBUFF_CAPTURE_REFRESH_INTERVAL`] while Freebuff is the detected agent.
//! Resolver misses leave the persisted session alone: only a successfully
//! resolved, changed chat id produces a set event.
//!
//! `/new` creates a chat directory lazily on the next log write, so the
//! resolver alone still returns the previous chat during that window. Freebuff
//! emits an OSC terminal title (`Freebuff: <submitted draft>`) on every submit,
//! including `/new` and its aliases. When that new-chat title appears, the pane
//! clears the native Freebuff session and suppresses the unchanged previous
//! chat until a different chat id or fresh activity in a previously seen chat
//! resolves. Stopping Herdr in the transient window therefore restores a shell
//! instead of silently resuming the wrong chat.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::mpsc;
use tracing::warn;

use crate::detect::{self, Agent};
use crate::events::AppEvent;
use crate::freebuff_session::{
    freebuff_title_starts_new_chat, resolve_active_chat_for_pane, ActiveFreebuffChat,
};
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

/// Snapshot of a chat log's size and mtime, used to tell an unchanged stale
/// chat from one that gained fresh activity (for example after `/history`
/// resumed the older chat following a `/new`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct ChatLogFingerprint {
    len: u64,
    modified: Option<SystemTime>,
}

fn chat_log_fingerprint(chat_dir: &Path) -> Option<ChatLogFingerprint> {
    let metadata = std::fs::metadata(chat_dir.join("log.jsonl")).ok()?;
    Some(ChatLogFingerprint {
        len: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

/// Chats that were active when a `/new` title was observed and must not be
/// emitted again until they change on disk or a different chat resolves.
#[derive(Debug, Default)]
struct PendingNewChat {
    stale: BTreeMap<String, Option<ChatLogFingerprint>>,
}

/// Cache and throttle state for one pane's native Freebuff capture.
#[derive(Debug, Default)]
pub(super) struct NativeFreebuffCapture {
    key: Option<FreebuffForegroundKey>,
    last_chat: Option<ActiveFreebuffChat>,
    last_title: Option<String>,
    pending_new_chat_title: bool,
    pending_new_chat: Option<PendingNewChat>,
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

    /// Observe the terminal title on every detection tick, including ticks
    /// where the resolver is still throttled. Returns true while a `/new` title
    /// transition still needs to be latched into the pending window, so a fast
    /// `/new` followed by a prompt or stop cannot fall between refresh attempts.
    fn observe_title(&mut self, title: Option<&str>) -> bool {
        if self.last_title.as_deref() != title {
            if title.is_some_and(freebuff_title_starts_new_chat) {
                self.pending_new_chat_title = true;
            }
            self.last_title = title.map(str::to_owned);
        }
        self.pending_new_chat_title
    }

    /// Adopt the current foreground job and terminal title. Returns true when
    /// the title newly transitions to a Freebuff `/new` submission for the same
    /// foreground job. A differing PID set invalidates the remembered chat,
    /// pending window, and prior title: a replacement process must not be
    /// affected by a leftover title from the previous process.
    fn observe_job(&mut self, key: FreebuffForegroundKey, title: Option<&str>) -> bool {
        let title = title.map(str::to_owned);
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.last_chat = None;
            self.pending_new_chat = None;
            self.pending_new_chat_title = false;
            self.last_title = title;
            return false;
        }
        let title_edge = title.as_deref().is_some_and(freebuff_title_starts_new_chat)
            && self.last_title.as_deref() != title.as_deref();
        self.last_title = title;
        let new_chat_submission = self.pending_new_chat_title || title_edge;
        self.pending_new_chat_title = false;
        new_chat_submission
    }

    /// Begin the `/new` transient window, remembering old chats and their log
    /// fingerprints so unchanged stale data cannot be re-emitted.
    fn begin_new_chat(&mut self, resolved: Option<&ActiveFreebuffChat>) {
        let mut stale = self
            .pending_new_chat
            .take()
            .map(|pending| pending.stale)
            .unwrap_or_default();
        if let Some(previous) = self.last_chat.take() {
            stale.insert(
                previous.chat_id.clone(),
                chat_log_fingerprint(&previous.chat_dir),
            );
        }
        if let Some(chat) = resolved {
            stale.insert(chat.chat_id.clone(), chat_log_fingerprint(&chat.chat_dir));
        }
        self.pending_new_chat = Some(PendingNewChat { stale });
    }

    /// Convert one resolver result into the session ref that should be emitted,
    /// or `None` when the result is missing, malformed, suppressed during a
    /// `/new` window, or unchanged.
    fn note_resolution(
        &mut self,
        chat: Option<&ActiveFreebuffChat>,
    ) -> Option<crate::agent_resume::AgentSessionRef> {
        let chat = chat?;
        if let Some(pending) = self.pending_new_chat.as_ref() {
            if let Some(stale_fingerprint) = pending.stale.get(&chat.chat_id) {
                if chat_log_fingerprint(&chat.chat_dir) == *stale_fingerprint {
                    return None;
                }
            }
        }
        self.pending_new_chat = None;
        if self.last_chat.as_ref().map(|chat| &chat.chat_id) == Some(&chat.chat_id) {
            return None;
        }
        let session_ref = crate::agent_resume::AgentSessionRef::id(chat.chat_id.clone())?;
        self.last_chat = Some(chat.clone());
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

async fn send_native_freebuff_session_event(
    pane_id: PaneId,
    session_ref: Option<crate::agent_resume::AgentSessionRef>,
    state_events: &mpsc::Sender<AppEvent>,
) {
    if let Err(err) = state_events
        .send(AppEvent::NativeFreebuffSessionResolved {
            pane_id,
            session_ref,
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

/// Resolve a Freebuff job's active chat, update the cache, and emit an app event
/// when the chat changed or a `/new` window cleared the stale chat. Production
/// callers pass `None` as the config-dir override so the resolver honors
/// `FREEBUFF_CONFIG_DIR` or the default.
pub(super) async fn publish_freebuff_chat_for_job(
    pane_id: PaneId,
    job: &ForegroundJob,
    cwd: &Path,
    config_dir_override: Option<&Path>,
    terminal_title: Option<&str>,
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
    let new_chat_submission = capture.observe_job(key, terminal_title);
    let chat = resolve_active_chat_for_pane(cwd, config_dir_override, job);
    if new_chat_submission {
        let already_switched = match (capture.last_chat.as_ref(), chat.as_ref()) {
            (Some(previous), Some(resolved)) => previous.chat_id != resolved.chat_id,
            _ => false,
        };
        if !already_switched {
            capture.begin_new_chat(chat.as_ref());
            send_native_freebuff_session_event(pane_id, None, state_events).await;
            return;
        }
    }
    let Some(session_ref) = capture.note_resolution(chat.as_ref()) else {
        return;
    };

    send_native_freebuff_session_event(pane_id, Some(session_ref), state_events).await;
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
    terminal_title: Option<&str>,
    capture: &mut NativeFreebuffCapture,
    state_events: &mpsc::Sender<AppEvent>,
) {
    if active_agent != Some(Agent::Freebuff) {
        capture.reset();
        return;
    }
    if shell_pid == 0 {
        return;
    }
    let new_chat_title = capture.observe_title(terminal_title);
    if !capture.should_attempt(now, force || new_chat_title) {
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

    publish_freebuff_chat_for_job(
        pane_id,
        &job,
        &cwd,
        None,
        terminal_title,
        capture,
        state_events,
    )
    .await;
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

    #[derive(Debug, PartialEq, Eq)]
    enum CapturedSessionEvent {
        Set(String),
        Cleared,
    }

    fn received_capture_event(
        receiver: &mut mpsc::Receiver<AppEvent>,
    ) -> Option<CapturedSessionEvent> {
        match receiver.try_recv() {
            Ok(AppEvent::NativeFreebuffSessionResolved {
                session_ref: Some(session_ref),
                ..
            }) => Some(CapturedSessionEvent::Set(session_ref.value)),
            Ok(AppEvent::NativeFreebuffSessionResolved {
                session_ref: None, ..
            }) => Some(CapturedSessionEvent::Cleared),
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
    fn pid_set_change_resets_remembered_chat_and_ignores_leftover_new_chat_title() {
        let mut capture = NativeFreebuffCapture::default();
        let key_one = FreebuffForegroundKey::from_job(&freebuff_job(100, 101));
        assert!(!capture.observe_job(key_one, Some("Freebuff: /new")));
        let first = chat("chat");
        assert!(capture.note_resolution(Some(&first)).is_some());

        let key_two = FreebuffForegroundKey::from_job(&freebuff_job(200, 201));
        assert!(
            !capture.observe_job(key_two, Some("Freebuff: /new")),
            "a replacement process must not treat a leftover title as a new /new"
        );
        assert!(
            capture.note_resolution(Some(&first)).is_some(),
            "a replacement Freebuff process must report its chat again"
        );

        let key_three = FreebuffForegroundKey::from_job(&freebuff_job(300, 301));
        assert!(!capture.observe_job(key_three.clone(), Some("Freebuff: hello")));
        assert!(
            capture.observe_job(key_three, Some("Freebuff: /new")),
            "a title transition on the same job is a new-chat signal"
        );
    }

    #[test]
    fn title_edge_is_latched_across_throttled_ticks_and_prompt_title_changes() {
        let mut capture = NativeFreebuffCapture::default();
        let key = FreebuffForegroundKey::from_job(&freebuff_job(100, 101));

        assert!(!capture.observe_job(key.clone(), Some("Freebuff: hello")));
        assert!(!capture.observe_title(Some("Freebuff: hello")));

        assert!(
            capture.observe_title(Some("Freebuff: /new")),
            "a /new title must be observed between resolver refresh attempts"
        );
        assert!(
            capture.observe_title(Some("Freebuff: follow up")),
            "a later prompt title must not discard the latched /new signal"
        );
        assert!(
            capture.observe_job(key, Some("Freebuff: follow up")),
            "the latched signal is consumed when the same job resolves"
        );
        assert!(!capture.observe_title(Some("Freebuff: follow up")));

        let replacement = FreebuffForegroundKey::from_job(&freebuff_job(200, 201));
        assert!(
            capture.observe_title(Some("Freebuff: /new")),
            "a leftover title may force one probe for the replacement process"
        );
        assert!(
            !capture.observe_job(replacement.clone(), Some("Freebuff: /new")),
            "a leftover /new title on a replacement process is not an edge"
        );
        assert!(!capture.observe_title(Some("Freebuff: /new")));
        assert!(!capture.observe_job(replacement, Some("Freebuff: /new")));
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

        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), None, &mut capture, &tx)
            .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(first_chat.to_string()))
        );

        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), None, &mut capture, &tx)
            .await;
        assert!(received_capture_event(&mut rx).is_none(), "duplicate chat");

        let second_chat = "2026-12-15T04-12-11.102Z";
        write_log(
            &config,
            &cwd,
            second_chat,
            native_pid,
            "2026-12-15T04:12:12.000Z",
        );
        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), None, &mut capture, &tx)
            .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(second_chat.to_string()))
        );

        fs::remove_dir_all(config.join("projects")).expect("remove chat data");
        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), None, &mut capture, &tx)
            .await;
        assert!(
            received_capture_event(&mut rx).is_none(),
            "missing resolver data must be ignored"
        );

        publish_freebuff_chat_for_job(
            pane_id,
            &shell_job(launcher_pid),
            &cwd,
            Some(&config),
            None,
            &mut capture,
            &tx,
        )
        .await;
        assert!(
            received_capture_event(&mut rx).is_none(),
            "non-Freebuff jobs must be ignored"
        );
    }

    #[tokio::test]
    async fn new_chat_title_clears_stale_chat_until_new_log_arrives() {
        let temp = TestDir::new("new-window");
        let config = temp.path().join("config");
        let cwd = temp.path().join("workspace").join("alpha");
        fs::create_dir_all(&cwd).expect("create cwd");
        fs::create_dir_all(&config).expect("create config");
        let native_pid = std::process::id();
        let launcher_pid = native_pid.saturating_add(1);
        let job = freebuff_job(launcher_pid, native_pid);
        let old_chat = "2026-12-15T04-11-45.643Z";
        write_log(
            &config,
            &cwd,
            old_chat,
            native_pid,
            "2026-12-15T04:11:46.000Z",
        );

        let pane_id = PaneId::from_raw(43);
        let (tx, mut rx) = mpsc::channel(8);
        let mut capture = NativeFreebuffCapture::default();

        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: hello"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(old_chat.to_string()))
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: hello"),
            &mut capture,
            &tx,
        )
        .await;
        assert!(received_capture_event(&mut rx).is_none(), "same chat");

        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /new"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Cleared),
            "the /new title must clear the stale captured chat"
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /new"),
            &mut capture,
            &tx,
        )
        .await;
        assert!(
            received_capture_event(&mut rx).is_none(),
            "unchanged stale chat must stay suppressed and clear only once"
        );

        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: follow up"),
            &mut capture,
            &tx,
        )
        .await;
        assert!(
            received_capture_event(&mut rx).is_none(),
            "submitting the next prompt must not re-capture the stale chat before its log writes"
        );

        let new_chat = "2026-12-15T04-12-11.102Z";
        write_log(
            &config,
            &cwd,
            new_chat,
            native_pid,
            "2026-12-15T04:12:12.000Z",
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: follow up"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(new_chat.to_string()))
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: follow up"),
            &mut capture,
            &tx,
        )
        .await;
        assert!(
            received_capture_event(&mut rx).is_none(),
            "the new chat must still be deduplicated"
        );
    }

    #[tokio::test]
    async fn new_chat_alias_with_existing_new_log_switches_without_clearing_it() {
        let temp = TestDir::new("new-already-written");
        let config = temp.path().join("config");
        let cwd = temp.path().join("workspace").join("alpha");
        fs::create_dir_all(&cwd).expect("create cwd");
        fs::create_dir_all(&config).expect("create config");
        let native_pid = std::process::id();
        let launcher_pid = native_pid.saturating_add(1);
        let job = freebuff_job(launcher_pid, native_pid);
        let old_chat = "old-chat";
        let new_chat = "new-chat";
        write_log(
            &config,
            &cwd,
            old_chat,
            native_pid,
            "2026-12-15T04:11:46.000Z",
        );
        write_log(
            &config,
            &cwd,
            new_chat,
            native_pid,
            "2026-12-15T04:12:46.000Z",
        );

        let pane_id = PaneId::from_raw(44);
        let (tx, mut rx) = mpsc::channel(8);
        let mut capture = NativeFreebuffCapture::default();
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: old prompt"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(new_chat.to_string())),
            "resolver pick starts on the newest chat in this fixture"
        );

        // Rewrite the old chat as the only current-pid log, capture it, then
        // simulate `/new hello` having already written the new chat log.
        fs::remove_dir_all(config.join("projects")).expect("reset project");
        write_log(
            &config,
            &cwd,
            old_chat,
            native_pid,
            "2026-12-15T04:11:46.000Z",
        );
        let mut capture = NativeFreebuffCapture::default();
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: old prompt"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(old_chat.to_string()))
        );

        write_log(
            &config,
            &cwd,
            new_chat,
            native_pid,
            "2026-12-15T04:12:46.000Z",
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /clear new prompt"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(new_chat.to_string())),
            "a /new prompt that already wrote its chat log should switch directly"
        );
    }

    #[tokio::test]
    async fn new_chat_pending_allows_reactivated_old_chat_after_fresh_log_activity() {
        let temp = TestDir::new("new-history-resume");
        let config = temp.path().join("config");
        let cwd = temp.path().join("workspace").join("alpha");
        fs::create_dir_all(&cwd).expect("create cwd");
        fs::create_dir_all(&config).expect("create config");
        let native_pid = std::process::id();
        let launcher_pid = native_pid.saturating_add(1);
        let job = freebuff_job(launcher_pid, native_pid);
        let old_chat = "2026-12-15T04-11-45.643Z";
        write_log(
            &config,
            &cwd,
            old_chat,
            native_pid,
            "2026-12-15T04:11:46.000Z",
        );

        let pane_id = PaneId::from_raw(45);
        let (tx, mut rx) = mpsc::channel(8);
        let mut capture = NativeFreebuffCapture::default();
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: hello"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(old_chat.to_string()))
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /new"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Cleared)
        );

        // `/history` resuming the older chat appends to its log with the same
        // pid; fresh bytes prove it is active again rather than stale.
        write_log(
            &config,
            &cwd,
            old_chat,
            native_pid,
            "2026-12-15T04:13:00.000Z",
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: history prompt"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(old_chat.to_string()))
        );
    }

    #[tokio::test]
    async fn missing_or_malformed_logs_keep_new_chat_pending_until_valid_log() {
        let temp = TestDir::new("new-invalid");
        let config = temp.path().join("config");
        let cwd = temp.path().join("workspace").join("alpha");
        fs::create_dir_all(&cwd).expect("create cwd");
        fs::create_dir_all(&config).expect("create config");
        let native_pid = std::process::id();
        let launcher_pid = native_pid.saturating_add(1);
        let job = freebuff_job(launcher_pid, native_pid);
        let old_chat = "2026-12-15T04-11-45.643Z";
        write_log(
            &config,
            &cwd,
            old_chat,
            native_pid,
            "2026-12-15T04:11:46.000Z",
        );

        let pane_id = PaneId::from_raw(46);
        let (tx, mut rx) = mpsc::channel(8);
        let mut capture = NativeFreebuffCapture::default();
        publish_freebuff_chat_for_job(pane_id, &job, &cwd, Some(&config), None, &mut capture, &tx)
            .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(old_chat.to_string()))
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /new"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Cleared)
        );

        fs::remove_dir_all(config.join("projects")).expect("remove logs");
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /new"),
            &mut capture,
            &tx,
        )
        .await;
        assert!(received_capture_event(&mut rx).is_none());

        let chats = config.join("projects").join("alpha").join("chats");
        let bad_dir = chats.join("bad-chat");
        fs::create_dir_all(&bad_dir).expect("bad chat dir");
        fs::write(
            bad_dir.join("log.jsonl"),
            "{not json\n{\"pid\":\"not-a-number\"}\n",
        )
        .expect("malformed log");
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /new"),
            &mut capture,
            &tx,
        )
        .await;
        assert!(
            received_capture_event(&mut rx).is_none(),
            "malformed logs cannot end the pending window"
        );

        let new_chat = "2026-12-15T04-12-11.102Z";
        write_log(
            &config,
            &cwd,
            new_chat,
            native_pid,
            "2026-12-15T04:12:12.000Z",
        );
        publish_freebuff_chat_for_job(
            pane_id,
            &job,
            &cwd,
            Some(&config),
            Some("Freebuff: /new"),
            &mut capture,
            &tx,
        )
        .await;
        assert_eq!(
            received_capture_event(&mut rx),
            Some(CapturedSessionEvent::Set(new_chat.to_string()))
        );
    }
}
