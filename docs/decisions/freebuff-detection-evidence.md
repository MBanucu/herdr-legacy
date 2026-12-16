# Freebuff detection gate audit and live evidence

Status: audit recorded
Issue: #77
Run date: 2026-12-16
Manifest audited: `src/detect/manifests/freebuff.toml` version `2026.12.15.3`

This record is the #77 reference for the bundled Freebuff screen-detection
manifest. It records the gate audit and versioned live evidence only; it does
not change the manifest, detection engine, or bundled rule IDs. Manifest
corrections and new or changed rules belong to #78 and later work.

The repeatable workflow for re-running this smoke after a manifest or Freebuff
CLI change is in
[`freebuff-detection-smoke-procedure.md`](freebuff-detection-smoke-procedure.md),
with guarded staging, reload, capture, and cleanup helpers in
`scripts/freebuff_detection_smoke.py`. The outcomes below remain the baseline
for these versions; new runs should follow that procedure and record the same
versioned per-state results.

The #80 manifest update that addresses the evidenced gaps below, its
bundled/published synchronization and catalog-exception rule, and live
revalidation against Freebuff 0.2.38 are recorded in
[`freebuff-manifest-sync.md`](freebuff-manifest-sync.md).

## Version and method

| Item | Value |
| --- | --- |
| Herdr | `herdr 0.9.5` (installed binary) |
| Freebuff CLI | `freebuff 0.2.38` (`freebuff doctor` reported 0.2.39 available; the update was not applied, so the binary stayed 0.2.38) |
| Manifest version | `2026.12.15.3` |
| Manifest under test | Exact copy of the bundled `src/detect/manifests/freebuff.toml` written to the local override path `~/.config/herdr/agent-detection/freebuff.toml` |
| Disposable runtime | Named nested Herdr session `repro-freebuff-77` created with the `herdr-throwaway-repro` workflow and the manifest hot-reload loop |
| Model labels shown | `DeepSeek V4.1 Flash Efficient` and, after a later launch, `DeepSeek V4.1 Flash 10/17 · high`; model label was not used by any detection gate |

The override was loaded with `herdr server reload-agent-manifests` against the
disposable session. `herdr agent explain <pane> --json` confirmed
`manifest_source` pointed at the override and `manifest_version` was
`2026.12.15.3` for the captured states. See the
[repeatable smoke procedure](freebuff-detection-smoke-procedure.md) for the
isolated-session, pre-existing-override guard, capture, and restore/removal
steps used to reproduce this validation.

For each captured state:

```bash
herdr agent read <pane> --source detection --format text
herdr agent read <pane> --source detection --format ansi
herdr agent explain <pane> --json
```

Where a live state was available, the pane was driven through the real
Freebuff UI; no screen text was synthesized.

### Cleanup

The disposable session was stopped and deleted, and only the disposable outer
pane (`w4:p2`) was closed. The temporary local override was removed and the
pre-existing `~/.config/herdr/agent-detection/` absence was restored. Probe
repositories and config directories under `.local/tmp/` were removed after
the captures were summarized here.

## Versioned live evidence matrix

Status legend:

- **Verified** — a bundled rule matched the live state and produced the
  expected state/visibility.
- **Partial** — the rule matched the live state, but supported variants were
  not exercised.
- **Gap** — the live state was observed, but the bundled manifest missed it or
  routed it to a different rule.
- **Unverified** — the state could not be reproduced in this run.

