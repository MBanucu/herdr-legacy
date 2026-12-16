# Freebuff manifest synchronization and catalog validation

Status: recorded
Issue: #80 (follow-up to #77)
Date: 2026-12-16

This record documents how the bundled Freebuff manifest, the distributed
catalog manifest, and the validator exceptions stay aligned, and records the
manifest update and live validation performed for #80. It does not change
Freebuff user documentation, which is tracked by #81.

## Source files and comparison

| Surface | Path | Role |
| --- | --- | --- |
| Bundled manifest | `src/detect/manifests/freebuff.toml` | Source of truth compiled into Herdr |
| Published catalog manifest | `distribution/agent-detection/freebuff.toml` | Remote catalog asset for released clients |
| Published catalog index | `distribution/agent-detection/index.toml` | Maps `freebuff` to `freebuff.toml` |
| Validator | `scripts/agent_detection_manifest_check.py` | Checks schema, catalog consistency, version/content drift, and exact exceptions |
| Validator tests | `scripts/test_agent_detection_manifest_check.py` | Synthetic manifest/catalog drift and exception cases |

Before #80 both manifests were already identical at version `2026.12.15.3`
(`updated_at = "2026-12-15T15:33:00Z"`, `min_engine_version = 1`). #80 updated
both files in the same change to version `2026.12.16.1`
(`updated_at = "2026-12-16T14:55:00Z"`, `min_engine_version = 1`); both remain
byte-identical and the catalog entry stays `id = "freebuff"`,
`path = "freebuff.toml"`.

## Synchronization and versioning rule

- Every change to a bundled released agent manifest updates its published
  counterpart in the same commit with identical bytes, `version`,
  `updated_at`, `min_engine_version`, and rule content. Do not edit only one
  copy and do not rely on an exception to mask ordinary drift.
- The bundled manifest is the source of truth. Publish the identical change to
  the catalog; keep `distribution/agent-detection/index.toml` in sync when an
  agent is added or its catalog path changes.
- Versions are monotonically increasing dotted numeric values. Use the
  date-based `YYYY.MM.DD.N` convention already used by the catalog, bump the
  version for any content change, and set `updated_at` to the UTC timestamp of
  the change. A same-version content difference is rejected.
- `min_engine_version` must not exceed the current
  `MANIFEST_ENGINE_VERSION` (currently `3`). Keep it at the lowest engine that
  can execute the manifest, normally `1` unless a new engine feature is used.
- A published manifest may never be newer than the bundled manifest.

### Compatibility exceptions

An exception is required only when an older-engine client must keep an older
published manifest instead of the bundled one:

- `STAGED_PUBLISHED_MANIFESTS[agent_id] = (bundled_version, published_version,
  published_sha256)` holds the exact old published bytes while the bundled
  manifest targets the current engine (`bundled min_engine_version == engine`)
  and the published manifest has a lower `min_engine_version`. Mutating those
  bytes invalidates the exception. Remove the entry once the release with the
  bundled manifest ships.
- `UNPUBLISHED_BUNDLED_MANIFESTS[agent_id] = (bundled_version,
  bundled_sha256)` allows a newly bundled agent that stable clients cannot
  identify to stay out of the catalog behind exact digest pinning. It must be
  added to the catalog and the exception removed before the first stable
  release that ships it; `--require-all-published` / release docs checks reject
  remaining unpublished exceptions.

Decision for #80: **no exception is needed**. Freebuff is already a released
bundled agent, both bundled and published manifests are updated together to
`2026.12.16.1` with identical bytes and digest, and `min_engine_version = 1`
is supported by the current engine (`3`). Both
`STAGED_PUBLISHED_MANIFESTS` and `UNPUBLISHED_BUNDLED_MANIFESTS` remain empty;
do not add a Freebuff entry unless a future manifest genuinely requires a new
engine or an unpublished new agent.

## Drift validation

`python3 scripts/agent_detection_manifest_check.py` is the repeatable guard:

