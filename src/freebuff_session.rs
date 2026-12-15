//! Native Freebuff active-chat resolution.
//!
//! Freebuff 0.2.39 stores conversations under
//! `<config_dir>/projects/<basename(cwd)>/chats/<chat-id>/`. The project folder
//! is selected by the basename of the real process cwd (not the full path or
//! git root), so symlinked working directories resolve to the target basename
//! and same-basename projects share one folder. [`FREEBUFF_CONFIG_DIR_ENV_VAR`]
//! overrides the default `~/.config/manicode` config directory when it is an
//! absolute path; a relative override is rejected because Freebuff itself
//! refuses to run with one.
//!
//! A pane's active chat is proven by one of two pieces of evidence from the
//! Freebuff foreground job's PIDs:
//!
//! - On Linux, an open file descriptor to `<chat-dir>/log.jsonl` for one of
//!   those PIDs. Freebuff keeps old log descriptors open after `--continue`
//!   and `/new`, so candidates are ranked by their latest current-PID log
//!   timestamp instead of trusting the first descriptor.
//! - A PID scan of only the project's own `log.jsonl` files, matching log
//!   records whose `pid` belongs to the foreground job. `--continue` writes
//!   startup logs into a new timestamp directory and records the restored chat
//!   id in a `Loaded chat state from chat directory` record before subsequent
//!   logs move to the resumed chat directory; that hint is followed and
//!   validated. Until that hint appears, a startup-preamble-only directory for
//!   a job launched with `--continue <chat-id>` is ignored so a stop/restart
//!   cannot persist the transient directory as the active chat. Other platforms
//!   always use this scan fallback.
//!
//! The native `freebuff` process writes the log records (a Node launcher
//! wrapper does not), so the supplied [`ForegroundJob`] must include the
//! native process PID alongside any wrapper process.
//!
//! Resolution returns `None` for non-Freebuff jobs and ignores missing,
//! unreadable, malformed, stale, other-pane, symlinked, or path-escaping data.
//! Because `/new` creates a chat directory lazily on the next log write, a
//! pane that just ran `/new` has no on-disk signal for the new chat yet; the
//! resolver alone still resolves the previous chat until the first new-chat
//! log record exists. Pane capture therefore watches Freebuff's terminal title
//! lifecycle signal (`Freebuff: /new` and its aliases) and clears/marks the
//! native session pending until a different chat id (or fresh log activity)
//! resolves. [`freebuff_title_starts_new_chat`] and
//! [`freebuff_title_holds_pending_new_chat`] expose that signal to the capture
//! and snapshot layers without scraping the TUI screen.
//!
//! Performance contract: resolution is scoped to the pane cwd's project folder
//! and the foreground job PIDs. It never scans other user projects or
//! auth/live-session files. On Linux the open-fd path reads chat logs only for
//! descriptors pointing into the project's chats directory, and the project
//! scan runs only when no descriptor yields a candidate. Callers should resolve
//! on meaningful events (Freebuff launch/exit, prompt submission, agent state
//! change, chat switch, and before persisting session state) and may cache the
//! result per pane keyed by the foreground PID set; this is not intended for
//! every render or pane tick.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

use crate::detect::{self, Agent};
use crate::platform::ForegroundJob;

pub(crate) const FREEBUFF_CONFIG_DIR_ENV_VAR: &str = "FREEBUFF_CONFIG_DIR";
const DEFAULT_CONFIG_DIR_NAME: &str = "manicode";
const PROJECTS_DIR_NAME: &str = "projects";
const CHATS_DIR_NAME: &str = "chats";
const LOG_FILE_NAME: &str = "log.jsonl";
const LOADED_CHAT_STATE_MSG: &str = "Loaded chat state from chat directory";
const STARTUP_PREAMBLE_MESSAGES: &[&str] = &[
    "Auth token stays in the credentials file (keychain unavailable)",
    "Enhanced CLI fingerprint generated successfully",
    "Removed stale renderer library copies from the temp directory",
    "[chat-runtime] Freebuff session over; holding queued messages until rejoin",
    "Loaded chat state from chat directory",
    "No readable state files in chat directory",
];
const MAX_LOG_LINE_BYTES: usize = 64 * 1024;

/// The resolved active Freebuff chat for one pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActiveFreebuffChat {
    pub chat_id: String,
    pub chat_dir: PathBuf,
}

/// Testable observation of one foreground process's open file paths.
///
/// On Linux the production path fills `open_files` from `/proc/<pid>/fd`;
/// tests and fallback callers can supply fixture paths directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FreebuffProcessObservation {
    pub pid: u32,
    pub open_files: Vec<PathBuf>,
}

#[derive(Deserialize)]
struct LogRecord {
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    msg: Option<String>,
    #[serde(default)]
    data: Option<serde_json::Value>,
}

#[derive(Debug)]
enum LoadedStateHint {
    Valid { chat_id: String, timestamp: String },
    Invalid,
}

#[derive(Debug)]
struct LogEvidence {
    latest_pid_timestamp: Option<String>,
    loaded_hint: Option<LoadedStateHint>,
    has_activity: bool,
}

#[derive(Debug, Clone)]
struct ChatCandidate {
    chat_id: String,
    chat_dir: PathBuf,
    timestamp: String,
    mtime: Option<SystemTime>,
}

impl FreebuffProcessObservation {
    pub(crate) fn from_platform(pid: u32) -> Self {
        Self {
            pid,
            open_files: crate::platform::process_open_file_paths(pid),
        }
    }
}

/// Resolve the active Freebuff chat for a pane using the platform's process
/// observations and the current environment for config-dir selection.
pub(crate) fn resolve_active_chat_for_pane(
    cwd: &Path,
    config_dir_override: Option<&Path>,
    job: &ForegroundJob,
) -> Option<ActiveFreebuffChat> {
    if detect::identify_agent_in_job(job).map(|(agent, _)| agent) != Some(Agent::Freebuff) {
        return None;
    }

    let config_dir = match config_dir_override {
        Some(path) => absolute_config_dir(path)?,
        None => {
            let env_override =
                std::env::var_os(FREEBUFF_CONFIG_DIR_ENV_VAR).filter(|value| !value.is_empty());
            let home = crate::integration::home_dir().ok();
            resolve_config_dir(None, env_override.as_deref(), home.as_deref())?
        }
    };

    let observations: Vec<FreebuffProcessObservation> = job
        .processes
        .iter()
        .map(|process| FreebuffProcessObservation::from_platform(process.pid))
        .collect();

    resolve_active_chat_with_observations(cwd, &config_dir, job, &observations)
}

