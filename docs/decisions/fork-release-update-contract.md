# Fork release, asset, and update-channel contract

Status: accepted
Issue: #72 (epic #59)

## Decision

`MBanucu/herdr` is a fork with its own release assets, manifests, and update
endpoints for fork builds. It does not publish to upstream Herdr channels or
treat upstream `herdr.dev` manifests as its update source. Fork release
automation keeps the upstream manifest schema and promotion safeguards, but
applies a fork-owned asset profile:

| Channel | Manifest | Release origin | Supported targets |
| --- | --- | --- | --- |
| Stable | `distribution/latest.json` | Fork `v*` release (after the first fork stable release) | `linux-x86_64`, `linux-aarch64`, `windows-x86_64`, `termux-aarch64` |
| Preview | `distribution/preview.json` | Fork `preview-*` prerelease | `linux-x86_64`, `linux-aarch64`, `windows-x86_64`, `termux-aarch64` |

Fork-owned manifest URLs are:

- `https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/distribution/latest.json`
- `https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/distribution/preview.json`

Until the first fork stable release exists, `distribution/latest.json` retains
an unmodified imported upstream `herdrdev/herdr` `0.9.5` baseline with upstream
URLs and checksums only, and has no `channel` marker. It is not an active fork
stable release: it must not claim a fork version, add fork-only assets, add
`channel: "stable"`, or embed a fork preview URL. Fork installers (`install.sh`
and `install.ps1`), self-update (`herdr update`), and remote provisioning reject
this upstream-origin baseline on the stable channel and direct users to preview;
they never install or update from it. While stable is blocked, use the preview
channel with `HERDR_CHANNEL=preview`, `--channel preview`, or
`herdr channel set preview`. Termux has fork assets only on preview until the
first fork stable release. The first fork stable release, published through the
existing preview -> stable promotion pipeline, replaces the baseline with a
generated fork-origin manifest containing `linux-x86_64`, `linux-aarch64`,
`windows-x86_64`, and `termux-aarch64` and `channel: "stable"`; every subsequent
active stable entry is a complete fork release. Manifests are never hand-edited.

## Supported release assets

Fork channel releases publish exactly these assets:

| Target | Release asset | Notes |
| --- | --- | --- |
| `linux-x86_64` | `herdr-linux-x86_64` | Static Linux binary |
| `linux-aarch64` | `herdr-linux-aarch64` | Static Linux binary |
| `windows-x86_64` | `herdr-windows-x86_64.zip` | Contains `herdr.exe` and the app-local ConPTY runtime |
| `termux-aarch64` | `herdr-termux-aarch64` | Native Termux/Android aarch64 binary |

Internal workflow artifacts may use a build-specific name such as
`herdr-aarch64-linux-android`; the published release asset, manifest key, and
installer name are always `herdr-termux-aarch64`.

### macOS is intentionally omitted

Fork releases do not build or publish `herdr-macos-x86_64` or
`herdr-macos-aarch64`, and fork validation does not require them. GitHub-hosted
macOS runners have repeatedly cancelled fork jobs, and the fork does not claim
macOS support or Homebrew/Nix ownership. macOS users should use upstream
`herdrdev/herdr`; fork remote-server provisioning also treats macOS as an
unsupported target. The manifest schema already permits optional targets, so
macOS can be reinstated later by extending the fork asset profile and CI matrix
without a schema change.

### Termux distribution and channel relationship

Termux uses the same asset name and manifest key in both channels:
`herdr-termux-aarch64` and `termux-aarch64`. A preview asset URL points at its
`preview-*` tag; a stable asset URL points at its `v*` tag.

There is no separate `termux-*` release channel. The `termux-aarch64.yml`
workflow is a reusable builder only; `termux-release.yml` and raw `herdr` /
`herdr.sha256` assets are legacy and must not be referenced by fork manifests,
the installer, or current documentation. Existing immutable legacy releases may
remain for provenance but are outside the supported channel contract.

