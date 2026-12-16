# Freebuff manifest hot-reload smoke procedure

Status: procedure recorded
Issue: #79 (follow-up to #77)
Baseline run date: 2026-12-16
Baseline versions: Herdr `herdr 0.9.5`, Freebuff CLI `0.2.38`, bundled manifest
`src/detect/manifests/freebuff.toml` version `2026.12.15.3`

This procedure repeats the live Freebuff compatibility check against the bundled
manifest without changing bundled rules. It complements the
[Freebuff detection gate audit and live evidence](freebuff-detection-evidence.md)
and the disposable-session workflow in
`.agents/skills/herdr-throwaway-repro/SKILL.md`.

The helper `scripts/freebuff_detection_smoke.py` automates the safety-critical
and tedious parts: isolated Herdr config/state, the pre-existing override check,
exact manifest staging, `reload-agent-manifests` verification, detection/ANSI/
explain capture, outcome recording, and exact temporary-override cleanup.
Creating the disposable named session and driving the real Freebuff UI remain
explicit operator steps because they need live terminal interaction.

## Safety invariants

- Never run the smoke in the default Herdr session. Create a unique disposable
  named session and close only the outer pane created for it.
- Check for a pre-existing override **before** writing or copying the manifest.
  The helper stages the override inside an isolated `XDG_CONFIG_HOME` under the
  run directory and refuses if the target override path already exists. It
  never writes or removes `~/.config/herdr/agent-detection/freebuff.toml` (or
  the debug `herdr-dev` equivalent).
- If doing a manual shared-config run instead, check the platform config path
  before copying and abort when an override exists. Never overwrite or delete a
  pre-existing user override without alignment; preserve exact bytes and
  restore them if such a run is explicitly arranged.
- Do not use `pkill`, broad process matching, guessed PIDs, or destructive
  prompts. Do not spend paid agent tokens without approval; use harmless
  minimal prompts and reject pending actions.
- Only remove the temporary override if its SHA-256 still matches the staged
  manifest. The helper refuses to remove a file that changed after staging.
- On Termux/Android, follow the platform isolation notes below: no `/var/tmp`
  or `/tmp` fallback, no global config edits, and keep the Termux toolchain and
  binary paths intact.

## Platform isolation (Termux/Android included)

The helper always isolates Herdr's config, state, and runtime environment for
the smoke:

| Variable | Value under the run directory |
| --- | --- |
| `XDG_CONFIG_HOME` | `$RUN/config` |
| `XDG_STATE_HOME` | `$RUN/state` |
| `XDG_RUNTIME_DIR` | `$RUN/runtime` |
| `HERDR_CONFIG_PATH` | `$RUN/config/<app-dir>/config.toml` |
| Temporary override | `$RUN/config/<app-dir>/agent-detection/freebuff.toml` |

`<app-dir>` is `herdr` for installed release builds and `herdr-dev` for debug
builds. Pass the matching `--app-dir` and, for a checkout binary, `--herdr-bin`.
The isolated test config disables onboarding and remote manifest checks and
enables `[experimental].allow_nested = true`; it does not inherit the user's
global config or override.

Run-directory placement follows the platform environment:

- Use `TMPDIR` when set. On Termux this is normally `$PREFIX/tmp`.
- Keep the run directory path short: named-session sockets are Unix domain
  sockets, and long paths under `$PREFIX/tmp` can exceed the `sockaddr_un`
  `sun_path` limit. Pass an explicit short `--run-dir` when needed.
- Otherwise use `$PREFIX/tmp` when `PREFIX` is set (Termux), never `/var/tmp`
  or `/tmp` as a fallback.
- On Unix workstations use `/var/tmp` when it exists and is writable; otherwise
  use Python's `tempfile` directory. Always pass an explicit `--run-dir` when
  you need a known path.

Keep `PREFIX`, `PATH`, and the native Android/bionic loader unchanged. Run the
installed Termux `herdr`/`freebuff` binaries (or a checkout build with its
documented toolchain); do not install a glibc shim or modify the user's shell
configuration for the smoke. Herdr's Android platform policy honors the XDG
overrides; the helper also clears inherited session/socket selection for every
command it sends to the disposable session.

## Repeatable steps

### 1. Record versions and create the isolated run

