# Fork ownership and upstream sync guide

Status: accepted
Issue: #75 (epic #59)
Last audited: 2026-12-16 against `herdrdev/herdr` `fc0f99a5` (2026-12-05)

## Ownership model

`MBanucu/herdr` keeps upstream runtime behavior where possible and isolates
fork policy in named files, a fork release profile, tracked vendor patches, and
explicit workflow/installer overrides. This guide and
[`fork-upstream-ownership.json`](fork-upstream-ownership.json) are the current
file ownership map.

The machine-readable map is authoritative for exact paths. Every path that
differs from the audited upstream base, plus protected generated/fork paths, is
listed in one ownership group. The sync checker fails on an unlisted path, a
duplicate/missing path, or a stale required path.

| Category | Owner | Disposition | What belongs there |
| --- | --- | --- | --- |
| `fork-isolated` | Fork | Permanent fork-only | Fork decision documents, `scripts/fork_release_profile.py`, fork sync tooling, `termux-aarch64.yml` reusable build workflow |
| `upstream-override` | Upstream with minimal fork override | Permanent fork-only | Release/preview/distribution/CI workflows and scripts, `justfile`, installers, update endpoint constants, `.gitignore` decisions allow-list |
| `shared-fork-feature` | Upstream with fork feature | Fork-feature candidate; upstream only if accepted under `CONTRIBUTING.md` | Android/Termux platform provider/build/capability consumers, Freebuff runtime/docs/config/API additions, shared test stability fix |
| `generated` | Fork generated output | Generated only | `distribution/latest.json`, `distribution/preview.json` |
| `vendor-patched` | Vendored dependency tree with tracked patches | Tracked local patch | `vendor/portable-pty/**`, `vendor/portable-pty.patches.md`, `vendor/patches/portable-pty/**` |

Upstream-owned files not listed in the map are expected to match upstream. Do
not make opportunistic fork edits there; add a documented ownership entry with
a reason only when convergence is genuinely impossible.

Protected surfaces that remain upstream-owned and are **not** modified by fork
feature work include: root `README.md`/`CHANGELOG.md`, `docs/preview/`,
`docs/versions/`, `skills/herdr/SKILL.md` (except stable release preparation),
`.github/MAINTAINERS`, `.github/APPROVED_CONTRIBUTORS`, issue templates, Nix and
packaging files, and upstream's `vendor/libghostty-vt` patch set. The
`vendor/libghostty-vt.patches.md` index and existing libghostty patches are
part of the upstream vendored baseline; follow their indexed removal/reapply
rules when upstream updates the vendored source. See
[`vendor/portable-pty.patches.md`](../../vendor/portable-pty.patches.md) and
[`vendor/libghostty-vt.patches.md`](../../vendor/libghostty-vt.patches.md).

### Related contracts

- [Fork release, asset, and update-channel contract](fork-release-update-contract.md)
  — fork release profile, generated manifests, immutable release safeguards,
  update endpoints, and installer policy.
- [Fork release, update, and maintainer release policy](fork-release-policy.md)
  — maintainer release checklist, user-facing channel/update guidance, legacy
  manifest repair, and incident rollback/recovery.
- [Android/Termux platform contract](android-termux-platform-contract.md) —
  fork-owned Android target, platform provider boundary, disabled self-update,
  and portable-pty patch 0005 disposition.
- [Freebuff session identity ownership](freebuff-session-identity.md) —
  native discovery authority, thin reporter, `/new` pending state, and restore
  precedence.
- [Freebuff detection gate audit and live evidence](freebuff-detection-evidence.md)
  — versioned Freebuff detection audit, current gaps, and baseline smoke
  outcomes.
- [Freebuff manifest hot-reload smoke procedure](freebuff-detection-smoke-procedure.md)
  — repeatable isolated-session workflow, pre-existing-override guard,
  capture helper, recorded outcomes, and cleanup steps.