/// Resolve a Freebuff pane's active chat from an explicit config directory,
/// foreground job, and process open-file observations.
///
/// Returns `None` unless `job` is identified as Freebuff, has at least one
/// foreground PID, and has a readable chat log tied to one of those PIDs.
pub(crate) fn resolve_active_chat_with_observations(
    cwd: &Path,
    config_dir: &Path,
    job: &ForegroundJob,
    observations: &[FreebuffProcessObservation],
) -> Option<ActiveFreebuffChat> {
    if detect::identify_agent_in_job(job).map(|(agent, _)| agent) != Some(Agent::Freebuff) {
        return None;
    }

    let job_pids: BTreeSet<u32> = job
        .processes
        .iter()
        .map(|process| process.pid)
        .filter(|pid| *pid != 0)
        .collect();
    if job_pids.is_empty() {
        return None;
    }

    let (chats_dir, canonical_chats) = project_chats_dir(cwd, config_dir)?;
    let continue_target = freebuff_continue_target(job);

    let mut candidates = candidates_from_observations(
        &chats_dir,
        &canonical_chats,
        observations,
        &job_pids,
        continue_target.as_deref(),
    );
    if candidates.is_empty() {
        candidates = candidates_from_project_scan(
            &chats_dir,
            &canonical_chats,
            &job_pids,
            continue_target.as_deref(),
        );
    }

    select_candidate(candidates).map(|candidate| ActiveFreebuffChat {
        chat_id: candidate.chat_id,
        chat_dir: candidate.chat_dir,
    })
}

const FREEBUFF_TITLE_PREFIX: &str = "Freebuff:";

/// Whether an OSC terminal title emitted by Freebuff is the submission of a
/// `/new` command (including its aliases and `/new <prompt>`).
///
/// Freebuff writes `Freebuff: <submitted draft>` to the terminal title on every
/// prompt submit before rotating the in-memory chat id. That title is the only
/// native lifecycle signal during the lazy `/new` window before the next chat
/// log is written; it is emitted by Freebuff itself rather than scraped from
/// the rendered TUI.
pub(crate) fn freebuff_title_starts_new_chat(title: &str) -> bool {
    freebuff_new_chat_title_parts(title).is_some()
}

/// Whether Freebuff's terminal title still names a bare `/new` submission
/// with no prompt arguments. Persistence uses this conservative check when a
/// stop races ahead of the pane capture task: a bare `/new` leaves the old
/// chat persisted unless its session is withheld, while `/new <prompt>` has a
/// new chat log written for the submitted prompt and must keep normal resume.
pub(crate) fn freebuff_title_holds_pending_new_chat(title: &str) -> bool {
    freebuff_new_chat_title_parts(title).is_some_and(|has_args| !has_args)
}

fn freebuff_new_chat_title_parts(title: &str) -> Option<bool> {
    let draft = title.trim().strip_prefix(FREEBUFF_TITLE_PREFIX)?.trim();
    let rest = draft.strip_prefix('/')?;
    let mut words = rest.split_whitespace();
    let command = words.next()?;
    let is_new_chat = command.eq_ignore_ascii_case("new")
        || command.eq_ignore_ascii_case("n")
        || command.eq_ignore_ascii_case("clear")
        || command.eq_ignore_ascii_case("c")
        || command.eq_ignore_ascii_case("reset");
    is_new_chat.then_some(words.next().is_some())
}

fn resolve_config_dir(
    explicit_override: Option<&Path>,
    env_override: Option<&OsStr>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(path) = explicit_override {
        return absolute_config_dir(path);
    }
    if let Some(value) = env_override.filter(|value| !value.is_empty()) {
        return absolute_config_dir(Path::new(value));
    }
    home.map(|home| home.join(".config").join(DEFAULT_CONFIG_DIR_NAME))
}

fn absolute_config_dir(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return None;
    }
    Some(path.to_path_buf())
}

fn freebuff_continue_target(job: &ForegroundJob) -> Option<String> {
    let mut targets = BTreeSet::new();
    for process in &job.processes {
        let target = process
            .argv
            .as_deref()
            .and_then(|argv| continue_target_from_args(argv.iter().map(String::as_str)))
            .or_else(|| {
                process
                    .cmdline
                    .as_deref()
                    .and_then(|cmdline| continue_target_from_args(cmdline.split_whitespace()))
            });
        if let Some(target) = target {
            targets.insert(target);
        }
    }
    if targets.len() == 1 {
        targets.into_iter().next()
    } else {
        None
    }
}

fn continue_target_from_args<'a>(args: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let value = if arg == "--continue" {
            let value = args.next()?;
            if value.starts_with('-') {
                return None;
            }
            value
        } else if let Some(value) = arg.strip_prefix("--continue=") {
            value
        } else {
            continue;
        };
        if value.is_empty() || value.starts_with('-') || !valid_chat_id(value) {
            return None;
        }
        return crate::agent_resume::AgentSessionRef::id(value)
            .map(|session_ref| session_ref.value);
    }
    None
}

fn project_chats_dir(cwd: &Path, config_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if !cwd.is_absolute() || !config_dir.is_absolute() {
        return None;
    }
    let canonical_cwd = std::fs::canonicalize(cwd).ok()?;
    if !std::fs::metadata(&canonical_cwd).ok()?.is_dir() {
        return None;
    }
    let slug = project_slug(&canonical_cwd)?;

    let canonical_config = std::fs::canonicalize(config_dir).ok()?;
    if !std::fs::metadata(&canonical_config).ok()?.is_dir() {
        return None;
    }

    let projects_dir = config_dir.join(PROJECTS_DIR_NAME);
    let project_dir = projects_dir.join(slug);
    let chats_dir = project_dir.join(CHATS_DIR_NAME);

    let canonical_projects = std::fs::canonicalize(&projects_dir).ok()?;
    if canonical_projects != canonical_config.join(PROJECTS_DIR_NAME) {
        return None;
    }
    let canonical_project = std::fs::canonicalize(&project_dir).ok()?;
    if canonical_project != canonical_projects.join(slug) {
        return None;
    }
    let canonical_chats = std::fs::canonicalize(&chats_dir).ok()?;
    if canonical_chats != canonical_project.join(CHATS_DIR_NAME) {
        return None;
    }
    if !std::fs::metadata(&canonical_chats).ok()?.is_dir() {
        return None;
    }

    Some((chats_dir, canonical_chats))
}

