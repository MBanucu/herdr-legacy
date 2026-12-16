//! Android/Termux platform policy for the shared Unix and Linux-family code.
//!
//! Compiled only for `target_os = "android"`. Core modules consume the values
//! through the platform boundary and never branch on the Android target.
//! Process and session inspection come from the shared Linux-family procfs
//! implementation; this module owns only the Termux-specific policy overrides.

use super::{HostPowerEvent, HostShutdownIntentCell};

pub(super) const DEFAULT_PANE_SHELL: &str = "/data/data/com.termux/files/usr/bin/sh";
pub(super) const COMMAND_SHELL: &str = "/data/data/com.termux/files/usr/bin/sh";

pub(super) const SYSTEM_SSH_CONFIG: Option<&str> =
    Some("/data/data/com.termux/files/usr/etc/ssh/ssh_config");
// Termux's private prefix leaves too little room for OpenSSH's %C expansion
// plus its atomic staging suffix in a Unix socket path.
pub(super) const SSH_MULTIPLEXING: bool = false;
// Android has no generally writable /tmp.
pub(super) const SSH_TMP_FALLBACK: bool = false;
pub(super) const REMOTE_BRIDGE_TMP_FALLBACK: bool = false;

pub(super) const SELF_UPDATE_DISABLED_MESSAGE: Option<&str> = Some(
    "self-update is disabled for Termux packages; rerun the herdr-termux installer to install a package update",
);
pub(super) const BACKGROUND_UPDATE_CHECKS: bool = false;

pub(super) fn monitor_host_power(
    _sender: tokio::sync::mpsc::UnboundedSender<HostPowerEvent>,
) -> Option<tokio::task::JoinHandle<()>> {
    None
}

pub(super) fn monitor_host_shutdown(
    _requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    _intent: HostShutdownIntentCell,
    _wake: impl Fn() + Send + Sync + 'static,
) -> Option<tokio::task::JoinHandle<()>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn termux_policy_uses_the_termux_prefix_and_disables_host_services() {
        assert_eq!(DEFAULT_PANE_SHELL, COMMAND_SHELL);
        assert!(DEFAULT_PANE_SHELL.starts_with("/data/data/com.termux/files/usr/"));
        assert!(SYSTEM_SSH_CONFIG
            .is_some_and(|path| path.starts_with("/data/data/com.termux/files/usr/")));
        assert!(!SSH_MULTIPLEXING);
        assert!(!SSH_TMP_FALLBACK);
        assert!(!REMOTE_BRIDGE_TMP_FALLBACK);
        assert!(SELF_UPDATE_DISABLED_MESSAGE.is_some());
        assert!(!BACKGROUND_UPDATE_CHECKS);
    }
}
