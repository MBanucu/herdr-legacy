# Freebuff session identity ownership

Status: accepted
Issue: #61 (epic #57)

## Decision

Herdr's server-owned native Freebuff discovery is the single authority for a
pane's active Freebuff chat id. Every other Freebuff session surface is a
consumer, a stored-state projection, or an optional hint.

The authoritative path is:

```text
process detection + foreground job facts + Freebuff project logs
  -> server-side native resolver (`src/freebuff_session.rs`)
  -> per-pane capture/cache (`src/pane/freebuff_capture.rs`)
  -> `AppEvent::NativeFreebuffSessionResolved`
  -> `TerminalState` session identity
  -> snapshot, restore, API/event projections
```

The integration reporter is optional and must not be required for discovery,
persistence, or restore. If retained, it is reduced to a thin forwarder of
Freebuff lifecycle hints that the server cannot observe itself; it does not
select a chat by scanning logs or process state. OSC 7501 is state/agent
reporting only and is never a chat-id source.

## Options considered

### A. Server-owned native discovery (selected)

The Rust resolver already understands the process model (native `freebuff`
child, Node/Bun/package launcher wrappers, glibc loader), the foreground job
PID set, the real process cwd, config-dir rules, symlink/path-escape rejection,
Linux open-fd evidence, project log scanning, `--continue` startup preambles,
and `/new` terminal-title lifecycle signals. It works when no integration is
installed and keeps directory/PID scanning in one place, away from render and
pane-scaled loops.

### B. Reporter-owned identity with native fallback

The in-process reporter sees Freebuff's own process from the inside and can
report over `pane.report_agent_session`. However, it duplicates every
discovery rule in TypeScript and has already drifted from the native resolver:

- it scans only its own PID and `process.cwd()`/argv instead of the foreground
  job and real process cwd;
- it reads a 64 KiB log tail on every 500 ms poll while native may use open-fd
  evidence and a full PID log scan;
- its chat-id validation, project slug/canonicalization checks, startup-hint
  handling, and continue-target handling are separate implementations;
- it is absent unless the user installs and restarts Freebuff with the module;
- it can report a stale previous chat during the lazy `/new` window.

Making the reporter authoritative would make native behavior depend on an
optional third-party-loaded module and leave fallback behavior divergent. It
also adds duplicate per-pane work in the hot path. Rejected.

## Ownership boundaries

| Layer | Owns | May write session identity? |
| --- | --- | --- |
| Process detection (`src/detect/mod.rs`) | Recognizing a Freebuff foreground job and selecting the native Freebuff PID | No; identity needs the resolver |
| Native resolver (`src/freebuff_session.rs`) | Chat-id selection from foreground PIDs, cwd, config dir, project logs, open fds, and `--continue` intent | Yes; sole discovery authority |
| Pane capture (`src/pane/freebuff_capture.rs`, `src/pane.rs`) | Throttled/cached per-pane invocation of the resolver and `/new` title window | Yes, only by publishing native resolver results |
| `TerminalState` | Storing the current `herdr:freebuff` identity, owner/process-generation validation, clearing on exit/replacement, `/new` pending clear | Yes, as the single state owner |
| Reporter integration (`herdr-agent-state.ts`) | Optional forwarder of Freebuff lifecycle hints (and, during migration, legacy reports treated as hints) | No independent discovery or authority |
| OSC 7501 (`src/pane/osc.rs`) | Agent state (`idle`/`working`/`blocked`/`clear`) and optional agent label | No; carries no chat-id field |
| OSC 0/2 title (`Freebuff: ...`) | Lifecycle hint for `/new` and its aliases | No; only arms/clears the pending-new-chat window |
| Persistence (`src/persist/snapshot.rs`) | Serializing the stored identity | No new discovery; withholds identity during a pending bare `/new` |
| Restore (`src/persist/restore.rs`, `src/agent_resume.rs`) | Turning a stored id into `freebuff --continue <id>` | No new discovery; restored id is provisional |
| Launch seeds (`src/app/agents.rs`, `persisted_session_from_launch_args`) | Seeding the id from an explicit `--continue <id>` launch | Provisional only; confirmed by native resolver |
| API/events (`agent_session` fields, `pane.report_agent_session`, session events) | Exposing stored identity and accepting reports | Reports are hints; native authority decides |

