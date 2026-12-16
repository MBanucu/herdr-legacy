# Android/Termux platform contract

Status: accepted
Issue: #67 (epic #58)

## Decision

Android/Termux support is a fork-owned, compile-time platform target selected by
`cfg(target_os = "android")`. Core modules consume platform capabilities and
values; they do not carry Android target checks.

Shared Unix and Linux-family implementations remain the base. Native Termux
behavior comes from an Android platform provider (introduced in #68/#69), not
from scattered `cfg!(target_os = "android")` branches. The Android provider owns
only Android-specific policy: shell defaults, Termux path and temp/socket
policy, disabled self-update/background update checks, disabled logind service
monitors, and platform capability flags. Build, CI, installer, and release
changes stay build-time Android support.

Policy is selected by compile-time target, not by runtime sniffing of Termux,
proot, or Android environment markers. Runtime filesystem checks are allowed
only for graceful degradation (for example, whether a fallback shell is
executable), never to choose the platform identity. A Linux binary running in a
proot distribution is therefore Linux, not Android, and cannot accidentally
receive Termux path policy.

## Supported environments

| Environment | Status | Assumptions and limitations |
| --- | --- | --- |
| Native Termux on Android, `aarch64-linux-android` | Supported | Shipped fork artifact. Android API 24+/bionic, NDK r28c build, Termux prefix `/data/data/com.termux/files/usr`, Termux `HOME` with XDG overrides honored. Shell defaults are Termux `sh`; portable-pty has its own fallback. No self-update or background update checks, no logind power/shutdown monitor, no SSH multiplexing, no `/tmp` fallback. Process facts depend on readable same-UID procfs; open-file/env/cmdline facts are best-effort. Clipboard requires an external helper and otherwise no-ops. Android/Termux process suspension and wake locks are outside Herdr's control. |
| Linux aarch64 glibc/musl binary in a proot distribution (for example proot-distro Debian/Ubuntu) | Not an Android target; ordinary Linux behavior | May run where Linux userland/binary compatibility exists, but is not tested or supported by the Termux contract. Uses Linux policy: `/bin/sh`, `/etc/ssh/ssh_config`, `/tmp` fallback, SSH multiplexing enabled, and normal Linux/package self-update policy. Must not be classified as native Termux. |
| Other Android terminal/shell environments (non-Termux terminal apps, adb shell, system shells) | Unsupported | The Android build assumes the Termux prefix. Core default pane/command shell is the Termux `sh` path; there is no `/system/bin/sh` fallback in core shell selection. Explicit config/`SHELL` overrides are best-effort only. |
| Non-aarch64 Termux (armv7, i686, x86_64) | Unsupported distribution | The installer rejects non-aarch64 Termux. `crates/ghostty-vt/build.rs` contains an x86_64 Android Zig target mapping for build configuration, but only `herdr-termux-aarch64` is built, published, installed, and supported. |
| Android GUI/AAB packaging, rooted system installs, Termux:API integration | Non-goal | Fork support is a Termux CLI binary only. |

## Capability contract

Core code consumes these capabilities without `target_os` conditionals.
"Shared" below means the existing Unix/Linux implementation; #68/#69 move the
Android overrides behind the provider boundary.

| Capability | Contract | Native Termux outcome | Owner |
| --- | --- | --- | --- |
| Pane and command shell | Shell resolution order is configured `default_shell`, then non-empty `$SHELL`, then platform default. Detached custom commands, custom-command PTYs, and scrollback editor use the platform command shell. | Default pane/command shell is `/data/data/com.termux/files/usr/bin/sh`. Explicit config/`$SHELL` wins. | Android provider supplies default/command shell; shared Unix owns quoting and argv construction. |
| Config, state, and data directories | `XDG_CONFIG_HOME`/`XDG_STATE_HOME` win; otherwise `$HOME/.config/herdr` and `$HOME/.local/state/herdr`; sessions and sockets live under the config directory; `HERDR_CONFIG_PATH` still overrides the config file. | Same shared Unix resolution using Termux `HOME`. No Android-specific path constant. | Shared Unix/config I/O; no Android branch. |
| PTY and terminal | Unix PTY backend plus vendored libghostty terminal. Core launches explicit shell/argv and consumes shared Unix resize, signal, and grid behavior. | Bionic libghostty built through the Android NDK/libc description; shared Unix PTY behavior. | Shared Unix PTY; build-time Android support in `crates/ghostty-vt/build.rs`. |
| Process and foreground-job inspection | Platform returns foreground jobs from procfs (`stat`, process group, `tty` foreground group, bounded task/children walk), cwd, argv, start token, live pane process group, available shell, session process IDs, and signal helpers. | Shared Linux `/proc` implementation. Same-UID procfs facts are required for process-based agent/foreground detection; if unreadable, the probe degrades without panic or mis-attribution. | Shared Linux procfs; Android provider declares availability if #69 adds explicit flags. |
| Process open-file inspection | `process_open_file_paths` is best-effort `/proc/<pid>/fd` enumeration: unreadable descriptors and non-path targets are skipped, and pid 0 or unreadable directories return empty. Never an error and never required for a session to work. | Best-effort. Freebuff discovery must continue through PID/project-log evidence when open-fd evidence is empty. `environ`/`cmdline` reads are likewise optional facts. | Shared Linux; optional capability, no Android special case in core. |
| Self-update | Manual `herdr update` and startup `auto_update` follow a platform update policy. Disabled means fail explicitly before network/channel work and skip background checks entirely. | Disabled: `self_update` returns an explicit error (currently pointing at the `herdr-termux` installer); `auto_update` returns before logging, fake-version handling, network access, or update-ready events. Users update out-of-band via the installer/package manager. | Android provider supplies update policy; `src/update.rs` consumes it. |
| OS services and server lifecycle | Shared Unix supports direct detached daemon startup via `setsid` and `getsid` detached-server identity. Platform service monitors may return `None` when the host has no supported service manager. | Detached server supported by shared Unix. No logind system D-Bus power or shutdown monitor; both monitors are disabled/`None`. No launchd/systemd unit integration. | Android provider returns disabled service handles; logind adapters are Linux-only. |
| SSH and remote bridge | Shared Unix owns SSH transport, remote bridge, control sockets, and SSH-agent helpers. Platform supplies SSH config paths, multiplexing policy, and temp/socket path policy. | System SSH config is `/data/data/com.termux/files/usr/etc/ssh/ssh_config`; SSH multiplexing is disabled because OpenSSH `%C` expansion plus staging suffix exceeds the Unix socket path limit; `/tmp` is never used as a fallback base; remote bridge endpoint stays in the private temp directory and reports an overlong path instead of choosing `/tmp`. Remote bridge idle timeout capability is advertised. | Shared Unix transport plus Android path/socket policy. |
| Clipboard | Shared Linux helper commands are best-effort with a bounded timeout; missing helpers return `false`/`None`. | Degraded; no guaranteed clipboard helper in Termux. | Shared Linux helper path; no Android branch. |

Existing `PlatformCapabilities` remain: `live_handoff` and
`direct_terminal_attach` are true on Unix (including Android), and
`preserve_legacy_doubled_escape_input` is false on Android. #68/#69 extend the
capability surface for Android-sensitive behavior rather than adding raw
conditionals to core callers.

## Ownership boundaries

- **Shared Unix** (`src/platform/mod.rs`, `unix_common.rs`, `ssh_agent.rs`,
  `remote_bridge.rs`, `unix_image_files.rs`, `client_state.rs`) owns POSIX
  primitives, signals, PTY plumbing, sockets, file replacement, SSH transport,
  quoting, terminal grid/input behavior, and detached daemon startup.
- **Shared Linux-family implementation** (`src/platform/linux.rs`, module
  `linux/clipboard.rs`) owns procfs process/session inspection, Linux shell
  quoting/argv helpers, deleted-binary launch resolution, and clipboard helper
  execution. It serves both Linux and Android; Android differences are supplied
  as policy values/replacements instead of internal `cfg!(target_os = "android")`
  checks.
- **Android provider** (new/consolidated in #68/#69, for example
  `src/platform/android.rs`) owns only Android/Termux policy: default pane and
  command shells, Termux SSH config path, disabled SSH multiplexing, no `/tmp`
  fallback, disabled self-update/background update checks, disabled logind
  monitors, and capability flags. Core modules (`src/pane.rs`, `src/update.rs`,
  etc.) contain no Android target branches after #68.
- **Build/release/install surfaces** are target-specific by design and remain
  outside runtime platform branching: `crates/ghostty-vt/build.rs`, Termux
  workflows, fork release/preview asset wiring, `distribution/install.sh`, and
  release manifest scripts.
- **Vendor code** keeps at most tracked fork patches; see the portable-pty
  decision below.

## Portable-pty shell fallback decision

`vendor/portable-pty/src/cmdbuilder.rs` currently has a fork-local Android
`get_shell()` fallback returning `/data/data/com.termux/files/usr/bin/bash` when
that path is executable and `/system/bin/sh` otherwise, instead of the passwd
database lookup. It affects portable-pty's injected `SHELL` base environment
when `SHELL` is absent and its default-program/fallback shell resolution.

Core pane selection already resolves config/`$SHELL`/platform default and passes
a concrete shell to portable-pty; login-shell mode also sets `SHELL` explicitly.
The vendor fallback is only a safety net and must not become the primary source
of core shell policy.

Disposition (#70): keep the behavior while core passes an explicit shell, but
track it either as a documented fork patch under `vendor/patches/portable-pty/`
with an entry in `vendor/portable-pty.patches.md` (rationale, vendored base,
touched files, verification, removal condition) or as an upstreamable fix whose
landing removes the local patch. No untracked vendor divergence is accepted.

## Self-update decision

Self-update and background update checks are intentionally disabled for the
Android target. `herdr update` fails explicitly with no network or channel
mutation, and startup does not check for updates, save release notes, or emit
update-ready events. Updates are installed out-of-band (installer/package
manager). The current error message names the `herdr-termux` installer; #69/#71
must align that wording with the documented install/update flow without
re-enabling in-app self-update. Re-enabling Android self-update requires a
documented atomic replacement path compatible with Termux/bionic and tests, and
is not in scope here.

## Existing Android branches and changes inventory

| Location / site | Current behavior | Classification | Disposition |
| --- | --- | --- | --- |
| `src/platform/mod.rs::DEFAULT_PANE_SHELL` | `cfg!(android)` selects Termux `/usr/bin/sh`, otherwise `/bin/sh`. | Runtime capability policy. | Move to Android provider default shell in #68/#69; keep platform-neutral `pane::default_pane_shell` consumer. |
| `src/platform/mod.rs` cfg gates adding Android to Linux/macOS/shared sets: `launch_executable` exclusion, `detach_server_daemon_command`, `current_process_is_detached_server_daemon`, `REMOTE_BRIDGE_IDLE_TIMEOUT_SUPPORTED`, `linux` module selection, `fallback` exclusion, `available_pane_shell_from_job`, `is_powershell_process_name`, `interactive_unix_shell_command`, `process_agent_hint` fallback, `parse_agent_env_hint`, and related test cfgs | Android compiles the Linux-family provider and shared Unix helpers. | Compile-time platform wiring. | Replace ad-hoc `linux, android` lists with explicit provider selection over shared Unix/Linux base in #68; preserve behavior. |
| `src/platform/mod.rs` fallback `monitor_host_power` / `monitor_host_shutdown`; `src/platform/linux.rs` gated `shutdown` module and ungated `power` module/re-export; `linux/power.rs` zbus logind watcher | Shutdown is Linux-only; power module still compiles for Android although the module-level fallback also covers Android and returns `None`. | Accidental leakage / service policy not explicit. | Gate logind adapters to Linux and make the Android provider return disabled monitors explicitly in #68/#69; remove duplicate/shadowed wiring. |
| `src/platform/linux.rs::command_shell` | `cfg!(android)` selects Termux `/usr/bin/sh`; used by `raw_command_argv`, detached custom commands, custom-command PTY builder, and `scrollback_editor_argv`. | Runtime capability policy. | Move to Android provider command-shell capability in #68/#69; shared Linux keeps `/bin/sh`. |
| `src/platform/unix_common.rs::remote_ssh_config_paths` | Android uses Termux `usr/etc/ssh/ssh_config` and disables multiplexing. | Runtime path/socket policy. | Move to Android provider policy in #68/#69. |
| `src/platform/unix_common.rs::create_remote_ssh_config_dir` | Android skips the `/tmp` fallback base. | Runtime temp/socket policy. | Move to Android provider policy in #68/#69. |
| `src/platform/unix_common.rs::remote_bridge_endpoint_path` | Android returns the private-temp short path instead of choosing `/tmp`, allowing an overlong-path error. | Runtime temp/socket policy. | Move to Android provider policy in #68/#69; preserve overlong-path reporting. |
| `src/update.rs::self_update` and `::auto_update` | `cfg!(android)` returns an explicit self-update error or returns immediately from background update. | Runtime capability policy leaking into core. | Move behind update/platform capability in #68/#69; preserve no-network, no-background-check behavior and explicit error wording alignment. |
| `src/pane.rs` production `default_pane_shell` | Uses `crate::platform::DEFAULT_PANE_SHELL`; no Android target branch. | Shared consumer. | Keep. |
| `src/pane.rs` test `pane_shell_without_shell_env_uses_termux_prefix` | `#[cfg(target_os = "android")]` asserts Termux default shell path. | Test-only target conditional in core. | Move to platform contract/provider tests or consume exported testable default in #68; avoid hardcoded duplicate path. |
| `src/platform/mod.rs` tests `detached_custom_command_preserves_unix_login_shell_flag`, `pane_custom_command_builder_preserves_unix_shell_flag`; `src/platform/linux.rs` scrollback test | Tests select expected shell with `cfg!(android)` or `command_shell()`. | Test-only platform expectation. | Test through platform capability/constant in #68/#69; keep platform-owned. |
| `vendor/portable-pty/src/cmdbuilder.rs::get_shell` | Android fallback returns Termux `bash` if executable, else `/system/bin/sh`; not listed in `vendor/portable-pty.patches.md`. | Untracked vendor fork patch. | Track as indexed patch or upstream fix in #70 (see portable-pty decision). |
| `crates/ghostty-vt/build.rs` | Maps `aarch64-linux-android`/`x86_64-linux-android` to Zig API 24 targets; passes `LIBGHOSTTY_VT_ANDROID_LIBC` via `--libc`. | Build-time platform support. | Keep; document build contract in #71. x86_64 mapping does not imply supported distribution. |
| `.github/workflows/termux-aarch64.yml` | Reusable NDK/API 24/Zig cross-build producing `herdr-aarch64-linux-android` artifact; verifies bionic/linker64 and 16 KiB page flags. | CI/build support. | Keep; review/align with #68/#71 as needed. |
| `.github/workflows/termux-release.yml` | `termux-*` tag workflow publishing `herdr` and checksum. | CI/release support. | Keep or retire in release tooling if superseded; not a runtime branch. |
| `.github/workflows/preview.yml` and `.github/workflows/release.yml` | Add Termux build job, artifact packaging, optional `herdr-termux-aarch64` asset/manifest wiring. | CI/release support. | Keep; release CI owns generated preview/manifest output. |
| `distribution/install.sh` | Detects Linux+`uname -o = Android` as `termux`; rejects non-aarch64; requires `termux-aarch64` manifest URL/SHA-256; default install dir `$HOME/.local/bin`. | Installer platform policy. | Keep; #71 documents install/upgrade/uninstall and aligns with update message. |
| `scripts/changelog.py`, `scripts/release.py`, `scripts/test_changelog.py`, `scripts/test_unix_installer.py` | Optional `termux-aarch64` asset target/name, release asset validation, manifest parsing tests, and installer Termux tests. | Release/manifest/installer support. | Keep; update with release/installer changes; `termux-aarch64` remains optional in manifest schema. |
| `distribution/latest.json` | Generated manifest currently includes a `termux-aarch64` asset/checksum. | Generated release output. | Do not hand-edit; release workflow owns it. |
| `src/detect/mod.rs` Freebuff glibc-loader test fixtures | Synthetic test strings use Termux loader and config paths. | Test data, not an Android branch. | Keep as generic loader detection coverage; no platform move required. |

## Follow-up implementation plan

1. **#68 — platform/provider isolation.** Introduce the Android provider or
   shared Unix base + Android overrides, move shell/temp/SSH path/update policy
   out of `unix_common.rs`, `linux.rs`, `update.rs`, and platform tests, gate
   logind adapters to Linux, and remove core Android target branches while
   preserving non-Android behavior.
2. **#69 — capability-gated behavior.** Implement the capability outcomes above
   for shells, paths, procfs open-file/process degradation, PTY, self-update,
   and OS services; ensure Freebuff discovery works when open-fd inspection is
   empty; add pure unit tests for capability selection/fallback on all targets;
   keep runtime environment checks out of policy.
3. **#70 — portable-pty patch tracking.** Record the Android shell fallback as a
   documented fork patch with index entry and verification, or land an upstream
   fix and remove the local patch.
4. **#71 — user documentation.** Document supported environments, installation,
   upgrade/uninstall, limitations (including disabled self-update), build
   commands, and a Termux verification checklist, consistent with Freebuff docs.

## Explicit non-goals

- Android GUI/AAB packaging, non-Termux terminal support, or root/system
  installers.
- Runtime detection of Termux/proot/Android markers as platform policy.
- Re-enabling in-app self-update on Android.
- Adding CLI screen-classification or detection-engine tests.
- Changing non-Android platform behavior.