- Rejects a published version lower than bundled unless an exact staged
  exception matches the version pair, published digest, and engine/version
  relationship.
- Rejects a published version higher than bundled (added in #80; previously
  this drift direction was accepted).
- Rejects same-version content differences between published and bundled
  manifests.
- Rejects missing bundled agents without an exact unpublished exception, extra
  unlisted catalog files, unknown catalog agents, invalid schema, and
  manifests requiring a newer engine.

`python3 -m unittest scripts.test_agent_detection_manifest_check` covers the
synthetic lower/same/higher version and exception cases, and the `justfile`
maintenance test list includes both the validator tests and the Freebuff smoke
helper tests. `just release-docs-check` enforces that no unpublished exceptions
remain.

## Manifest changes from the #77 audit

Only live-evidenced changes from
[`freebuff-detection-evidence.md`](freebuff-detection-evidence.md) were applied
to both manifests:

| Rule | Change | Evidence |
| --- | --- | --- |
| `freebuff_login_gate` | Kept `Press ENTER to login...` and the legacy `Open this URL...` + `Waiting for login...` alternative, and added the current URL screen alternative `Open this URL in your browser to login:` + `[ Copy link (c) ]`. | Live empty isolated `FREEBUFF_CONFIG_DIR` login gate showed the URL, wrapped-link warning, and `[ Copy link (c) ]`, with no `Waiting for login...`. |
| `prompt_idle` | Replaced the any-rounded-border gate with explicit prompt-line branches: active-session `✕ End session` + rounded or compact prompt placeholder (including `Add to the current task` after Esc), and new-chat `Chat: New chat` + placeholder. This covers compact layout and avoids matching an unrelated rounded ad-card border. | Live normal/compact active idle and new-chat idle; #77 compact-idle gap. |
| `freebuff_working_status` | Status line anchor now accepts either the rounded prompt-box top border or the compact `❯` prompt line. | Live compact `thinking... ■ Esc` immediately above `❯ Add to the current task...`; old rule required the rounded border. |
| `freebuff_connection_retry` | Priority raised above `freebuff_startup` (`740` vs `730`); status line matches the current `Can't reach... Retrying...` copy or the #77-observed `retrying...` line immediately above the rounded prompt box, startup box (`┌─...┐`), or compact `❯` prompt line. | Live unreachable proxy (`127.0.0.1:9`) showed the retry line above the compact prompt before submission and above the startup box after submission; startup previously masked it. |
| `freebuff_startup` | Added opposite guards excluding live idle chrome (`✕ End session` and the new-chat placeholder line); kept lower priority than retry. | Live startup box matched alongside retry, while idle prompt and compact prompt line are excluded; #77 stale-startup/startup-guard finding. |
| `ask_user_blocked` | Shared working-status exclusion pattern updated for compact anchors; matching behavior unchanged. | Live ask-user dialog and Esc-to-idle revalidated. |

Unverified states from #77 (trust prompt, takeover prompt, login error,
permission/plan approval, background work, session-expired, update/restart,
in-turn retry, `working...` and timed-new-manifest variants) were not invented
or changed. Trust/takeover/login-error rules retain their existing guarded
gates.

## Live validation using the hot-reload procedure

Run date: 2026-12-16. Host: Termux/Android. Versions: Herdr `herdr 0.9.5`,
Freebuff CLI `0.2.38`, bundled/published manifest `2026.12.16.1`
SHA-256 `c32b5172fdb2682f2b255478fcc34122f74e79caaf496e8fa54a4b9cfda0c05e`.
The isolated run used named session `smoke-fb80v`, outer pane `w4:p3`, and
short run path `/data/data/com.termux/files/usr/tmp/fb80v` (kept short so
named-session Unix socket paths stay within `sockaddr_un`); the user-global
override `~/.config/herdr/agent-detection/freebuff.toml` was absent and
untouched. `scripts/freebuff_detection_smoke.py` staged the exact manifest into
the isolated `XDG_CONFIG_HOME`, reloaded it (`source_kind=local override`,
active version `2026.12.16.1`), captured evidence, and removed the staged
override and run directory after the disposable session was stopped/deleted
and only the created outer pane was closed. Login gate used an empty
`FREEBUFF_CONFIG_DIR` under the run directory only; retry used an unreachable
local proxy (`HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY=http://127.0.0.1:9`).