## Current identity source inventory

| Source | Current behavior | Intended disposition |
| --- | --- | --- |
| `src/freebuff_session.rs` native resolver | Resolves active chat from foreground job PIDs and project cwd/config dir. Evidence: open fd to `<chats>/<id>/log.jsonl` on Linux, otherwise PID-matched scan of project `log.jsonl` files. Follows `Loaded chat state from chat directory` hints, ignores `--continue` startup-preamble-only directories, ranks by PID timestamp then log mtime then chat id. Parses `FREEBUFF_CONFIG_DIR` (absolute only) or `~/.config/manicode`; project folder is canonical cwd basename. Exposes `/new` title predicates. | Keep as the single authoritative discovery core; extract/reuse in #62. |
| `src/pane/freebuff_capture.rs` + `src/pane.rs` detection loops | Invokes resolver at most once per second per pane, keyed by foreground PID set; forces on agent/job change and `/new` title edge; tracks stale chat fingerprints during `/new`; emits `NativeFreebuffSessionResolved` set/clear after a throttled tick. | Keep as thin transport/cache; after #62 it calls the shared discovery core rather than owning duplicate logic. Preserve throttling and no render-loop scans. |
| `src/detect/mod.rs` process detection | Identifies Freebuff processes/launchers (`freebuff`, glibc loader, Node/Bun entrypoints, npx/npm/bunx/pnpm/yarn wrappers, `HERDR_AGENT`) and prefers the native child PID. | Consumer/input to discovery; no chat identity. |
| `src/integration/assets/freebuff/herdr-agent-state.ts` (installed at `~/.agents/herdr-freebuff/herdr-agent-state.ts`, version 1) | Reimplements config-dir resolution, cwd project lookup, log tail scan, PID matching, loaded-hint/startup handling, continue-target parsing, and newest-chat ranking in TypeScript. Polls every 500 ms, sends `pane.report_agent_session` with `source=herdr:freebuff`, `agent=freebuff`, `agent_session_id`, a monotonic-seq-derived value, and `session_start_source` (`startup`/`resume` first, then `new`). Retries by clearing `lastChatId` on delivery failure. | Demote to optional thin forwarder in #65: remove duplicate log/PID discovery. If Freebuff exposes explicit lifecycle hooks, forward only those hints; otherwise make it a documented no-op/deprecation. Never required for session identity or restore. |
| `src/app/api/panes.rs` + `src/app/actions.rs` `pane.report_agent_session` path | Validates source/agent and constructs `AgentSessionRef`; emits `AgentSessionReported`; `TerminalState::set_agent_session_ref_for_session_start` applies seq ordering, detected-agent conflict checks, process-exit gating, and `session_start_source` replacement rules. Freebuff is an identity-only integration (`hook_authority` is never set for it). | Keep wire compatibility, but treat Freebuff reports as non-authoritative hints in #63; they must not override a fresh native result or resurrect a pending `/new` chat. |
| `pane.report_agent` / `HookStateReported` for `herdr:freebuff` | Reserved-native state source routes to `set_agent_session_ref` instead of hook authority; can seed/confirm identity under existing replacement/seq rules, but Freebuff state itself is not hook-authoritative. | Keep identity-only semantics; no state authority. Hints follow the same precedence as `pane.report_agent_session`. |
| OSC 7501 program status (`src/pane/osc.rs`, `ProgramStatusChanged`) | Parses `state=`, optional `app=` agent label, and bounded `id=` token into a single pane `ProgramStatus`. Has no session/chat-id field; tests use `id=freebuff:app=freebuff` as a producer tag. Affects state authority, not session identity. | Explicitly exclude from chat-id discovery. Do not overload `id=` for chat identity. Keep for state/agent reporting only, with screen/state arbitration unchanged. |
| OSC 0/2 terminal title | `Freebuff: /new` and aliases (`/n`, `/clear`, `/c`, `/reset`, optional prompt) arm a `/new` pending window. `freebuff_title_holds_pending_new_chat` identifies a bare `/new` for snapshot withholding. | Keep as a lifecycle hint, not an identity source. Move toward one server-owned pending-state representation in #64. |
| `src/persist/snapshot.rs` | Writes `agent_session` from `hook_authority.session_ref` or `persisted_agent_session`; filters out `herdr:freebuff` when the current runtime terminal title holds a pending bare `/new`. | Stored-state projection only. Unify pending-window authority with terminal/capture state in #64. |
| `src/persist/restore.rs` + `src/agent_resume.rs` | Restores `herdr:freebuff` id as `freebuff --continue <id>` when `resume_agents_on_restore` is enabled, dedupes by source/agent/id, rejects invalid/path refs, preserves metadata, suppresses history when a resume plan exists, and leaves a cleared session as shell history. Restored ids are rehydrated into `persisted_agent_session`. | Keep behavior; treat restored id as provisional until live native resolution refreshes/replaces it. |
| `src/app/agents.rs` `agent start` seed | `persisted_session_from_launch_args` recognizes exactly `--continue <id>` for Freebuff and marks it as a managed launch session; does not recognize `--continue=<id>` or extra args, while the native resolver does accept both forms. | Keep as a provisional launch seed; normalize/centralize continue-arg parsing with the #62 discovery core. |
| `agent_session` API/event projections (`pane.get/list`, `agent.get/list`, snapshot events) | Read-only view of `persisted_agent_session` / current session identity; session-dirty updates drive persistence. | Pure consumers of server-owned identity. |