Termux updates are always out-of-band because in-app self-update is disabled
(see below). The fork installer resolves either channel explicitly: stable is
the default, and preview is selected with `HERDR_CHANNEL=preview` or
`--channel preview`. Until the first fork stable release, the stable default is
blocked by the upstream-baseline rejection and Termux has fork assets only on
preview, so the installer directs users to preview. The preview installer reads
`distribution/preview.json`, verifies `assets.termux-aarch64.sha256`, and
installs `herdr-termux-aarch64`. After the first fork stable release, the stable
path reads the generated fork-origin `distribution/latest.json` with
`channel: "stable"` and verifies `sha256.termux-aarch64`. A manually downloaded
preview or post-stable asset verified against the matching manifest remains an
equivalent fallback. The installer never silently switches channels, and
preview URLs never appear under a stable version. Termux preview assets are
built with the same preview channel identity and build id as other preview
assets through the reusable `termux-aarch64.yml` inputs
(`HERDR_BUILD_CHANNEL`, `HERDR_BUILD_ID`, `HERDR_BUILD_COMMIT`), so
`herdr --version` reports `<base_version>-preview.<build_id>`.

## Manifest and channel ownership

| Surface | Owner | Contract |
| --- | --- | --- |
| `herdr.dev/latest.json`, `herdr.dev/preview.json`, upstream release assets | Upstream | Never written or overwritten by fork automation |
| `distribution/latest.json`, `distribution/preview.json` on fork `master` | Fork | Generated from fork releases; never hand-edited |
| Fork `preview-*` and `v*` tags, GitHub releases, asset checksums | Fork | Fork repo only; upstream release objects are untouched |
| Fork asset profile, release validation, manifest generation | Fork | Isolated fork-owned profile/wrappers; upstream schema and promotion rules preserved |
| `src/update.rs` and `src/remote/attach.rs` release-manifest URLs | Fork build identity | Fork builds fetch fork-owned manifests; upstream code remains otherwise aligned |
| Fork direct installers (`distribution/install.sh` and fork-distributed Windows installer defaults) | Fork | Stable default requires a fork-origin stable manifest with `channel: "stable"` and rejects the imported upstream baseline with preview guidance; `preview.json` only when preview is explicitly selected |

Archived `releases` entries in `latest.json` may preserve imported upstream
stable history with their original upstream URLs, or fork stable releases with
fork URLs. A single release entry must not mix origins, and no archived entry
may contain a preview URL. The prior mixed `0.9.5` entry (upstream stable URLs
with a fork preview Termux URL in the root and `releases.0.9.5`) was repaired
in #74; the current baseline is an unmodified imported upstream `0.9.5` entry.

### Update behavior

- **Direct Linux/Windows fork installs:** keep upstream channel commands and
  package-manager boundaries, but `herdr update`, background checks, and remote
  server provisioning read fork-owned manifests. Stable is the default for new
  direct installs, but until the first fork stable release replaces the imported
  upstream baseline, fork builds and remote provisioning reject upstream-origin
  stable manifests and require a fork-origin manifest with `channel: "stable"`.
  While stable is blocked, use preview with `HERDR_CHANNEL=preview`,
  `--channel preview`, or `herdr channel set preview`. Preview builds default to
  the `preview` update channel on every platform unless `[update].channel`
  overrides it, so a directly installed preview stays on preview. Fork builds
  must not update themselves from upstream `herdr.dev` manifests, which would
  replace the fork binary with an upstream build. The first fork stable release,
  produced by the preview -> stable promotion pipeline, replaces the baseline
  with the fork-origin four-asset manifest carrying `channel: "stable"`.
- **Termux/Android:** retain the #68/#69/#71 platform policy. `herdr update`
  exits before network or channel work with
  `self-update is disabled for Android/Termux builds; update with the install script or package manager`;
  background update checks are disabled; changing the configured channel does
  not install or switch binaries, and `herdr channel set` prints the out-of-band
  update guidance rather than attempting self-update. Update by rerunning the
  fork installer or by manual asset replacement. Until the first fork stable
  release, Termux has fork
  assets only on preview, so stable installs are rejected with preview guidance;
  use `HERDR_CHANNEL=preview` or `--channel preview`.