| Date / version | State or attempt | Live signals observed in detection region | Detection outcome | Status / finding |
| --- | --- | --- | --- | --- |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | New-chat idle (no active session, normal-height pane) | Rounded prompt box, `Enter a coding task or / for commands`, training notice, model/footer lines; no `✕ End session` | `state=idle`, `matched_rule=null`, `fallback_reason=default_known_agent_idle_fallback`, `visible_idle=false` | **Gap** — `prompt_idle` requires active-session `✕ End session` |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Startup working | `Starting your model session… Your message is saved.` and `Esc: back to draft` in the startup box | `state=working`, matched `freebuff_startup`, `visible_working=true` | **Verified** |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Active-session idle (brief post-startup and after closing ask-user with Esc; normal-height pane) | `✕ End session` at right and rounded prompt-box top border | `state=idle`, matched `prompt_idle`, `visible_idle=true` | **Verified** |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Working status | Untimed `thinking...` and right-aligned `■ Esc` immediately above the rounded prompt-box top border | `state=working`, matched `freebuff_working_status`, `visible_working=true` | **Partial** — only untimed `thinking...` observed; `working...` and timer variants unverified |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Blocked ask-user dialog | `Some questions for you`, `Submit`, and live footer `↑↓ navigate • Enter select`; pressing Esc returned to matched `prompt_idle` idle | `state=blocked`, matched `ask_user_blocked`, `visible_blocker=true` | **Verified** — contains-substring `↑↓ navigate` matches the live footer |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Active-session idle in a 13-row split pane | `✕ End session` present, but prompt rendered compactly as `❯ ▍Enter a coding task...` without the rounded `╭─...╮` top border | `state=idle`, `matched_rule=null`, `fallback_reason=default_known_agent_idle_fallback`, `visible_idle=false` | **Gap** — `prompt_idle` is geometry-dependent and misses the compact layout |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Login gate (empty isolated `FREEBUFF_CONFIG_DIR`, minimal prompt) | `Open this URL in your browser to login:`, wrapped login URL, `⚠ The link wraps across lines — clicking it will cut it off. Press c to copy the full link instead.`, `[ Copy link (c) ]`; no `Press ENTER to login...` or `Waiting for login...` in bottom 12 lines | `state=idle`, `matched_rule=null`, `fallback_reason=default_known_agent_idle_fallback`, `visible_blocker=false` | **Gap** — current login screen does not match either `freebuff_login_gate` alternative |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Connection retry attempt (unreachable local proxy) | Lowercase `retrying...` above the startup box; startup box persisted for 60 s with no `Can't reach Freebuff's servers. Retrying… Try another network.` line | `state=working`, matched `freebuff_startup`, `visible_working=true`; `freebuff_connection_retry` did not match | **Gap** — current retry copy/placement differs and is masked by `freebuff_startup` |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Repository trust prompt attempt | Temp git repo with tracked `.agents/AGENTS.md`, `.agents/skills/probe/SKILL.md`, and `mcp.json` with `mcpServers`; Freebuff launched there and a minimal prompt was submitted; no trust prompt appeared | `state=idle`, `matched_rule=null`, fallback only | **Unverified** — trust prompt UI/trigger not reproduced |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Login error | Not triggered; empty-config flow reached the login gate instead | — | **Unverified** |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Takeover prompt (`Enter: take over` + `Esc: back to draft`) | Not triggered | — | **Unverified** |
| 2026-12-16 · Herdr 0.9.5 · Freebuff 0.2.38 · manifest 2026.12.15.3 | Background, permission/tool approval, plan approval, mid-run session-expired, update/restart, in-turn retry, timer variants | No separate background screen surfaced; remaining states not triggered | — | **Unverified** — explicitly left for #78 |

### ANSI/styling note

Every captured `--format ansi` snapshot was byte-identical to its `--format
text` snapshot and contained zero CSI (`ESC [`) control sequences, including
startup, working, ask-user, idle, compact-idle, login-gate, and trust-attempt
captures. Styling was therefore not load-bearing in any observed match; the
observed rules rely on text, glyphs, and layout geometry. Styling-dependent
behavior remains unverified if a future CLI adds style-only controls.

## Manifest gate audit

Engine semantics for this manifest: top-level `contains`, `regex`, and
`line_regex` lists are implicit AND; `all` is explicit AND; `any` is explicit
OR (at least one branch must match); `not` is a list whose entries are
alternatives that each exclude a match. All rules use a bounded
`bottom_non_empty_lines` region (12 lines, or 20 for `ask_user_blocked`); none
use whole-screen or `whole_recent` matching.