## Precedence, freshness, and conflict rules

1. **Authority order.** Only a native resolver result tied to the current
   Freebuff foreground job may establish, replace, or clear the pane's
   authoritative chat id. Reporter/legacy integration reports and OSC title
   signals are hints. If a hint conflicts with a fresh native result, the
   native result wins; the hint is ignored (no clear) and may be traced as a
   diagnostic.
2. **Process scope.** Identity belongs to a pane and a Freebuff foreground
   generation (process group/PID set). A changed PID set invalidates cached
   identity, pending window, and prior title edge. A recorded Freebuff process
   exit clears stored identity; a detection disappearance without exit (for
   example suspended/backgrounded) retains it. Replacing Freebuff with another
   agent clears it, and late reports for the exited/replaced generation are
   ignored.
3. **Native freshness.** A resolver miss is not evidence of a chat change; it
   leaves the stored id alone. A resolver result replaces the stored id only
   when it differs from the current authoritative id. The resolver is not run
   on render or pane-scaled loops; it stays event-driven or throttled per pane
   and keyed by foreground PID set.
4. **`/new` pending window.** Observing a Freebuff `/new` submission (including
   aliases and `/new <prompt>`) clears the stored identity and arms a pending
   window. Until a different chat resolves or a previously known chat's log
   fingerprint changes (size/mtime), unchanged old-chat evidence and reporter
   hints must not restore the old chat. Persistence withholds identity when the
   current title is a bare `/new` hold. Stopping during the window restores a
   shell, never `--continue` on the old chat. `--continue` startup preambles
   are ignored until the loaded-chat hint or real new-chat activity proves the
   target. `/new <prompt>` writes a new chat log and proceeds through normal
   native resolution.
5. **Restored and launch-seeded identity.** A restored id or an explicit
   `--continue <id>` launch seed is provisional: it enables restore/launch of
   the named chat but is not evidence about a live process. Once Freebuff is
   running, native evidence replaces or clears it under the same rules; a
   pending `/new` clear suppresses restored/seeded ids as well.
6. **Reporter hints.** Legacy version-1 reports remain accepted for wire
   compatibility, but in #63 they are downgraded to corroborating hints: they
   cannot switch to a chat id that differs from the server's current native
   resolution, cannot clear native identity, and cannot repopulate identity
   during a pending `/new` window or after process exit/replacement. Reporter
   sequence numbers remain useful only to order hints from that source.
7. **OSC 7501.** Program status never creates, changes, or clears chat identity.
   Its `app=` label may contribute agent identification and its `state=` value
   contributes state only; `id=` is a producer-scoped status token and is not a
   chat id.