| State / attempt | Viewport rows | Observed signals | Detection outcome | Status |
| --- | --- | --- | --- | --- |
| New-chat idle | 31 | Placeholder prompt, `Chat: New chat`, idle chrome | `state=idle`, `prompt_idle`, `visible_idle=true` | Verified |
| Compact idle | 14 | `❯ ▍Enter a coding task...` compact prompt line, `✕ End session` | `state=idle`, `prompt_idle`, `visible_idle=true` | Verified |
| Login URL gate (empty isolated config after Enter) | 13 | `Open this URL in your browser to login:`, wrapped-link warning, `[ Copy link (c) ]` | `state=blocked`, `freebuff_login_gate`, `visible_blocker=true` | Verified |
| Connection retry before prompt | 13 | Retry line immediately above compact prompt line | `state=working`, `freebuff_connection_retry`, `visible_working=true` | Verified |
| Connection retry with startup box | 13 | Retry line above startup box with `Starting your model session...` present; explain also marked `freebuff_startup` matched but lower priority | `state=working`, `freebuff_connection_retry`, `visible_working=true` | Verified |
| Working status (compact) | 14 | Untimed `thinking...` + `■ Esc` immediately above compact prompt line | `state=working`, `freebuff_working_status`, `visible_working=true` | Verified (untimed compact; timer/`working...` variants not re-captured) |
| Active-session idle (compact) | 14 | `✕ End session` + compact prompt placeholder, `Chat: Ready` | `state=idle`, `prompt_idle`, `visible_idle=true` | Verified |
| Active-session idle (normal) | 31 | `✕ End session` + rounded prompt box placeholder, `Chat: Ready` | `state=idle`, `prompt_idle`, `visible_idle=true` | Verified |
| Blocked ask-user dialog | 31 | `Some questions for you`, `Submit`, `↑↓ navigate • Enter select` | `state=blocked`, `ask_user_blocked`, `visible_blocker=true` | Verified |
| After Esc from ask-user | 31 | Idle prompt with `✕ End session`, interrupted response notice | `state=idle`, `prompt_idle`, `visible_idle=true` | Verified |

All captures had `detection_ansi_csi_count = 0`. Terminal titles were
prompt-derived; OSC 7501 emission and explicit title/session transition checks
were not exercised in this run. Normal startup working was not separately
captured in the new-manifest run; the live retry-with-startup capture shows
`freebuff_startup` still matched with the new guards, and baseline #77 verified
normal startup. Trust prompt, login error, takeover, background, permission/
plan approvals, session-expired, update/restart, in-turn retry, `working...`,
and timed variants remain unverified as recorded in #77. No synthetic or
captured screen-classification tests were added against bundled manifests.

Validation performed for this change:

- `python3 scripts/agent_detection_manifest_check.py` — passed.
- `python3 -m unittest scripts.test_agent_detection_manifest_check` — passed
  (including the new published-newer-than-bundled drift case).
- `python3 -m unittest scripts.test_freebuff_detection_smoke` — passed.
- `python3 scripts/fork_sync_check.py --base-ref upstream/master` — passed.
- `python3 -m unittest scripts.test_fork_sync_check` — passed.
- `python3 scripts/docs_translation_parity.py --docs-root docs/next/website/src/content/docs` — passed.
- `git diff --check` — passed.

`just` and `bun` are unavailable on this Termux host, so the full `just check`
and Rust/bun suites were not run; the Python manifest, smoke, fork-sync, and
docs-parity checks above are the narrow available validation.