- **Installers:** `install.sh` defaults to stable and reads
  `distribution/latest.json`; `HERDR_CHANNEL=preview` or `--channel preview`
  reads `distribution/preview.json`. Stable requires a fork-origin manifest with
  `channel: "stable"` and rejects the imported upstream baseline with actionable
  preview guidance before download. For the selected stable or preview asset,
  installers validate the URL exactly against fork repo `MBanucu/herdr`, channel
  tag (`v<version>` or `preview-<build_id>`), and expected asset name, rejecting
  upstream or other origins, unexpected tags, unsupported targets, and missing
  or invalid checksums before replacing an existing binary. They parse both
  canonical schemas (stable flat string assets with top-level `sha256`; preview
  asset objects with `url` + `sha256`), ignore nested `builds.*.assets`, and
  fail on channel/schema mismatch. `HERDR_MANIFEST_URL` is only a transport/test
  override and never selects or switches the channel. Fork-distributed Windows
  installers (`.ps1` with `-Channel`/`HERDR_CHANNEL` and `.cmd` forwarding)
  follow the same explicit-channel, fork-origin, and schema-validation rules. No
  installer path silently switches channels.

## Stable and preview invariants

All manifests are generated from published GitHub release metadata and asset
digests. Manual edits are rejected by validation.

### Stable (`distribution/latest.json`)

- Required top-level fields: `version`, `protocol`, `endpoint_generation`,
  non-empty `notes`, `assets`, `sha256`, and `releases`; active fork-origin
  stable manifests also require `channel: "stable"`. A manifest declaring any
  other channel value is rejected.
- A fork-published stable entry has semver `version` matching `v<version>`,
  `Cargo.toml`, and `Cargo.lock`; it must descend from the selected published
  preview tag and differ from it only in the upstream-allowed release
  preparation files.
- The active fork entry contains exactly the four supported targets, each URL
  of the form
  `https://github.com/MBanucu/herdr/releases/download/v<version>/<expected-asset>`,
  each paired with a lowercase 64-hex SHA-256 matching the GitHub release digest.
  No target is missing, extra, or mixed with another repository or tag.
- No preview URL may appear anywhere under a stable version, including root
  assets and every `releases.<version>` entry. Reject `preview-*` download
  paths, `preview.json` references, and any URL whose tag does not match the
  version entry.
- For the current version, `releases.<version>` mirrors the root metadata
  (notes, protocol, endpoint_generation, assets, sha256). Archived entries keep
  one consistent release origin. New or generated entries include a valid
  lowercase 64-hex digest for every listed asset; legacy imported upstream
  entries that predate checksum metadata keep their upstream shape and must not
  be hand-filled. An entry that carries `sha256` must cover every asset it
  lists.
- An imported upstream baseline entry keeps an unmodified upstream origin,
  upstream URLs/checksums, no `channel` marker, and no fork-only or preview
  assets. It is not an active fork stable release: installers, self-update, and
  remote provisioning reject it on the stable channel and direct users to
  preview. Never add `channel: "stable"` or fork assets to it by hand; the first
  fork stable release replaces it with a generated fork-origin manifest.

### Preview (`distribution/preview.json`)

- Required fields: `schema_version: 1`, `channel: "preview"`, `base_version`,
  `build_id`, `commit`, `built_at`, `protocol`, `endpoint_generation`,
  non-empty preview `notes`, `assets`, and `builds`.
- `build_id` is `<commit-date>-<short-sha>` and matches tag
  `preview-<build_id>` and the full source commit. `notes` contain only the
  build identifier and comparison link, as upstream preview policy requires.
- The active build contains exactly the four supported targets as
  `{url, sha256}` objects (`windows-x86_64` also sets `format: "zip"`). URLs
  use `https://github.com/MBanucu/herdr/releases/download/preview-<build_id>/<expected-asset>`,
  with lowercase 64-hex SHA-256 values. No macOS, stable, or upstream URLs are
  allowed.
- The top-level build entry matches `builds.<build_id>`. Retained archived
  builds keep their own metadata, URLs, and checksums; published previews and
  tags are never deleted or rewritten.