From the repository root, check the binaries and choose a unique session and
run directory. The helper checks the target override before writing anything
and records the versions, manifest digest, and paths in `metadata.json`.

```bash
HERDR_BIN=herdr          # or the absolute path to a checkout build
SMOKE_APP_DIR=herdr      # use herdr-dev for a debug build
SMOKE_SESSION="smoke-freebuff-$(date +%Y%m%d-%H%M%S)-$$"

if [ -n "${TMPDIR:-}" ]; then
  RUN_PARENT="$TMPDIR"
elif [ -n "${PREFIX:-}" ]; then
  RUN_PARENT="$PREFIX/tmp"
elif [ -d /var/tmp ] && [ -w /var/tmp ]; then
  RUN_PARENT=/var/tmp
else
  RUN_PARENT="$HOME/.cache"
fi
SMOKE_RUN="$RUN_PARENT/herdr-freebuff-smoke-$(date +%Y%m%d-%H%M%S)-$$"

# Record whether a user-global override exists; never modify or remove it.
USER_CONFIG_ROOT="${XDG_CONFIG_HOME:-$HOME/.config}"
USER_OVERRIDE="$USER_CONFIG_ROOT/$SMOKE_APP_DIR/agent-detection/freebuff.toml"
if [ -e "$USER_OVERRIDE" ] || [ -L "$USER_OVERRIDE" ]; then
  echo "user override exists (untouched by isolated run): $USER_OVERRIDE"
else
  echo "no pre-existing user override at $USER_OVERRIDE"
fi

python3 scripts/freebuff_detection_smoke.py stage \
  --manifest src/detect/manifests/freebuff.toml \
  --run-dir "$SMOKE_RUN" \
  --app-dir "$SMOKE_APP_DIR" \
  --herdr-bin "$HERDR_BIN" \
  --session "$SMOKE_SESSION"
```

`stage` refuses to continue if the target override already exists, if the
manifest is not a valid Freebuff TOML manifest, or if the run directory is not
empty. It copies the exact manifest bytes to the isolated override path after
the check, writes the isolated config, records the user-global override path
and digest (if any) without modifying it, and prints the environment for the
next step. Cleanup verifies that the recorded user-global override state is
unchanged.

### 2. Validate the isolated config and launch the disposable session

Follow `.agents/skills/herdr-throwaway-repro/SKILL.md`: create one outer shell
pane, save its returned pane ID, and launch the named session only inside that
pane. Validate the isolated config first.

```bash
# Parent-session command: target the disposable session's isolated config.
env -u HERDR_SOCKET_PATH -u HERDR_CLIENT_SOCKET_PATH -u HERDR_SESSION \
    -u HERDR_WORKSPACE_ID -u HERDR_TAB_ID -u HERDR_PANE_ID \
    XDG_CONFIG_HOME="$SMOKE_RUN/config" \
    XDG_STATE_HOME="$SMOKE_RUN/state" \
    XDG_RUNTIME_DIR="$SMOKE_RUN/runtime" \
    HERDR_CONFIG_PATH="$SMOKE_RUN/config/$SMOKE_APP_DIR/config.toml" \
    "$HERDR_BIN" config check

# Create an outer pane in the current tab without moving focus. Read the
# returned outer pane ID from the command output; token form avoids quoting.
herdr pane split --current --direction down --no-focus --cwd "$SMOKE_RUN"
outer_id="<outer pane id from pane split output>"

# Launch the named nested session in that outer pane.
herdr pane run "$outer_id" \
  env -u HERDR_SOCKET_PATH -u HERDR_CLIENT_SOCKET_PATH -u HERDR_SESSION \
      -u HERDR_WORKSPACE_ID -u HERDR_TAB_ID -u HERDR_PANE_ID \
      XDG_CONFIG_HOME="$SMOKE_RUN/config" \
      XDG_STATE_HOME="$SMOKE_RUN/state" \
      XDG_RUNTIME_DIR="$SMOKE_RUN/runtime" \
      HERDR_CONFIG_PATH="$SMOKE_RUN/config/$SMOKE_APP_DIR/config.toml" \
      "$HERDR_BIN" --session "$SMOKE_SESSION"
```

Define the parent-side addressing helper used for the disposable session only.
Every command sent to the disposable session clears inherited socket/session
variables and selects `$SMOKE_SESSION` explicitly:

```bash
smoke_herdr() {
  env -u HERDR_SOCKET_PATH -u HERDR_CLIENT_SOCKET_PATH -u HERDR_SESSION \
      -u HERDR_WORKSPACE_ID -u HERDR_TAB_ID -u HERDR_PANE_ID \
      HERDR_SESSION="$SMOKE_SESSION" \
      XDG_CONFIG_HOME="$SMOKE_RUN/config" \
      XDG_STATE_HOME="$SMOKE_RUN/state" \
      XDG_RUNTIME_DIR="$SMOKE_RUN/runtime" \
      HERDR_CONFIG_PATH="$SMOKE_RUN/config/$SMOKE_APP_DIR/config.toml" \
      "$HERDR_BIN" "$@"
}
```

Wait for the named session API before continuing, and inspect the outer pane
to catch startup errors:

```bash
ready=0
for attempt in $(seq 1 30); do
  if smoke_herdr pane list >/dev/null 2>&1; then ready=1; break; fi
  sleep 1
done
[ "$ready" = 1 ] || { echo "disposable session did not become ready"; exit 1; }
herdr pane read "$outer_id"

smoke_herdr pane list
```

Read the disposable root pane ID from that list and confirm its cwd and
foreground process before starting Freebuff:

```bash
pane="<root pane id from disposable smoke_herdr pane list>"
smoke_herdr pane get "$pane"
smoke_herdr pane run "$pane" freebuff
```

For a wrapper that hides the Freebuff process from native discovery, record
the reason and set `HERDR_AGENT=freebuff` only on that pane; do not change the
user's global environment. Confirm Freebuff is recognized with
`smoke_herdr agent explain "$pane" --json`; the active manifest is still the
bundled one until the reload step.

### 3. Reload the local override and verify the active manifest

Run the helper reload against the disposable session. It invokes
`herdr server reload-agent-manifests`, then checks
`herdr server agent-manifests --json` and requires `freebuff` to have
`source_kind = "local override"`, `source` equal to the staged override path,
and `active_version` equal to the manifest version recorded at staging.

```bash
python3 scripts/freebuff_detection_smoke.py reload --run-dir "$SMOKE_RUN"
```

The command and manifest entry are saved in `$SMOKE_RUN/reload.json`. If this
fails with a source/bundled mismatch, verify `--app-dir` (`herdr` vs
`herdr-dev`) and the launch environment before changing anything.

### 4. Exercise the real Freebuff states and capture each outcome

Drive only the disposable pane with harmless, minimal prompts. Use the helper
for each capture; it saves `detection.txt`, `detection.ansi`, `visible.ansi`,
`explain.json`, `pane.json`, and `summary.json` under
`$SMOKE_RUN/evidence/NNN-<label>/`, and records the versions and outcome in
`$SMOKE_RUN/outcomes.json`.

Check list to cover; capture each state that is reachable and record the
attempt and reason when one is not:

1. **New-chat idle** — immediately after Freebuff reaches its prompt, before
   submitting a prompt or after `/new`. Capture a normal-height pane.
2. **Startup working** — submit a harmless prompt such as
   `Reply with exactly: ready. Do not inspect files or run tools.` and capture
   while the startup box is visible.
3. **Working status** — capture after startup while the live status line is
   visible, without waiting for completion. Repeat with timed/tool variants if
   the CLI renders them.
4. **Active-session idle** — after the reply completes and the active-session
   prompt is visible (including dismissing a blocked dialog).
5. **Blocked ask-user dialog** — submit a harmless prompt such as
   `Use ask_user to ask me one multiple-choice question with three options.
   Do not inspect files, run commands, or edit anything.` Capture the dialog,
   then send `esc` and capture the idle transition.
6. **Blocked alternatives where supported** — trust prompt (use a disposable
   temp repo with tracked `.agents/AGENTS.md`,
   `.agents/skills/probe/SKILL.md`, and `mcp.json`, never the project repo),
   login gate (an empty isolated `FREEBUFF_CONFIG_DIR` under `$SMOKE_RUN` only;
   never point it at user credentials), login error, takeover prompt, or plan/
   permission approvals. Use an unreachable local proxy (for example
   `HTTPS_PROXY=http://127.0.0.1:9`) only for a retry attempt. Never modify
   network or security settings for the host.