fn project_slug(cwd: &Path) -> Option<&str> {
    let name = cwd.file_name()?.to_str()?;
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    if name.chars().any(|ch| matches!(ch, '/' | '\\' | '\0')) {
        return None;
    }
    Some(name)
}

fn valid_chat_id(chat_id: &str) -> bool {
    if chat_id.is_empty() || chat_id == "." || chat_id == ".." {
        return false;
    }
    if chat_id.contains('/') || chat_id.contains('\\') || chat_id.contains('\0') {
        return false;
    }
    if chat_id.chars().any(char::is_control) {
        return false;
    }
    let mut components = Path::new(chat_id).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

fn validate_chat_dir(chats_dir: &Path, canonical_chats: &Path, chat_id: &str) -> Option<PathBuf> {
    if !valid_chat_id(chat_id) {
        return None;
    }
    let chat_dir = chats_dir.join(chat_id);
    let metadata = std::fs::symlink_metadata(&chat_dir).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return None;
    }
    let canonical = std::fs::canonicalize(&chat_dir).ok()?;
    if canonical != canonical_chats.join(chat_id) {
        return None;
    }
    Some(chat_dir)
}

fn validate_log_file(chat_dir: &Path) -> Option<PathBuf> {
    let log_path = chat_dir.join(LOG_FILE_NAME);
    let metadata = std::fs::symlink_metadata(&log_path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return None;
    }
    Some(log_path)
}

fn candidates_from_observations(
    chats_dir: &Path,
    canonical_chats: &Path,
    observations: &[FreebuffProcessObservation],
    job_pids: &BTreeSet<u32>,
    continue_target: Option<&str>,
) -> Vec<ChatCandidate> {
    let mut candidates = Vec::new();
    for observation in observations {
        if !job_pids.contains(&observation.pid) {
            continue;
        }
        for open_path in &observation.open_files {
            if let Some(candidate) = candidate_from_open_log(
                chats_dir,
                canonical_chats,
                open_path,
                job_pids,
                continue_target,
            ) {
                candidates.push(candidate);
            }
        }
    }
    candidates
}

fn candidate_from_open_log(
    chats_dir: &Path,
    canonical_chats: &Path,
    open_path: &Path,
    job_pids: &BTreeSet<u32>,
    continue_target: Option<&str>,
) -> Option<ChatCandidate> {
    if open_path.file_name() != Some(OsStr::new(LOG_FILE_NAME)) {
        return None;
    }
    let chat_dir_hint = open_path.parent()?;
    let chat_id = chat_dir_hint.file_name()?.to_str()?;
    let chat_dir = validate_chat_dir(chats_dir, canonical_chats, chat_id)?;
    let log_path = validate_log_file(&chat_dir)?;

    let canonical_open = std::fs::canonicalize(open_path).ok()?;
    let canonical_log = std::fs::canonicalize(&log_path).ok()?;
    if canonical_open != canonical_log {
        return None;
    }

    let evidence = scan_log(&log_path, job_pids)?;
    evidence_to_candidate(
        chats_dir,
        canonical_chats,
        chat_id,
        &log_path,
        evidence,
        continue_target,
    )
}

fn candidates_from_project_scan(
    chats_dir: &Path,
    canonical_chats: &Path,
    job_pids: &BTreeSet<u32>,
    continue_target: Option<&str>,
) -> Vec<ChatCandidate> {
    let Ok(entries) = std::fs::read_dir(chats_dir) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(chat_id) = file_name.to_str() else {
            continue;
        };
        let Some(chat_dir) = validate_chat_dir(chats_dir, canonical_chats, chat_id) else {
            continue;
        };
        let Some(log_path) = validate_log_file(&chat_dir) else {
            continue;
        };
        let Some(evidence) = scan_log(&log_path, job_pids) else {
            continue;
        };
        if let Some(candidate) = evidence_to_candidate(
            chats_dir,
            canonical_chats,
            chat_id,
            &log_path,
            evidence,
            continue_target,
        ) {
            candidates.push(candidate);
        }
    }
    candidates
}

fn scan_log(log_path: &Path, job_pids: &BTreeSet<u32>) -> Option<LogEvidence> {
    let file = File::open(log_path).ok()?;
    let mut reader = BufReader::new(file);
    let mut buffer = Vec::new();
    let mut line_no: u64 = 0;
    let mut latest_pid: Option<(String, u64)> = None;
    let mut loaded_hint: Option<(LoadedStateHint, u64)> = None;
    let mut has_activity = false;

    loop {
        buffer.clear();
        let read = reader.read_until(b'\n', &mut buffer).ok()?;
        if read == 0 {
            break;
        }
        line_no = line_no.saturating_add(1);
        if buffer.len() > MAX_LOG_LINE_BYTES {
            continue;
        }
        let Ok(record) = serde_json::from_slice::<LogRecord>(&buffer) else {
            continue;
        };
        let Some(pid) = record.pid else {
            continue;
        };
        if !job_pids.contains(&pid) {
            continue;
        }

        let timestamp = record.timestamp.unwrap_or_default();
        let is_newer = match &latest_pid {
            None => true,
            Some((best_timestamp, best_line)) => {
                timestamp > *best_timestamp
                    || (timestamp == *best_timestamp && line_no > *best_line)
            }
        };
        if is_newer {
            latest_pid = Some((timestamp.clone(), line_no));
        }
        if record
            .msg
            .as_deref()
            .is_none_or(|msg| !STARTUP_PREAMBLE_MESSAGES.contains(&msg))
        {
            has_activity = true;
        }

        if record.msg.as_deref() == Some(LOADED_CHAT_STATE_MSG) {
            let hint = record
                .data
                .as_ref()
                .and_then(|data| data.get("chatId"))
                .and_then(serde_json::Value::as_str)
                .map(|chat_id| LoadedStateHint::Valid {
                    chat_id: chat_id.to_string(),
                    timestamp: timestamp.clone(),
                })
                .unwrap_or(LoadedStateHint::Invalid);
            let replace = match &loaded_hint {
                None => true,
                Some((_, best_line)) => line_no > *best_line,
            };
            if replace {
                loaded_hint = Some((hint, line_no));
            }
        }
    }

    if latest_pid.is_none() && loaded_hint.is_none() {
        return None;
    }
    Some(LogEvidence {
        latest_pid_timestamp: latest_pid.map(|(timestamp, _)| timestamp),
        loaded_hint: loaded_hint.map(|(hint, _)| hint),
        has_activity,
    })
}