### Shared provenance and safeguards

- Preview and stable publishing remain tag-push only, gated on repository
  administrator permission for both the original and rerun actor.
- Preview releases are immutable GitHub prereleases; stable releases are
  immutable GitHub releases. Fork repository settings must enable immutable
  releases so promotion validation can require them.
- Preview checksums come from the built artifacts, not from hand-entered
  values; stable checksums come from the published release asset digests.
- Every required asset must be present before publishing the release or
  committing its manifest. Stable tags carry exactly one `Preview:` and one
  `Previous-Stable:` trailer, the version increases over the previous stable,
  and the previous stable names the currently published stable release.
- Fork manifest update steps must execute on `MBanucu/herdr`; they must not be
  left gated to `herdrdev/herdr`, and upstream-only docs snapshots or issue
  labeling may stay upstream-only or be forked separately without weakening
  manifest checks.

## Manifest refresh and repair

Never hand-edit `distribution/latest.json` or `distribution/preview.json`.
Both are generated from published GitHub release metadata and validated before
commit; manual mismatches fail the validator and CI.

- Validate the checked-in manifests:

  ```bash
  python3 scripts/changelog.py validate-latest-json --manifest distribution/latest.json
  python3 scripts/preview.py validate-manifest --manifest distribution/preview.json
  ```

- Stable refresh: a published `v*` tag runs the fork `update-fork-latest-json`
  job, which calls
  `python3 scripts/changelog.py sync-latest-json --version <version> --output distribution/latest.json`,
  validates the result with `validate-latest-json`, and commits only
  `distribution/latest.json` (and the cleared announcement file) to `master`.
  `scripts/release.py` also validates the current manifest before accepting
  promotion provenance. To repair a stale stable manifest, rerun the fork
  release workflow or the same `sync-latest-json` command from a checkout with a
  GitHub-authenticated `gh`; never fill checksums or asset URLs by hand.
- Preview refresh: a published `preview-*` tag builds and verifies the immutable
  release, then `preview.py manifest --sha-file preview-sha256.json` updates the
  active build and archives earlier builds before `validate-manifest` and the
  fork manifest commit step push `distribution/preview.json`. Re-running the
  workflow is safe and idempotent. To repair a stale or missing preview
  manifest, generate it from the published fork preview releases with
  `preview.py manifest` and validate it before committing.
- Stable manifest synchronization preserves imported upstream archive entries
  exactly (including legacy entries without `sha256`) and validates each
  archived entry against its own version. A generated preview entry retains
  its own tag, URLs, and checksums when it becomes an archived build.
- Operational prerequisites: fork repository settings have immutable releases
  enabled (`PUT /repos/MBanucu/herdr/immutable-releases`). Existing preview
  releases created before that setting stay non-immutable and cannot satisfy
  stable promotion; publish a new preview tag after enabling the setting rather
  than weakening `scripts/release.py` or workflow verification.
- Termux self-update remains disabled; refreshing manifests or installers does
  not change that behavior. Direct fork installers and runtime update/remote
  provisioning read the fork-owned raw manifest URLs above.

## Upstream compatibility and maintenance costs

See [Fork ownership and upstream sync guide](fork-upstream-sync.md) and
[`fork-upstream-ownership.json`](fork-upstream-ownership.json) for the current
file ownership map, sync workflow, conflict hotspots, and validation checks.
See [Fork release, update, and maintainer release policy](fork-release-policy.md)
for the maintainer release checklist, user-facing channel/update guidance,
legacy manifest repair, and incident rollback/recovery procedures.

The fork keeps upstream field names, manifest shapes, `protocol` /
`endpoint_generation` semantics, updater parsing, release-only file rules, and
preview-to-stable promotion provenance. Its intentional differences are the
asset profile (four targets with Termux and without macOS), release repository,
manifest URLs, and installer defaults. Upstream's strict five-asset checks
cannot validate fork releases, so fork-owned profiles/wrappers must supply
their own asset set rather than repeatedly weakening upstream validation.