7. **Background work** — capture only if the installed Freebuff UI exposes a
   distinct background work state; otherwise record “not supported/unverified”.
8. **Layout variations** — repeat active-session idle and working status in a
   narrow/compact pane (for example a split with a small row count) and record
   the viewport rows from the captured pane JSON.

Example commands for the baseline sequence:

```bash
# New-chat idle
python3 scripts/freebuff_detection_smoke.py capture \
  --run-dir "$SMOKE_RUN" --pane "$pane" --label new-chat-idle

# Startup/working: submit the minimal prompt, then capture while it is visible.
smoke_herdr agent prompt "$pane" \
  "Reply with exactly: ready. Do not inspect files or run tools."
python3 scripts/freebuff_detection_smoke.py capture \
  --run-dir "$SMOKE_RUN" --pane "$pane" --label startup-working \
  --expect-state working --expect-rule freebuff_startup

# Wait for completion, then capture active-session idle when available.
smoke_herdr agent wait "$pane" --until idle --timeout 60000
python3 scripts/freebuff_detection_smoke.py capture \
  --run-dir "$SMOKE_RUN" --pane "$pane" --label active-session-idle

# Ask-user blocked, then Esc back to idle.
smoke_herdr agent prompt "$pane" \
  "Use ask_user to ask me one multiple-choice question with three options. Do not inspect files, run commands, or edit anything."
smoke_herdr agent wait "$pane" --until blocked --timeout 60000
python3 scripts/freebuff_detection_smoke.py capture \
  --run-dir "$SMOKE_RUN" --pane "$pane" --label ask-user-blocked
smoke_herdr agent send-keys "$pane" esc
smoke_herdr agent wait "$pane" --until idle --timeout 30000
python3 scripts/freebuff_detection_smoke.py capture \
  --run-dir "$SMOKE_RUN" --pane "$pane" --label after-escape-idle
```

`--expect-state` and `--expect-rule` are optional assertions; omit them when
recording a new or known gap so the evidence still records the observed state.
If a transient startup/status state disappears before capture, record the
missed window as unverified rather than synthesizing screen text.

### 5. Cover optional OSC and session-identity hints where supported

Freebuff's relevant optional OSC behavior is state-only OSC 7501 program
status reporting and the terminal-title lifecycle; native screen detection
remains authoritative when neither is present. Every capture already saves
`pane.json` with `terminal_title`, `agent_status`, and `agent_session`, plus
`explain.json` showing `screen_detection_skipped` and skip reasons.

- Inspect `pane.json` for the title before and after `/new` or its aliases and
  record whether the previous chat identity clears as expected. Do not read or
  edit Freebuff logs or credentials.
- If the installed Freebuff emits OSC 7501 state reports, capture `explain.json`
  and `pane.json` for each reported state and record whether the state follows
  the report while `agent_session` keeps the native identity. OSC 7501 must
  never create or change a chat id.
- If the installed CLI does not emit OSC 7501, record “not emitted/unverified”
  in the run outcome. Do not emit raw control sequences into the Freebuff pane
  to fake a screen capture; if a separate shell probe is used for engine
  behavior, keep it out of the Freebuff evidence and label it separately.

### 6. Record the run

Keep the helper's JSON outputs and summarize the run in the
[detection evidence audit](freebuff-detection-evidence.md) or an adjacent dated
record. Each recorded outcome must include:

- Date, host/platform (include Termux/Android when applicable), Herdr binary
  and version, Freebuff CLI version, manifest version and SHA-256, and whether
  a user-global override existed (and was untouched).
- Disposable session name, root/outer pane IDs, isolated run path, and the
  launch/addressing commands used.
- For each state/transition: exact prompt or command, observed detection
  signals, `state`, `matched_rule`, `fallback_reason`, visibility flags,
  `screen_detection_skipped`/skip reason, detection/visible ANSI result,
  viewport rows, title/`agent_session`, and status
  (`Verified`, `Partial`, `Gap`, or `Unverified` with reason).
- Any deviation from this procedure and cleanup status.

### 7. Cleanup

Cleanup is part of the smoke, including after a failed capture.