- [Freebuff manifest synchronization and catalog validation](freebuff-manifest-sync.md)
  — bundled/published manifest synchronization and versioning rule, exact
  catalog-exception decision, drift validation, and #80 live revalidation.
- Vendor patch indexes:
  [`vendor/portable-pty.patches.md`](../../vendor/portable-pty.patches.md) and
  [`vendor/libghostty-vt.patches.md`](../../vendor/libghostty-vt.patches.md).
  Fork-local portable-pty patch 0005 and libghostty patch tracking both require
  index entries, rationale, base version, verification commands, and removal
  conditions.

## Upstreamable versus permanent fork-only changes

### Permanent fork-only policy

These must not be sent upstream and must stay in fork-owned files or minimal
overrides:

- Fork repository identity, fork release profile (`MBanucu/herdr`, four assets,
  no macOS), fork-owned manifest URLs and installers, fork preview/stable
  workflow repository and admin gates, and fork manifests.
- Fork release/channel policy: no macOS assets, no standalone `termux-*` tag
  channel, out-of-band Termux updates, immutable preview/stable publishing.
- Fork decision records and the fork ownership/sync tooling.
- Termux self-update disablement and the Termux platform policy where it differs
  from upstream release support.
- `docs/next` Android/Termux installation guidance while Termux is not an
  upstream-supported release target.

### Fork features that can be upstreamed only through accepted upstream rules

The repository's `CONTRIBUTING.md` closes unsolicited implementation pull
requests from unapproved contributors, and feature/product changes require
Discussion and maintainer approval first. Do not open an upstream
implementation PR for these without maintainer direction:

- **Freebuff native session identity and detection** (`src/freebuff_session.rs`,
  `src/pane/freebuff_capture.rs`, detection manifest/catalog, integration target,
  persistence/restore, docs). This is an upstream product feature candidate; if
  upstream adopts it, prefer the single native-discovery authority and additive
  API changes already documented in the Freebuff decision.
- **Android/Termux platform boundary and generic capability gating**
  (`src/platform/android.rs`, capability hooks, `crates/ghostty-vt/build.rs`,
  Termux build workflow). The boundary is designed to be portable, but Android
  support is currently a fork policy decision and upstream release support
  explicitly rejects Android.
- **Generic bug/test fixes** such as the glibc dynamic-loader detection fix,
  installer manifest parser drain fix, and flaky shell-command test stabilization.
  These may be reportable as reproducible upstream bugs via the exact bug issue
  template, or discussed first; they do not authorize an unsolicited PR.
- **portable-pty Termux shell fallback (patch 0005)** could be proposed to the
  vendor upstream once Herdr contribution rules allow it; until an upstream fix
  exists it remains an indexed fork patch. Upstream portable-pty patches 0001–0004
  and libghostty patches are upstream-managed; preserve their indexes and
  removal conditions when syncing or updating vendor source.

## Sync strategy

### Branch and history policy

- **Fork `master`: use merge, not rebase.** Merge `upstream/master` into a
  temporary sync branch based on `origin/master`, then open a PR to fork
  `master`. Never force-push or rewrite fork `master`: released tags, preview
  provenance, open PRs, and stable promotion ancestry depend on stable history.
- **Unmerged feature branches:** rebase or merge updated fork `master` into the
  feature branch. Rebase only private/unmerged branches.
- **Release candidates and stable promotion:** never merge newer `master` or
  upstream onto a release candidate. Follow the release contract: preview tag
  first, then stable promotion from that preview with `Preview:` and
  `Previous-Stable:` trailers.

### Repeatable sync checklist

1. Confirm a clean checkout and authenticate with `gh` only if release metadata
   is involved.
2. Fetch both remotes and record the upstream commit:

   ```bash
   git fetch origin --prune --tags
   git fetch upstream --prune --tags
   git rev-parse upstream/master
   git switch -c sync/upstream-YYYYMMDD origin/master
   ```