Costs to maintain explicitly:

- Upstream workflow/script updates in preview/release/manifest generation and
  installer parsing must be merged without losing the fork asset profile,
  fork repository guards, or Termux build.
- Upstream schema or promotion-rule changes require updating the fork profile
  and invariant tests; fork-only manifest fields are not allowed.
- Omitting macOS means upstream macOS builds/packages and macOS remote hosts
  are unavailable through fork channels. Reinstating macOS should be a profile
  and matrix change only.
- Runtime manifest endpoints must stay isolated from upstream code so URL
  changes do not scatter across `src/update.rs`, `src/remote/attach.rs`, and
  installers.
- Legacy fork artifacts (`termux-*` tags, raw Termux `herdr` assets, old preview
  releases, and the mixed `0.9.5` manifest) need one-time repair and
  documentation cleanup.

## Migration plan

1. **#73 — isolate fork CI and release scripts.** Define one fork-owned release
   profile (repository `MBanucu/herdr`, four targets/names, manifest endpoints)
   and use it from minimal fork-owned wrappers or parameterized shared helpers.
   Keep upstream workflows as close to upstream as practical. Ensure preview and
   stable workflows build/publish the canonical Termux asset on fork preview and
   stable tags, validate the four-asset profile, preserve admin/tag/immutable
   provenance, and retire standalone `termux-*` channel publishing. Update
   `scripts/release.py` and workflow tests for the fork set while keeping
   upstream provenance rules intact. `scripts/release.py` already checks the
   fork four-asset set; `scripts/preview.py` and `scripts/changelog.py` still
   assume upstream five-asset targets and must consume the fork profile.
2. **#74 — generate manifests and enforce invariants.** Extend or wrap
   `scripts/changelog.py` and `scripts/preview.py` with the fork profile and
   generate `distribution/preview.json` and `distribution/latest.json` from
   published fork releases, with fork-owned manifest publication running in
   fork workflows. Replace the stale upstream preview snapshot in the fork
   repository with generated fork preview entries. Repair the current mixed
   `latest.json` by removing preview Termux URLs from stable entries; keep an
   unmodified upstream baseline only until the first fork stable release.
   Switch fork update/remote-provisioning URLs and fork installer defaults to
   the fork-owned manifests while leaving Termux self-update disabled. Add
   tests for channel/tag/repository URL matching, no preview URLs under stable
   versions, required four-asset completeness, checksum presence and equality,
   stable/preview metadata mirroring, and archive consistency. Existing fork
   preview releases are not immutable; enable immutable releases in the fork
   repository and publish a new preview rather than weakening stable promotion
   validation.
3. **#75 — inventory fork ownership and sync workflow.** Produce the
   fork-owned vs upstream-owned file map (workflows, profile/wrappers, release
   scripts, installers, update endpoint constants, platform code, vendor
   patches, docs). Document fetching/rebase or merge order, conflict hotspots,
   `just test` / workflow / manifest / installer validation commands, and
   post-sync contract checks. Classify upstreamable changes versus permanent
   fork-only policy and link the portable-pty patch index, Android platform
   contract, and this decision.
4. **#76 — document fork release/update policy and maintainer checklist.** Add
   the maintainer checklist for preview tags, stable promotion with
   `Preview:`/`Previous-Stable:` trailers, generated manifests, release asset
   and digest verification, immutable-release verification, and post-release
   cleanup without manual manifest edits. Document stable vs preview behavior,
   Termux out-of-band stable/preview install, installer guidance, legacy
   mixed-manifest repair, rollback/recovery, and upstream macOS guidance.
   Cross-link the #71 Android/Termux guide and #61 Freebuff identity decision,
   and remove legacy `termux-*` instructions from staged docs with translation
   parity.

## Explicit non-goals

- Publishing or promoting a release in this task.
- Reinstating macOS fork builds or owning Homebrew/Nix channels.
- Re-enabling in-app self-update on Android/Termux.
- Changing the upstream manifest schema, wire protocol, endpoint generation, or
  agent-detection catalog.
- Editing upstream repository files or upstream-owned release objects.