1. Dismiss any pending dialog with `esc`, exit Freebuff cleanly, and remove only
   probe repositories/config directories created under `$SMOKE_RUN` (for
   example isolated `FREEBUFF_CONFIG_DIR` or trust-probe files). Verify no
   harmless probe artifact remains.
2. Stop the disposable session with the installed session command, delete only
   that stopped session, and confirm it is gone from `herdr session list`.
3. Wait for the outer pane to return to its shell and close only `$outer_id`.
4. Remove the staged temporary override and, after saving any evidence you need,
   delete the disposable run directory:

```bash
python3 scripts/freebuff_detection_smoke.py cleanup --run-dir "$SMOKE_RUN"
# After recording/exporting the evidence:
python3 scripts/freebuff_detection_smoke.py cleanup \
  --run-dir "$SMOKE_RUN" --delete-run-dir
```

The helper deletes the override only if it still matches the staged manifest
digest; it refuses to remove a modified override or follow a symlink. It removes
only empty directories it created and refuses to delete a run directory while
the staged override remains. The user-global override path was never written;
verify it is unchanged if it existed before the run. Confirm the named session
is absent before deleting the run directory.

## Recorded outcomes

### Baseline run (2026-12-16)

Baseline evidence is recorded in
[`freebuff-detection-evidence.md`](freebuff-detection-evidence.md) from the #77
run: Herdr `herdr 0.9.5`, Freebuff CLI `0.2.38`, manifest `2026.12.15.3`,
disposable named session `repro-freebuff-77`. The manifest override was
removed and the prior absence of `~/.config/herdr/agent-detection/` restored;
the named session was stopped/deleted and only its outer pane was closed.

| State / attempt | Detection outcome | Status / finding |
| --- | --- | --- |
| New-chat idle (normal-height pane) | `state=idle`, `matched_rule=null`, fallback `default_known_agent_idle_fallback`, `visible_idle=false` | **Gap** — `prompt_idle` requires active-session `✕ End session` |
| Startup working | `state=working`, `freebuff_startup`, `visible_working=true` | **Verified** |
| Active-session idle (normal-height pane, including after Esc from ask-user) | `state=idle`, `prompt_idle`, `visible_idle=true` | **Verified** |
| Working status (`thinking...`) | `state=working`, `freebuff_working_status`, `visible_working=true` | **Partial** — only untimed `thinking...`; `working...` and timer variants unverified |
| Blocked ask-user dialog | `state=blocked`, `ask_user_blocked`, `visible_blocker=true`; Esc returned to `prompt_idle` | **Verified** |
| Compact active-session idle (13-row split) | `state=idle`, fallback only, `visible_idle=false` | **Gap** — geometry-dependent `prompt_idle` |
| Login gate (empty isolated `FREEBUFF_CONFIG_DIR`) | `state=idle`, fallback only, `visible_blocker=false` | **Gap** — current copy lacks the rule's second invariant |
| Connection retry (unreachable local proxy) | `state=working`, `freebuff_startup` masked the retry; `freebuff_connection_retry` did not match | **Gap** — copy/placement drifted and startup has higher priority |
| Trust prompt | Not reproduced | **Unverified** — trigger/UI not observed |
| Login error, takeover, background, permission/plan approval, session-expired, update/restart, in-turn retry, timer variants | Not triggered; no distinct background screen surfaced | **Unverified** |

Baseline ANSI note: every captured detection `--format ansi` snapshot was
byte-identical to `--format text` with zero CSI sequences, so styling was not
load-bearing in observed matches; styling-dependent behavior remains
unverified. OSC 7501 emissions were not observed in the baseline run; title and
`agent_session` were not yet captured by the legacy helper, so future runs must
record them through `pane.json` and `explain.json` as described above.

### #80 manifest update run (2026-12-16)

The `2026.12.16.1` bundled/published manifest update and its live revalidation
using this procedure are recorded in
[`freebuff-manifest-sync.md`](freebuff-manifest-sync.md). That run used Herdr
`0.9.5`, Freebuff `0.2.38`, a short explicit run directory to stay within Unix
socket path limits, and the same staged-override/cleanup helper.

Use `python3 scripts/agent_detection_manifest_check.py` for bundled/published
manifest validation and `python3 -m unittest scripts.test_freebuff_detection_smoke`
for the helper tests on hosts without `just` (including Termux).