| Rule (state, priority, region) | Invariant, alternative, and exclusion gates | Incidental-match audit | Evidence status and #78 implication |
| --- | --- | --- | --- |
| `freebuff_trust_prompt` (blocked, 990, bottom 12) | **Invariants:** two long exact lines in `contains` (implicit AND): `Only load them if you trust this repository.` and `Load and run these? [y/N]`. **Alternatives:** none. **Exclusions:** `✕ End session` or rounded prompt top border. | Bounded region and distinctive wording avoid whole-pane matching; idle chrome is excluded. A stale transcript containing both lines without idle chrome could still match, but is unlikely; not observed. | **Unverified.** Trust trigger/UI did not appear under 0.2.38 with a tracked `.agents`/`mcp.json` repo. #78 needs a live capture or an explicit stale/disposition decision. |
| `freebuff_takeover_prompt` (blocked, 980, bottom 12) | **Invariants:** `Enter: take over` and `Esc: back to draft` in `contains` (implicit AND). **Alternatives:** none. **Exclusions:** `✕ End session` or rounded prompt top border. | Two specific controls in a bounded region with idle-chrome exclusion; stale-transcript risk is low but not structurally ruled out. | **Unverified.** State not triggered. #78 needs a live takeover capture or an explicit disposition. |
| `freebuff_login_gate` (blocked, 970, bottom 12) | **Alternatives:** explicit `any` OR of (A) `Press ENTER to login...` or (B) paired `Open this URL in your browser to login:` + `Waiting for login...` (B uses implicit AND). **Exclusions:** `✕ End session` or rounded prompt top border. | Distinct login wording in a bounded region with idle-chrome exclusion; low incidental risk. Current live UI includes only the URL opener from B and lacks its second invariant. | **Gap.** Current login screen showed `Open this URL...`, URL-wrap warning, and `[ Copy link (c) ]`, but not `Waiting for login...`; outcome was fallback idle. #78 should recapture the login gate and encode current invariant/alternative controls. |
| `freebuff_login_error` (blocked, 960, bottom 12) | **Invariants:** `Error:` and `Please restart the CLI and try again` in `contains` (implicit AND). **Alternatives:** none. **Exclusions:** `✕ End session` or rounded prompt top border. | `Error:` is generic, but it is paired with an exact restart sentence in a bounded region and idle chrome is excluded. Stale error transcript remains a theoretical risk; not observed. | **Unverified.** Error screen not triggered. #78 should capture current error copy and confirm the pair remains specific. |
| `ask_user_blocked` (blocked, 950, bottom 20) | **Invariants:** `Some questions for you`, `Submit`, and `↑↓ navigate` in `contains` (implicit AND). **Exclusions:** working-status regex, `Starting your model session`, or `✕ End session` / rounded prompt top border (combined `not` OR). Larger 20-line region covers dialog height. | Live footer `↑↓ navigate • Enter select` proves substring matching for `↑↓ navigate`; header plus Submit plus navigation controls make an incidental transcript match unlikely, reinforced by working/startup/idle exclusions. | **Verified** live through dialog display and Esc dismissal back to idle. No manifest change indicated by this capture. |
| `freebuff_startup` (working, 730, bottom 12) | **Invariants:** `Starting your model session… Your message is saved.` and `Esc: back to draft` in `contains` (implicit AND). **Alternatives:** none. **Exclusions:** none (no idle/status opposite guards). | Two distinctive strings in a bounded region; low incidental risk from unrelated text. However, missing anti-idle guards means stale startup text in the bottom 12 lines could outrank `prompt_idle`; live retry state showed the startup box also masks the current `retrying...` condition. | **Verified** for startup. **Gap/follow-up:** #78 should decide whether startup needs opposite-statement guards and how it hands off to current retry states. |
| `freebuff_working_status` (working, 720, bottom 12) | **Invariant/pattern:** one multiline regex: lowercase `thinking...` or `working...`, optional `m s` timer, `■ Esc`, then immediate newline and rounded prompt-box top border. Alternatives are folded into the regex. **Exclusions:** none separate from the anchored pattern. | Strongest anti-stale gate: the status line must sit immediately above the rounded box border. Geometry-dependent: a compact layout lacking the rounded border would fail. | **Partial** — untimed `thinking...` matched live. `working...`, timed variants, and compact-layout rendering remain unverified; #78 should exercise them and consider layout coupling. |
| `freebuff_connection_retry` (working, 715, bottom 12) | **Pattern:** one multiline regex matching `Can't reach Freebuff's servers. Retrying… Try another network.` immediately above the rounded box border. **Alternatives:** none for current copy. **Exclusions:** `✕ End session`. | Anchored-above-border pattern avoids stale transcript text for the old UI; current UI renders lowercase `retrying...` above the startup box instead, which this rule does not match. | **Gap / unverified current form.** Live proxy failure matched `freebuff_startup` and never `freebuff_connection_retry`. #78 must recapture the current retry state and reconcile priority/placement with startup. |
| `prompt_idle` (idle, 100, bottom 12) | **Invariants:** explicit `all` AND of `✕ End session` and rounded prompt-box border line regex. **Alternatives:** none. **Exclusions:** working-status regex and `Starting your model session` (combined `not` OR). | Active-session marker plus layout border and opposite working/startup guards reduce stale matches in normal layout. New-chat idle lacks `✕ End session`; compact layout lacks the border; and stale startup text excluded here could still be picked up by the unguarded higher-priority `freebuff_startup` rule. | **Verified** for normal-height active-session idle. **Gaps:** new-chat idle and compact active idle both fall back to idle with `visible_idle=false`. #78 should decide explicit idle gates or accepted fallback behavior and align startup guards. |

## Cross-rule findings for #78