3. Merge upstream with a merge commit. Do not flatten or rebase the merge:

   ```bash
   git merge --no-ff upstream/master
   ```

4. Resolve conflicts using the hotspot rules below. Start upstream-owned files
   from the upstream side and reapply the smallest fork override rather than
   preserving stale local code. Keep fork-isolated files intact unless upstream
   changed an integration point they consume. Never hand-resolve generated
   manifests as JSON; restore the generated file and validate/regenerate it.
5. Run the required validation commands below. Fix failures instead of skipping
   checks.
6. Confirm the ownership inventory still covers the fork diff:

   ```bash
   python3 scripts/fork_sync_check.py --base-ref upstream/master
   ```

   If a deliberate new path diverges from upstream, add it to
   `docs/decisions/fork-upstream-ownership.json` with its category, surface, and
   reason, and update this guide if the conflict or validation guidance changes.
7. Commit the merge on the sync branch, push it to `origin`, and open a PR to
   `master` with the upstream base and validation results. Do not merge the PR
   without the maintainer's decision.

### Conflict hotspots and resolution rules

| Surface / paths | Conflict risk and required resolution |
| --- | --- |
| `.github/workflows/preview.yml`, `release.yml`, `distribution.yml`, `ci.yml`; `scripts/release-workflows.test.ts`; `scripts/test_fork_release.py` | Upstream workflow refactors collide with fork repository guards, admin gates, four-asset matrix, Termux job, manifest publication jobs, and fork sync step. Start from upstream, reapply fork guards/profile wiring, and keep upstream tag/admin/immutable safeguards. Do not reintroduce macOS or `termux-release.yml`. |
| `scripts/changelog.py`, `scripts/preview.py`, `scripts/release.py`, `justfile` | Upstream schema/promotion/validation changes collide with fork profile imports and fork invariants. Preserve upstream field names, promotion provenance, and validators; keep fork identity in `scripts/fork_release_profile.py`. Update script tests for both schemas. |
| `distribution/install.sh`, `install.ps1`, `install.cmd`, `agent-guide.md`; `src/update.rs`, `src/remote/attach.rs` | Upstream installer/update improvements collide with fork manifest/install URLs, Termux detection, `HERDR_MANIFEST_URL` override, and the awk manifest-drain fix. Keep fork endpoints in sync with the profile; preserve Termux self-update disabled policy and upstream safeguards. |
| `src/platform/*`, `crates/ghostty-vt/build.rs`, `src/config/io.rs`, `src/cli.rs`, `src/main.rs`, `src/app/mod.rs`, `src/selection.rs`, `src/pane.rs`, `src/update.rs` | Upstream core/platform refactors collide with Android capability wiring. Keep Android target policy in `src/platform/android.rs` and the dispatcher; do not add Android `target_os` branches to core modules. Preserve disabled self-update/background checks and Termux path/shell policy. |
| `src/freebuff_session.rs`, `src/pane/freebuff_capture.rs`, `src/pane/agent_detection.rs`, `src/detect/**`, `src/integration/**`, `src/persist/**`, `src/terminal/state.rs`, `src/config.rs`, `src/config/model.rs`, `src/app/actions.rs`, `src/app/agents.rs`, `src/app/api*`, `src/app/creation.rs`, `src/agent_resume.rs`, `src/api/schema/**`, `src/api/server.rs`, `src/api/subscriptions.rs`, `src/server/client_commands.rs`, `src/client/shell/tests/mod.rs`, `tests/cli/sessions.rs` | Upstream runtime changes collide with Freebuff discovery, pending `/new`, restore, reporter, detection manifest/catalog, integration target, released-session auto-retry, session-expired Error recovery, and the `[agents].freebuff_recovery_message` config validation/default helper. Preserve one native discovery authority, keep modal auto-retry limited to the exact `freebuff_released_session_modal` rule and Error recovery limited to the exact `freebuff_session_expired_error` rule, keep both one-shot per episode, preserve additive/optional `auto_retry` API/event metadata, and keep frozen endpoint fixture expectations per `AGENTS.md`. Recheck detection with the [manifest hot-reload smoke procedure](freebuff-detection-smoke-procedure.md); do not add screen-classification unit tests. |
| `scripts/agent_detection_manifest_check.py`, `scripts/test_agent_detection_manifest_check.py` | Upstream catalog validator changes collide with the fork's agent-detection drift guard (published-newer-than-bundled rejection and exact exception checks). Preserve upstream schema/catalog rules, keep exceptions exact rather than masking drift, and update the [freebuff manifest sync record](freebuff-manifest-sync.md). |
| `docs/next/**` and translations (`ja`, `zh-cn`) | Upstream docs edits collide with Android/Termux and Freebuff staged docs. Keep staging under `docs/next`, preserve English/ja/zh-cn heading parity, and never edit `docs/preview/` or `docs/versions/` during a sync. |
| `vendor/portable-pty/**`, `vendor/patches/portable-pty/**`, `vendor/portable-pty.patches.md`, `crates/ghostty-vt/build.rs`; check `vendor/libghostty-vt*` | Upstream vendor/dependency updates can invalidate patch context. Reapply every active patch listed in the indexes, remove a patch only when the new vendored source contains the fix and its verification passes, update base versions/removal conditions, and keep reverse-apply tests passing. Never leave untracked vendor divergence. |
| `distribution/latest.json`, `distribution/preview.json` | Generated release output. Never hand-edit or merge arbitrary JSON. After a release/sync, validate with the manifest validators (or regenerate from published release metadata with the #74 commands) and commit only the generated result. |
| `.gitignore`, `justfile` | Preserve the `docs/decisions/**` allow-list and the fork test recipes/entries added alongside upstream recipes. |

## Validation commands

Use `just` recipes by default when available. Before committing a sync, run the
full repository check:

```bash
just check
```

That includes formatting, clippy, nextest, maintenance script tests, UI hot-path
architecture tests, docs contract tests, and Windows cross-lint when the Windows
SDK is configured. If the environment lacks `just`, `bun`, or the Windows SDK,
run the available narrow checks and report the gaps explicitly; do not skip a
failing check.

Fork-specific and sync-critical checks:

```bash
just fork-sync-check
python3 scripts/changelog.py validate-latest-json --manifest distribution/latest.json
python3 scripts/preview.py validate-manifest --manifest distribution/preview.json
python3 -m unittest scripts.test_fork_sync_check scripts.test_fork_release scripts.test_changelog scripts.test_preview scripts.test_release scripts.test_unix_installer scripts.test_vendor_portable_pty scripts.test_vendor_libghostty_vt
bun test scripts/release-workflows.test.ts
just maintenance-test
just ui-hot-path-architecture-test
just integration-assets-test
just docs-contract-test
python3 scripts/docs_translation_parity.py --docs-root docs/next/website/src/content/docs
```

Post-sync contract checks:

- [ ] `python3 scripts/fork_sync_check.py --base-ref upstream/master` passes and
      every fork-changed path is intentionally owned.
- [ ] Fork manifests validate; stable has no preview URL; preview has four fork
      assets and matching digests.
- [ ] Fork runtime/installer endpoints still point at fork-owned manifests;
      Termux self-update remains disabled.
- [ ] Release workflows retain admin/tag/immutable/provenance safeguards and the
      four-asset profile; no macOS assets or `termux-release.yml` reintroduced.
- [ ] Vendor patch indexes list every patch, reverse-apply checks pass, and
      active upstream/fork patches have verification/removal conditions.
- [ ] Android core boundaries still have no target-specific branches outside
      `src/platform/` and vendor patch 0005 is indexed.
- [ ] `just check` (or the documented narrower checks with limitations reported)
      and docs translation parity pass.
- [ ] No accidental edits to root `README.md`, `CHANGELOG.md`, `docs/preview/`,
      `docs/versions/`, or published `distribution/` manifests.