fn evidence_to_candidate(
    chats_dir: &Path,
    canonical_chats: &Path,
    log_chat_id: &str,
    log_path: &Path,
    evidence: LogEvidence,
    continue_target: Option<&str>,
) -> Option<ChatCandidate> {
    let mtime = std::fs::metadata(log_path)
        .ok()
        .and_then(|metadata| metadata.modified().ok());

    match evidence.loaded_hint {
        Some(LoadedStateHint::Valid { chat_id, timestamp }) => {
            let chat_dir = validate_chat_dir(chats_dir, canonical_chats, &chat_id)?;
            let recency = match evidence.latest_pid_timestamp {
                Some(latest) if latest > timestamp => latest,
                _ => timestamp,
            };
            Some(ChatCandidate {
                chat_id,
                chat_dir,
                timestamp: recency,
                mtime,
            })
        }
        Some(LoadedStateHint::Invalid) => None,
        None => {
            if continue_target.is_some_and(|target| target != log_chat_id) && !evidence.has_activity
            {
                return None;
            }
            let timestamp = evidence.latest_pid_timestamp?;
            let chat_dir = validate_chat_dir(chats_dir, canonical_chats, log_chat_id)?;
            Some(ChatCandidate {
                chat_id: log_chat_id.to_string(),
                chat_dir,
                timestamp,
                mtime,
            })
        }
    }
}

fn select_candidate(candidates: Vec<ChatCandidate>) -> Option<ChatCandidate> {
    let mut best_by_id: BTreeMap<String, ChatCandidate> = BTreeMap::new();
    for candidate in candidates {
        match best_by_id.get(&candidate.chat_id) {
            Some(existing) if !candidate_is_newer(&candidate, existing) => {}
            _ => {
                best_by_id.insert(candidate.chat_id.clone(), candidate);
            }
        }
    }
    best_by_id.into_values().reduce(|best, candidate| {
        if candidate_is_newer(&candidate, &best) {
            candidate
        } else {
            best
        }
    })
}