1. **Gate expression is semantically consistent but not uniformly explicit.**
   Top-level `contains`/`regex` arrays are implicit AND; `all` is used only by
   `prompt_idle` and `any` only by `freebuff_login_gate`. #78 can make the
   invariant/alternative grouping explicit where it improves auditability,
   without changing behavior unless a live mismatch requires it.
2. **Bounded regions are good, but stale transcript remains a risk where
   opposite guards are missing.** `freebuff_startup` has no idle/opposite
   exclusion and outranks `prompt_idle`; `freebuff_login_error` relies on
   phrase specificity. Add opposite guards only with live evidence so stale
   transcript text cannot be mistaken for blocked or working state.
3. **Layout coupling affects idle and working detection.** Both `prompt_idle`
   and the status/retry rules depend on the rounded prompt-box top border.
   Captured compact idle (13-row pane) did not render that border and missed
   `prompt_idle`; #78 should test compact geometry before changing the anchors.
4. **Current CLI copy has drifted from several blocked/working rules.** The
   login gate and connection-retry attempt did not match the bundled wording;
   the trust prompt could not be triggered. These are the primary #78 inputs,
   alongside unverified permission/plan approval, takeover, login-error,
   session-expired, update/restart, and timer variants.
5. **No rule IDs, priorities, or synthetic screen fixtures were added or
   changed by this audit.** This document is evidence and a follow-up map, not
   a compatibility test that freezes bundled detection rules.

## #97 released-session modal replay (2026-12-16)

Issue #97 added `freebuff_released_session_modal` (blocked, priority 940,
`visible_blocker = true`, `bottom_non_empty_lines(12)`) to the bundled and
published manifests, updated together to version `2026.12.16.2`
(updated_at `2026-12-16T20:36:00Z`, SHA-256
`b4dc85d56e06d4fb1fc450606df2f8a61ead04dbd00a1977f8403e9910ddedf6`). The
rule anchors on `This session was released. Choose a model to start a new
session.` plus `Enter: retry  Esc: back to draft` and excludes live working,
startup, connection-retry, and normal idle `✕ End session`/prompt chrome.
The #90 mid-run session-expired Error panel is classified by the separate
`freebuff_session_expired_error` rule recorded below.

Replay used the exact 69-line capture from the issue snapshot comment on
Termux/Android with Herdr
`0.9.5-preview.2026-12-16-95a3f2efb4eb`, Freebuff CLI `0.2.38`, isolated
named session `smoke-fb97`, and the helper run directory
`/data/data/com.termux/files/usr/tmp/fb97s` (removed after cleanup). The
user-global override `~/.config/herdr/agent-detection/freebuff.toml` was
absent and untouched; no live `w2:p1`/`w4:p1` pane, Freebuff chat directory,
or credential was accessed.

- **Before:** `herdr agent explain --file <snapshot> --agent freebuff --json`
  against the bundled `2026.12.16.1` manifest returned `state=idle`,
  `matched_rule=null`, `fallback_reason=default_known_agent_idle_fallback`,
  and `visible_idle/working/blocker = false`.
- **Manifest hot-reload:** `scripts/freebuff_detection_smoke.py stage` staged
  the exact `2026.12.16.2` manifest into the isolated XDG config; a headless
  isolated session loaded it via `server reload-agent-manifests`, and
  `server agent-manifests --json` confirmed `local override` with active
  version `2026.12.16.2`.
- **After replay:** `herdr agent explain --file <snapshot> --agent freebuff
  --json` with the isolated env returned `state=blocked`,
  `matched_rule=freebuff_released_session_modal` (priority 940, region
  `bottom_non_empty_lines(12)`), `visible_blocker=true`,
  `fallback_reason=null`, and manifest version `2026.12.16.2` from the staged
  override.
- **Stale-transition guards:** temporary probes appending the modal capture to
  live chrome each excluded the modal rule (`modal_matched=false`): working
  status selected `freebuff_working_status`, startup selected
  `freebuff_startup`, connection retry selected `freebuff_connection_retry`,
  and active idle selected `prompt_idle`. This matches the issue's observed
  retry transition, where pressing Enter removed the modal and the resumed
  prompt settled into `freebuff_working_status` while keeping the same chat
  session id.

Limitation: the replay validates manifest execution against the saved
snapshot and temporary guard probes only; no live Freebuff pane was driven,
and no bundled-rule screen fixtures or tests were added.

## #90 mid-run session-expired Error panel replay (2026-12-16)