8. **Tie-breaking inside discovery.** Keep the existing deterministic native
   selection: loaded-state hint wins when present; otherwise candidate order is
   PID timestamp, then log mtime, then chat id lexical order; evidence must be
   tied to a foreground job PID and a canonical project chat directory with
   non-symlinked paths.

## Discovery, `/new`, restore, and docs implications

- **Discovery:** only `src/freebuff_session.rs` (extracted in #62) reads
  Freebuff project logs/config/PID evidence. Pane capture calls it; no other
  layer scans Freebuff chats. Keep synthetic-fixture tests around discovery;
  avoid CLI screen classification tests.
- **`/new`:** native title lifecycle is a server-visible signal, but pending
  state currently lives in pane capture memory and snapshot code re-checks the
  runtime title. #64 must make one server-owned pending state drive capture,
  persistence withholding, and restore so a stop/restart cannot race between
  them. `/new` aliases and `/new <prompt>` must share this path.
- **Restore:** `freebuff --continue <id>` remains the restore command and stays
  opt-in via `resume_agents_on_restore`. Restore works with no reporter
  installed; missing/invalid/duplicate/stale ids restore as a normal shell in
  the saved cwd, and a cleared `/new` window restores shell history without
  `--continue`.
- **Compatibility:** absence of the reporter is fully supported. Existing
  installed version-1 reporter files should not break anything; their reports
  are tolerated as hints and ignored on conflict. When the asset is changed in
  #65, update its integration version and expected status consistently, and do
  not require reinstall for native discovery/restore to work.
- **Docs:** current docs mix "session reporter" and "integration required for
  restore" claims (`agents.mdx`, `integrations.mdx`, `session-state.mdx` and
  translations). After #63/#65, state one coherent model: native server
  discovery provides Freebuff session identity and restore without an
  integration; the integration is optional/forwarding-only or deprecated, and
  OSC 7501 is state-only. Do not edit published `docs/versions/`; update
  `docs/next` with translation parity when user-facing behavior/contract
  changes.

## Migration plan

1. **#62 — shared Rust discovery core.** Extract the resolver and process
   evidence collection into one reusable internal API consumed by pane capture
   and any session-validation/report endpoint. Preserve throttling/caching and
   keep filesystem/PID scans out of render and pane-scaled loops. Normalize
   continue-arg parsing (`--continue <id>` and `--continue=<id>`) with launch
   seeding where practical.
2. **#63 — precedence and staleness.** Enforce the rules above in the
   report/session path and `TerminalState`: native owns identity; reporter
   reports are hints only; mismatches never override/clear native identity;
   OSC 7501 has no identity path; stale generation/report handling and pending
   `/new` suppression are deterministic. Add golden tests for native, reporter,
   OSC, stale, conflict, and restore interactions.
3. **#64 — unify `/new` pending handling.** Move/derive pending-new-chat state
   from one server-owned source across capture, snapshot capture, and restore.
   Remove the split between in-memory capture pending state and snapshot-time
   title re-check. Ensure stop/restore during the lazy window yields a shell
   and never resumes the previous chat.
4. **#65 — thin reporter and installation contract.** Remove duplicated
   log/PID/cwd/config discovery from the TypeScript asset. Forward only
   explicit Freebuff-provided lifecycle hints (or retire the asset/no-op if
   Freebuff exposes none), align its integration version/status and install
   contract, and update user-facing docs (including translations) to the
   single native-discovery model.
5. **#66 — regression test consolidation.** Add synthetic-fixture tests for
   discovery, precedence/staleness, `/new`, persistence, restore, and reporter
   compatibility; remove duplicate TS discovery tests that no longer describe
   the reporter's thin role. Keep agent-specific live verification separate
   from the unit suite.

## Explicit non-goals

- Replacing screen-based Freebuff agent state detection with lifecycle hooks.
- Adding chat ids to OSC 7501 or changing the program-status wire meaning.
- Changing restore/launch behavior for non-Freebuff agents.
- Adding a required runtime dependency on the Freebuff reporter module.