fn candidate_is_newer(candidate: &ChatCandidate, current: &ChatCandidate) -> bool {
    match candidate.timestamp.cmp(&current.timestamp) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match candidate.mtime.cmp(&current.mtime) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => candidate.chat_id > current.chat_id,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ForegroundProcess;
    use std::fs;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "herdr-freebuff-session-{name}-{}-{nanos}",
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

    fn cwd_for(root: &Path, name: &str) -> PathBuf {
        let cwd = root.join("workspace").join(name);
        fs::create_dir_all(&cwd).expect("create cwd");
        cwd
    }

    fn write_log(config_dir: &Path, cwd: &Path, chat_id: &str, lines: &[String]) -> PathBuf {
        let slug = cwd
            .file_name()
            .and_then(OsStr::to_str)
            .expect("cwd basename");
        let chat_dir = config_dir
            .join(PROJECTS_DIR_NAME)
            .join(slug)
            .join(CHATS_DIR_NAME)
            .join(chat_id);
        fs::create_dir_all(&chat_dir).expect("create chat dir");
        let log_path = chat_dir.join(LOG_FILE_NAME);
        let mut content = lines.join("\n");
        content.push('\n');
        fs::write(&log_path, content).expect("write log");
        log_path
    }

    fn log_line(pid: u32, timestamp: &str, msg: &str) -> String {
        serde_json::json!({
            "level": "INFO",
            "timestamp": timestamp,
            "pid": pid,
            "hostname": "test",
            "msg": msg
        })
        .to_string()
    }

    fn loaded_chat_line(pid: u32, timestamp: &str, chat_id: &str) -> String {
        serde_json::json!({
            "level": "INFO",
            "timestamp": timestamp,
            "pid": pid,
            "hostname": "test",
            "msg": LOADED_CHAT_STATE_MSG,
            "data": {
                "runStatePath": format!("/tmp/{chat_id}/run-state.json"),
                "messagesPath": format!("/tmp/{chat_id}/chat-messages.json"),
                "messageCount": 2,
                "chatId": chat_id
            }
        })
        .to_string()
    }

    fn freebuff_process(pid: u32) -> ForegroundProcess {
        ForegroundProcess {
            pid,
            name: "freebuff".to_string(),
            argv0: Some("freebuff".to_string()),
            argv: Some(vec!["freebuff".to_string()]),
            cmdline: Some("freebuff".to_string()),
        }
    }

    fn freebuff_job(pid: u32) -> ForegroundJob {
        ForegroundJob {
            process_group_id: pid,
            processes: vec![freebuff_process(pid)],
        }
    }

    fn node_wrapped_freebuff_job(launcher_pid: u32, native_pid: u32) -> ForegroundJob {
        ForegroundJob {
            process_group_id: launcher_pid,
            processes: vec![
                ForegroundProcess {
                    pid: launcher_pid,
                    name: "MainThread".to_string(),
                    argv0: Some("node".to_string()),
                    argv: Some(vec![
                        "node".to_string(),
                        "/home/user/.local/bin/freebuff".to_string(),
                    ]),
                    cmdline: Some("node /home/user/.local/bin/freebuff".to_string()),
                },
                freebuff_process(native_pid),
            ],
        }
    }

    fn continued_freebuff_job(launcher_pid: u32, native_pid: u32, chat_id: &str) -> ForegroundJob {
        ForegroundJob {
            process_group_id: launcher_pid,
            processes: vec![
                ForegroundProcess {
                    pid: launcher_pid,
                    name: "MainThread".to_string(),
                    argv0: Some("node".to_string()),
                    argv: Some(vec![
                        "node".to_string(),
                        "/home/user/.local/bin/freebuff".to_string(),
                        "--continue".to_string(),
                        chat_id.to_string(),
                    ]),
                    cmdline: Some(format!(
                        "node /home/user/.local/bin/freebuff --continue {chat_id}"
                    )),
                },
                ForegroundProcess {
                    pid: native_pid,
                    name: "freebuff".to_string(),
                    argv0: Some("freebuff".to_string()),
                    argv: Some(vec![
                        "freebuff".to_string(),
                        "--continue".to_string(),
                        chat_id.to_string(),
                    ]),
                    cmdline: Some(format!("freebuff --continue {chat_id}")),
                },
            ],
        }
    }

    fn shell_job(pid: u32) -> ForegroundJob {
        ForegroundJob {
            process_group_id: pid,
            processes: vec![ForegroundProcess {
                pid,
                name: "bash".to_string(),
                argv0: Some("/bin/bash".to_string()),
                argv: Some(vec!["/bin/bash".to_string()]),
                cmdline: Some("/bin/bash".to_string()),
            }],
        }
    }

    fn observation(pid: u32, open_files: Vec<PathBuf>) -> FreebuffProcessObservation {
        FreebuffProcessObservation { pid, open_files }
    }

    fn expected_chat(cwd: &Path, config_dir: &Path, chat_id: &str) -> ActiveFreebuffChat {
        let slug = cwd.file_name().and_then(OsStr::to_str).expect("slug");
        ActiveFreebuffChat {
            chat_id: chat_id.to_string(),
            chat_dir: config_dir
                .join(PROJECTS_DIR_NAME)
                .join(slug)
                .join(CHATS_DIR_NAME)
                .join(chat_id),
        }
    }

    #[test]
    fn resolves_startup_chat_from_open_log_and_pid_fallback() {
        let temp = TestDir::new("startup");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");
        let chat_id = "2026-12-15T04-11-45.643Z";
        let log = write_log(
            &config,
            &cwd,
            chat_id,
            &[
                log_line(501, "2026-12-15T04:11:45.700Z", "Auth token check"),
                log_line(501, "2026-12-15T04:11:46.000Z", "Main prompt finished"),
            ],
        );

        let job = node_wrapped_freebuff_job(500, 501);
        let observations = vec![observation(500, Vec::new()), observation(501, vec![log])];
        let resolved = resolve_active_chat_with_observations(&cwd, &config, &job, &observations)
            .expect("startup chat resolves from open fd");
        assert_eq!(resolved, expected_chat(&cwd, &config, chat_id));

        let fallback = resolve_active_chat_with_observations(&cwd, &config, &job, &[])
            .expect("startup chat resolves from pid log scan");
        assert_eq!(fallback, resolved);
    }

    #[test]
    fn resolves_continued_chat_through_startup_log_and_active_log() {
        let temp = TestDir::new("continue");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");
        let old_chat = "2026-12-15T04-11-45.643Z";
        let startup_chat = "2026-12-15T04-11-57.217Z";

        let old_log = write_log(
            &config,
            &cwd,
            old_chat,
            &[log_line(
                100,
                "2026-12-15T04:11:51.000Z",
                "Main prompt finished",
            )],
        );
        let startup_log = write_log(
            &config,
            &cwd,
            startup_chat,
            &[
                log_line(200, "2026-12-15T04:11:57.300Z", "Auth token check"),
                log_line(200, "2026-12-15T04:11:57.400Z", "Session over"),
                loaded_chat_line(200, "2026-12-15T04:11:58.399Z", old_chat),
            ],
        );

        let job = freebuff_job(200);
        let startup_observation = vec![observation(200, vec![startup_log.clone()])];
        let resolved =
            resolve_active_chat_with_observations(&cwd, &config, &job, &startup_observation)
                .expect("continued chat resolves from loaded-state hint");
        assert_eq!(resolved, expected_chat(&cwd, &config, old_chat));

        let fallback = resolve_active_chat_with_observations(&cwd, &config, &job, &[])
            .expect("continued chat resolves from project log scan");
        assert_eq!(fallback, resolved);

        fs::write(
            &old_log,
            [
                log_line(100, "2026-12-15T04:11:51.000Z", "Main prompt finished"),
                log_line(200, "2026-12-15T04:12:04.000Z", "Main prompt finished"),
            ]
            .join("\n"),
        )
        .expect("append active resumed log");
        let both_fds = vec![observation(200, vec![startup_log, old_log])];
        let active = resolve_active_chat_with_observations(&cwd, &config, &job, &both_fds)
            .expect("continued active log resolves with both descriptors open");
        assert_eq!(active, expected_chat(&cwd, &config, old_chat));
    }

    #[test]
    fn continued_job_ignores_startup_preamble_directory_until_loaded_hint() {
        let temp = TestDir::new("continue-startup-window");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");
        let old_chat = "2026-12-15T04-11-45.643Z";
        let startup_chat = "2026-12-15T04-11-57.217Z";

        let _old_log = write_log(
            &config,
            &cwd,
            old_chat,
            &[log_line(
                100,
                "2026-12-15T04:11:51.000Z",
                "Main prompt finished",
            )],
        );
        let startup_lines = [
            log_line(
                200,
                "2026-12-15T04:11:57.300Z",
                "Auth token stays in the credentials file (keychain unavailable)",
            ),
            log_line(
                200,
                "2026-12-15T04:11:57.400Z",
                "Enhanced CLI fingerprint generated successfully",
            ),
            log_line(
                200,
                "2026-12-15T04:11:58.300Z",
                "[chat-runtime] Freebuff session over; holding queued messages until rejoin",
            ),
        ];
        let startup_log = write_log(&config, &cwd, startup_chat, &startup_lines);
        let job = continued_freebuff_job(199, 200, old_chat);
        let startup_fd = vec![observation(200, vec![startup_log])];

        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &startup_fd),
            None,
            "startup-only --continue log must not replace the restored chat"
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            None,
            "project scan fallback also ignores startup-only --continue log"
        );

        let mut with_hint = startup_lines.to_vec();
        with_hint.push(loaded_chat_line(200, "2026-12-15T04:11:58.399Z", old_chat));
        let startup_log = write_log(&config, &cwd, startup_chat, &with_hint);
        let startup_fd = vec![observation(200, vec![startup_log])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &startup_fd),
            Some(expected_chat(&cwd, &config, old_chat))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            Some(expected_chat(&cwd, &config, old_chat))
        );
    }

    #[test]
    fn continued_job_allows_new_chat_activity_after_new_command() {
        let temp = TestDir::new("continue-new-chat");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");
        let old_chat = "2026-12-15T04-11-45.643Z";
        let startup_chat = "2026-12-15T04-11-57.217Z";
        let new_chat = "2026-12-15T04-12-10.000Z";

        let _old_log = write_log(
            &config,
            &cwd,
            old_chat,
            &[log_line(100, "2026-12-15T04:11:51.000Z", "Old prompt")],
        );
        let startup_log = write_log(
            &config,
            &cwd,
            startup_chat,
            &[
                log_line(
                    200,
                    "2026-12-15T04:11:57.300Z",
                    "Auth token stays in the credentials file (keychain unavailable)",
                ),
                log_line(
                    200,
                    "2026-12-15T04:11:58.300Z",
                    "[chat-runtime] Freebuff session over; holding queued messages until rejoin",
                ),
            ],
        );
        let new_log = write_log(
            &config,
            &cwd,
            new_chat,
            &[
                log_line(
                    200,
                    "2026-12-15T04:12:10.100Z",
                    "[send-message] Sending message with sdk run config",
                ),
                log_line(200, "2026-12-15T04:12:10.200Z", "Main prompt finished"),
            ],
        );
        let job = continued_freebuff_job(199, 200, old_chat);
        let observations = vec![observation(200, vec![startup_log, new_log])];

        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &observations),
            Some(expected_chat(&cwd, &config, new_chat)),
            "a /new chat with real log activity must still win over --continue startup"
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            Some(expected_chat(&cwd, &config, new_chat))
        );
    }

    #[test]
    fn continue_launch_target_parsing_requires_one_valid_target() {
        let chat_id = "2026-12-15T04-11-45.643Z";
        let job = continued_freebuff_job(199, 200, chat_id);
        assert_eq!(freebuff_continue_target(&job).as_deref(), Some(chat_id));

        let cmdline_only = ForegroundJob {
            process_group_id: 200,
            processes: vec![ForegroundProcess {
                pid: 200,
                name: "freebuff".to_string(),
                argv0: Some("freebuff".to_string()),
                argv: None,
                cmdline: Some(format!("freebuff --continue {chat_id}")),
            }],
        };
        assert_eq!(
            freebuff_continue_target(&cmdline_only).as_deref(),
            Some(chat_id)
        );

        let equals_form = ForegroundJob {
            process_group_id: 200,
            processes: vec![ForegroundProcess {
                pid: 200,
                name: "freebuff".to_string(),
                argv0: Some("freebuff".to_string()),
                argv: Some(vec![
                    "freebuff".to_string(),
                    format!("--continue={chat_id}"),
                ]),
                cmdline: None,
            }],
        };
        assert_eq!(
            freebuff_continue_target(&equals_form).as_deref(),
            Some(chat_id)
        );

        let invalid = ForegroundJob {
            process_group_id: 200,
            processes: vec![ForegroundProcess {
                pid: 200,
                name: "freebuff".to_string(),
                argv0: Some("freebuff".to_string()),
                argv: Some(vec![
                    "freebuff".to_string(),
                    "--continue".to_string(),
                    "../escape".to_string(),
                ]),
                cmdline: None,
            }],
        };
        assert_eq!(freebuff_continue_target(&invalid), None);

        let mut conflicting = continued_freebuff_job(199, 200, chat_id);
        conflicting.processes[1].argv = Some(vec![
            "freebuff".to_string(),
            "--continue".to_string(),
            "other-chat".to_string(),
        ]);
        assert_eq!(freebuff_continue_target(&conflicting), None);
    }

    #[test]
    fn resolves_multiple_chats_and_panes_in_same_project() {
        let temp = TestDir::new("multiple");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");

        let chat_a = "chat-a";
        let chat_b = "chat-b";
        let log_a = write_log(
            &config,
            &cwd,
            chat_a,
            &[log_line(100, "2026-12-15T04:00:01.000Z", "Prompt A")],
        );
        let log_b = write_log(
            &config,
            &cwd,
            chat_b,
            &[log_line(200, "2026-12-15T04:00:02.000Z", "Prompt B")],
        );

        let job_a = freebuff_job(100);
        let job_b = freebuff_job(200);
        let obs_a = vec![observation(100, vec![log_a])];
        let obs_b = vec![observation(200, vec![log_b])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job_a, &obs_a),
            Some(expected_chat(&cwd, &config, chat_a))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job_b, &obs_b),
            Some(expected_chat(&cwd, &config, chat_b))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job_a, &[]),
            Some(expected_chat(&cwd, &config, chat_a))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job_b, &[]),
            Some(expected_chat(&cwd, &config, chat_b))
        );
    }

    #[test]
    fn same_basename_different_working_directories_still_resolve_by_pid() {
        let temp = TestDir::new("same-basename");
        let config = temp.path().join("config");
        let cwd_one = cwd_for(&temp.path().join("one"), "same");
        let cwd_two = cwd_for(&temp.path().join("two"), "same");

        let chat_one = "chat-one";
        let chat_two = "chat-two";
        let log_one = write_log(
            &config,
            &cwd_one,
            chat_one,
            &[log_line(111, "2026-12-15T04:00:01.000Z", "Prompt one")],
        );
        let log_two = write_log(
            &config,
            &cwd_two,
            chat_two,
            &[log_line(222, "2026-12-15T04:00:02.000Z", "Prompt two")],
        );

        let job_one = freebuff_job(111);
        let job_two = freebuff_job(222);
        let obs_one = vec![observation(111, vec![log_one])];
        let obs_two = vec![observation(222, vec![log_two])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd_one, &config, &job_one, &obs_one),
            Some(expected_chat(&cwd_one, &config, chat_one))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd_two, &config, &job_two, &obs_two),
            Some(expected_chat(&cwd_two, &config, chat_two))
        );
    }

    #[test]
    fn prefers_newest_current_pid_chat_after_new_chat_switch() {
        let temp = TestDir::new("new-chat");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");

        let old_chat = "2026-12-15T04:00:00.000Z";
        let new_chat = "2026-12-15T04:00:05.000Z";
        let old_log = write_log(
            &config,
            &cwd,
            old_chat,
            &[log_line(300, "2026-12-15T04:00:01.000Z", "Old prompt")],
        );
        let new_log = write_log(
            &config,
            &cwd,
            new_chat,
            &[log_line(300, "2026-12-15T04:00:06.000Z", "Fresh prompt")],
        );

        let job = freebuff_job(300);
        let both_fds = vec![observation(300, vec![old_log, new_log])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &both_fds),
            Some(expected_chat(&cwd, &config, new_chat))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            Some(expected_chat(&cwd, &config, new_chat))
        );
    }

    #[test]
    fn rejects_stale_other_pane_and_non_freebuff_processes() {
        let temp = TestDir::new("stale");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");

        let other_chat = "other-pane-chat";
        let other_log = write_log(
            &config,
            &cwd,
            other_chat,
            &[log_line(
                111,
                "2026-12-15T04:00:01.000Z",
                "Other pane prompt",
            )],
        );

        let job = freebuff_job(222);
        let stale_fd = vec![observation(222, vec![other_log.clone()])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &stale_fd),
            None
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            None
        );

        let own_chat = "own-chat";
        let own_log = write_log(
            &config,
            &cwd,
            own_chat,
            &[log_line(222, "2026-12-15T04:00:02.000Z", "Own prompt")],
        );
        let mixed_fds = vec![observation(222, vec![own_log, other_log.clone()])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &mixed_fds),
            Some(expected_chat(&cwd, &config, own_chat))
        );

        let shell = shell_job(222);
        let shell_obs = vec![observation(222, vec![other_log])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &shell, &shell_obs),
            None
        );
        let empty_job = ForegroundJob {
            process_group_id: 222,
            processes: Vec::new(),
        };
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &empty_job, &[]),
            None
        );
    }

    #[test]
    fn resolves_config_dir_override_and_rejects_relative_overrides() {
        let temp = TestDir::new("config-dir");
        let home = temp.path().join("home");
        let explicit = temp.path().join("explicit-config");
        assert_eq!(
            resolve_config_dir(
                Some(&explicit),
                Some(OsStr::new("relative/env")),
                Some(&home)
            ),
            Some(explicit.clone())
        );
        assert_eq!(
            resolve_config_dir(None, Some(explicit.as_os_str()), Some(&home)),
            Some(explicit.clone())
        );
        assert_eq!(
            resolve_config_dir(None, Some(OsStr::new("relative/env")), Some(&home)),
            None
        );
        assert_eq!(
            resolve_config_dir(None, Some(OsStr::new("")), Some(&home)),
            Some(home.join(".config").join(DEFAULT_CONFIG_DIR_NAME))
        );
        assert_eq!(
            resolve_config_dir(None, None, Some(&home)),
            Some(home.join(".config").join(DEFAULT_CONFIG_DIR_NAME))
        );
        assert_eq!(
            resolve_config_dir(Some(Path::new("relative/explicit")), None, Some(&home)),
            None
        );
        assert_eq!(resolve_config_dir(None, None, None), None);

        let explicit_config = temp.path().join("override-config");
        let home_config = home.join(".config").join(DEFAULT_CONFIG_DIR_NAME);
        let cwd = cwd_for(temp.path(), "alpha");
        let override_chat = "override-chat";
        let decoy_chat = "decoy-chat";
        write_log(
            &explicit_config,
            &cwd,
            override_chat,
            &[log_line(700, "2026-12-15T04:00:01.000Z", "Prompt")],
        );
        write_log(
            &home_config,
            &cwd,
            decoy_chat,
            &[log_line(700, "2026-12-15T04:00:01.000Z", "Prompt")],
        );

        let job = freebuff_job(700);
        let resolved = resolve_active_chat_for_pane(&cwd, Some(&explicit_config), &job)
            .expect("explicit config dir override resolves");
        assert_eq!(
            resolved,
            expected_chat(&cwd, &explicit_config, override_chat)
        );
        assert_eq!(
            resolve_active_chat_for_pane(&cwd, Some(Path::new("relative/config")), &job),
            None,
            "relative config overrides are rejected instead of reading the cwd"
        );
    }

    #[test]
    fn recognizes_freebuff_new_chat_terminal_titles() {
        for title in [
            "Freebuff: /new",
            "Freebuff: /N",
            "  Freebuff: /new  ",
            "Freebuff: /NEW",
            "Freebuff: /n",
            "Freebuff: /clear",
            "Freebuff: /c",
            "Freebuff: /reset",
            "Freebuff: /new fix the failing test",
            "Freebuff: /clear a prompt",
        ] {
            assert!(
                freebuff_title_starts_new_chat(title),
                "expected new-chat title: {title:?}"
            );
        }
        for title in [
            "Freebuff: hello",
            "Freebuff: /history",
            "Freebuff: /news",
            "Freebuff: fix /new later",
            "Freebuff: /newish",
            "Freebuff:",
            "Other: /new",
            "/new",
            "",
        ] {
            assert!(
                !freebuff_title_starts_new_chat(title),
                "unexpected new-chat title: {title:?}"
            );
        }

        assert!(freebuff_title_holds_pending_new_chat("Freebuff: /new"));
        assert!(freebuff_title_holds_pending_new_chat("Freebuff: /clear"));
        assert!(freebuff_title_holds_pending_new_chat(" Freebuff: /reset "));
        assert!(
            !freebuff_title_holds_pending_new_chat("Freebuff: /new fix the test"),
            "/new with a prompt writes a real new chat log"
        );
        assert!(!freebuff_title_holds_pending_new_chat("Freebuff: /help"));
        assert!(!freebuff_title_holds_pending_new_chat("Freebuff: hello"));
    }

    #[test]
    fn empty_open_file_observations_fall_back_to_project_pid_scan() {
        let temp = TestDir::new("platform-fallback");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");

        let old_chat = "2026-12-15T04:00:00.000Z";
        let new_chat = "2026-12-15T04:00:05.000Z";
        write_log(
            &config,
            &cwd,
            old_chat,
            &[
                log_line(4242, "2026-12-15T04:00:01.000Z", "Old prompt"),
                log_line(4242, "2026-12-15T04:00:02.000Z", "Main prompt finished"),
            ],
        );
        write_log(
            &config,
            &cwd,
            new_chat,
            &[
                log_line(4242, "2026-12-15T04:00:06.000Z", "Fresh prompt"),
                log_line(4242, "2026-12-15T04:00:07.000Z", "Main prompt finished"),
            ],
        );

        let job = node_wrapped_freebuff_job(4241, 4242);
        // macOS and Windows return no open-file paths; the scan fallback must
        // still map the native Freebuff PID to the newest active chat.
        let empty_observations = vec![observation(4241, Vec::new()), observation(4242, Vec::new())];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &empty_observations),
            Some(expected_chat(&cwd, &config, new_chat))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            Some(expected_chat(&cwd, &config, new_chat))
        );

        let other_chat = "2026-12-15T04:01:00.000Z";
        write_log(
            &config,
            &cwd,
            other_chat,
            &[log_line(
                9999,
                "2026-12-15T04:01:01.000Z",
                "Other pane prompt",
            )],
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            Some(expected_chat(&cwd, &config, new_chat)),
            "fallback scan must stay scoped to the foreground job PIDs"
        );
    }

    #[test]
    fn ignores_missing_unreadable_and_invalid_chat_data() {
        let temp = TestDir::new("invalid-data");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");
        let job = freebuff_job(800);

        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            None
        );

        let chats = config
            .join(PROJECTS_DIR_NAME)
            .join("alpha")
            .join(CHATS_DIR_NAME);
        fs::create_dir_all(chats.join("empty-chat")).expect("create empty chat");
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            None
        );

        let unreadable_chat = chats.join("log-is-dir");
        fs::create_dir_all(unreadable_chat.join(LOG_FILE_NAME)).expect("create dir log");
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            None
        );

        let invalid_chat = chats.join("invalid-chat");
        fs::create_dir_all(&invalid_chat).expect("create invalid chat");
        fs::write(
            invalid_chat.join(LOG_FILE_NAME),
            "{not json\n{\"pid\":\"not-a-number\"}\n\n",
        )
        .expect("write invalid log");
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &[]),
            None
        );

        let startup_chat = write_log(
            &config,
            &cwd,
            "startup-missing-target",
            &[
                log_line(800, "2026-12-15T04:00:01.000Z", "Auth token check"),
                loaded_chat_line(800, "2026-12-15T04:00:02.000Z", "missing-target"),
            ],
        );
        let obs = vec![observation(800, vec![startup_chat])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &obs),
            None
        );

        let traversal_chat = write_log(
            &config,
            &cwd,
            "startup-traversal",
            &[
                log_line(800, "2026-12-15T04:00:03.000Z", "Auth token check"),
                loaded_chat_line(800, "2026-12-15T04:00:04.000Z", "../outside"),
            ],
        );
        let obs = vec![observation(800, vec![traversal_chat])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &obs),
            None
        );

        let invalid_hint_chat = write_log(
            &config,
            &cwd,
            "startup-invalid-hint",
            &[
                log_line(800, "2026-12-15T04:00:05.000Z", "Auth token check"),
                serde_json::json!({
                    "level": "INFO",
                    "timestamp": "2026-12-15T04:00:06.000Z",
                    "pid": 800,
                    "msg": LOADED_CHAT_STATE_MSG,
                    "data": { "chatId": 42 }
                })
                .to_string(),
            ],
        );
        let obs = vec![observation(800, vec![invalid_hint_chat])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &obs),
            None
        );
    }

    #[test]
    fn rejects_open_log_paths_outside_the_project_chats_directory() {
        let temp = TestDir::new("outside");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");
        let job = freebuff_job(900);

        let chats = config
            .join(PROJECTS_DIR_NAME)
            .join("alpha")
            .join(CHATS_DIR_NAME);
        fs::create_dir_all(&chats).expect("create chats dir");

        let outside_chat = config
            .join(PROJECTS_DIR_NAME)
            .join("alpha")
            .join("outside")
            .join("chat-id");
        fs::create_dir_all(&outside_chat).expect("create outside chat");
        let outside_log = outside_chat.join(LOG_FILE_NAME);
        fs::write(
            &outside_log,
            log_line(900, "2026-12-15T04:00:01.000Z", "Prompt"),
        )
        .expect("write outside log");

        let obs = vec![observation(900, vec![outside_log])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job, &obs),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_chat_dirs_and_log_files() {
        use std::os::unix::fs::symlink;

        let temp = TestDir::new("symlink");
        let config = temp.path().join("config");
        let cwd = cwd_for(temp.path(), "alpha");
        let chats = config
            .join(PROJECTS_DIR_NAME)
            .join("alpha")
            .join(CHATS_DIR_NAME);
        fs::create_dir_all(&chats).expect("create chats dir");

        let external = temp.path().join("external-chat");
        fs::create_dir_all(&external).expect("create external chat");
        let external_log = external.join(LOG_FILE_NAME);
        fs::write(
            &external_log,
            format!(
                "{}\n{}\n",
                log_line(950, "2026-12-15T04:00:01.000Z", "Prompt 950"),
                log_line(951, "2026-12-15T04:00:02.000Z", "Prompt 951")
            ),
        )
        .expect("write external log");

        let linked_chat = chats.join("linked-chat");
        symlink(&external, &linked_chat).expect("symlink chat dir");
        let job_950 = freebuff_job(950);
        let linked_log = linked_chat.join(LOG_FILE_NAME);
        let obs = vec![observation(950, vec![linked_log])];
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job_950, &obs),
            None
        );
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job_950, &[]),
            None
        );

        let real_chat = chats.join("real-chat");
        fs::create_dir_all(&real_chat).expect("create real chat");
        symlink(&external_log, real_chat.join(LOG_FILE_NAME)).expect("symlink log");
        let job_951 = freebuff_job(951);
        assert_eq!(
            resolve_active_chat_with_observations(&cwd, &config, &job_951, &[]),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolves_symlinked_cwd_using_real_directory_name() {
        use std::os::unix::fs::symlink;

        let temp = TestDir::new("symlink-cwd");
        let config = temp.path().join("config");
        let real_cwd = temp.path().join("collection").join("same");
        fs::create_dir_all(&real_cwd).expect("create real cwd");
        let link = temp.path().join("link-name");
        symlink(&real_cwd, &link).expect("symlink cwd");

        let chat_id = "linked-chat";
        let log = write_log(
            &config,
            &real_cwd,
            chat_id,
            &[log_line(960, "2026-12-15T04:00:01.000Z", "Prompt")],
        );
        let _decoy_log = write_log(
            &config,
            &temp.path().join("decoy-root").join("link-name"),
            "decoy-chat",
            &[log_line(
                960,
                "2026-12-15T04:00:02.000Z",
                "Newer decoy prompt",
            )],
        );

        let job = freebuff_job(960);
        let obs = vec![observation(960, vec![log])];
        assert_eq!(
            resolve_active_chat_with_observations(&link, &config, &job, &obs),
            Some(expected_chat(&real_cwd, &config, chat_id))
        );
        assert_eq!(
            resolve_active_chat_with_observations(&link, &config, &job, &[]),
            Some(expected_chat(&real_cwd, &config, chat_id))
        );
    }
}