Issue #90 added `freebuff_session_expired_error` (`blocked`, priority `930`,
`visible_blocker = true`, `bottom_non_empty_lines(12)`) to the bundled and
published manifests, updated together to version `2026.12.16.4`
(updated_at `2026-12-16T21:22:00Z`, SHA-256
`350ce22a9386b08f045cfdae1f6279640cf83870f15cdd803dc5215b8e8f61fe`). The
rule anchors on the rendered Error panel (`Error` plus a wrap-tolerant exact
word-sequence regex for `Your free session ended, so the agent stopped here.
Send a message to start a new session and continue.`) in the live bottom
region. The regex allows whitespace, box borders, and observed scrollbar
glyphs between words so narrow-pane wraps still match. It does not exclude
the rounded composer, which remains present on this screen, and explicitly
excludes live working-status, startup, connection-retry, active-idle
(`✕ End session`), and new-chat-idle (`Chat: New chat`) chrome. The
`freebuff_released_session_modal` rule keeps priority `940`, so the modal is
still selected when it coexists with the Error panel in one viewport.

Replay used the exact 69-line snapshots from the issue comments on
Termux/Android with Herdr
`0.9.5-preview.2026-12-16-95a3f2efb4eb`, Freebuff CLI `0.2.38`, isolated
headless session `smoke-fb90wrap`, and the helper run directory
`/data/data/com.termux/files/usr/tmp/fb90wrap` (removed after cleanup). The
user-global override `~/.config/herdr/agent-detection/freebuff.toml` was
absent and untouched; no live `w2:p1`/`w4:p1` pane, Freebuff chat directory,
or credential was accessed.

- **Before (`2026.12.16.2`):** `herdr agent explain --file <snapshot>
  --agent freebuff --json` returned `state=idle`, `matched_rule=null`,
  `fallback_reason=default_known_agent_idle_fallback`, and
  `visible_idle/working/blocker = false` for both the original and recurring
  Error-panel snapshots. The released-session modal snapshots selected
  `freebuff_released_session_modal`; the working snapshots selected
  `freebuff_working_status`.
- **Manifest hot-reload:** `scripts/freebuff_detection_smoke.py stage` staged
  the exact `2026.12.16.4` manifest into the isolated XDG config; the
  headless isolated server loaded it via `server reload-agent-manifests`, and
  `server agent-manifests --json` confirmed `local override` with active
  version `2026.12.16.4`.
- **After replay:** both Error-panel snapshots returned `state=blocked`,
  `matched_rule=freebuff_session_expired_error` (priority `930`, region
  `bottom_non_empty_lines(12)`), `visible_blocker=true`,
  `fallback_reason=null`, and manifest version `2026.12.16.4` from the staged
  override.
- **Wrapped-width replay probes:** temporary probes wrapping the issue's
  exact Error-panel message at narrow widths of 44, 52, and 60 columns
  (including box borders and observed right-edge scrollbar glyphs), plus a
  plain newline-only reflow, all matched
  `freebuff_session_expired_error` (`blocked`, `visible_blocker=true`,
  priority `930`, manifest `2026.12.16.4`).
- **Modal coexistence:** both real Error-panel-plus-modal snapshots returned
  `state=blocked` and selected `freebuff_released_session_modal` (priority
  `940`, `visible_blocker=true`). In one snapshot both rules evaluated true
  (`freebuff_session_expired_error` at `930` and
  `freebuff_released_session_modal` at `940`), and the modal rule won by
  priority; in the other the Error row sat outside the bottom 12 non-empty
  lines and only the modal rule matched. The already-merged modal
  classification is preserved.
- **Live working snapshots:** both the post-retry working capture and the
  capture showing old Error-panel rows in the transcript returned
  `state=working` with `freebuff_working_status`,
  `visible_working=true`, and the session-expired rule did not match.
- **Stale-transition guard probes:** temporary probes placing the exact Error
  panel above live chrome in the same bottom 12 non-empty lines each
  excluded `freebuff_session_expired_error`: working status selected
  `freebuff_working_status`, startup selected `freebuff_startup`,
  connection retry selected `freebuff_connection_retry`, active idle selected
  `prompt_idle`, and new-chat idle selected `prompt_idle`. No probe or
  bundled-rule screen fixture/test was committed.

Limitation: the replay validates manifest execution against the issue's saved
snapshots and temporary guard and wrapped-width probes only; no live Freebuff
pane was driven, and no bundled-rule screen fixtures or tests were added. Both
HTTP `410` and HTTP `428` were observed in the issue to render this same Error
panel, so the rule keys only on visible UI text and chrome; compact-height
layouts and other Error-panel copy variants were not independently replayed.
