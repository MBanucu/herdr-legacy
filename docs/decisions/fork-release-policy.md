# Fork release, update, and maintainer release policy

Status: accepted
Issue: #76 (epic #59)
Related: #72/#73/#74/#75, Android/Termux #68-#71, Freebuff #61

This is the operational policy and release checklist for `MBanucu/herdr`. It
inherits the contract in
[fork-release-update-contract.md](fork-release-update-contract.md): the fork
publishes its own releases, assets, manifests, and update endpoints; it never
publishes to upstream `herdrdev/herdr` channels or writes upstream release
objects.

## Channels, supported assets, and ownership

| Channel | Manifest | Release origin | Release type | Supported targets |
| --- | --- | --- | --- | --- |
| Stable | `distribution/latest.json` | Fork `v*` tag (first fork stable replaces the upstream baseline; baseline is rejected on stable) | Immutable GitHub release | `linux-x86_64`, `linux-aarch64`, `windows-x86_64`, `termux-aarch64` |
| Preview | `distribution/preview.json` | Fork `preview-*` tag | Immutable GitHub prerelease | `linux-x86_64`, `linux-aarch64`, `windows-x86_64`, `termux-aarch64` |

Fork-owned manifest endpoints:

- `https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/distribution/latest.json`
- `https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/distribution/preview.json`

Fork channel releases publish exactly these four assets:

| Target | Release asset | Notes |
| --- | --- | --- |
| `linux-x86_64` | `herdr-linux-x86_64` | Static Linux binary |
| `linux-aarch64` | `herdr-linux-aarch64` | Static Linux binary |
| `windows-x86_64` | `herdr-windows-x86_64.zip` | Contains `herdr.exe` and its app-local ConPTY runtime |
| `termux-aarch64` | `herdr-termux-aarch64` | Native Termux/Android aarch64 binary |

The internal Termux workflow artifact is named
`herdr-aarch64-linux-android`; the published asset, manifest key, and installer
name are always `herdr-termux-aarch64` / `termux-aarch64`. There is no
standalone `termux-*` release channel. Historical immutable `termux-*` tags and
raw `herdr` / `herdr.sha256` assets may remain for provenance, but they are
outside the current contract and must not be referenced by manifests,
installers, or current documentation.

macOS is intentionally unsupported on fork channels. Fork releases do not
build or publish `herdr-macos-*`, and validation does not require them. Use
upstream `herdrdev/herdr` for macOS, Homebrew, and Nix; the fork does not own
those channels or remote macOS provisioning. Reinstating macOS later is a
fork-profile and CI-matrix change, not a manifest-schema change.

### Manifest and update ownership

| Surface | Owner | Rule |
| --- | --- | --- |
| `herdr.dev/latest.json`, upstream assets/releases | Upstream | Never written or overwritten by fork automation |
| `distribution/latest.json`, `distribution/preview.json` | Fork generated output | Generated from published fork release metadata and digests; never hand-edited |
| Fork `preview-*` / `v*` tags, releases, asset digests | Fork | Immutable; append-only history |
| Fork asset profile and validation | Fork | Defined in `scripts/fork_release_profile.py`; keep upstream schema/provenance |
| `src/update.rs`, `src/remote/attach.rs` manifest URLs | Fork build identity | Fork builds fetch fork-owned manifests, not upstream `herdr.dev` |
| `distribution/install.sh`, Windows installer defaults | Fork | Stable default requires a fork-origin stable manifest with `channel: "stable"` and rejects the imported upstream baseline with preview guidance; preview is explicit via `HERDR_CHANNEL=preview` / `--channel preview` |
| Termux update behavior | Fork Android policy | Out-of-band only; in-app self-update and background checks stay disabled |

Current manifest state: `distribution/latest.json` is an unmodified imported
upstream `herdrdev/herdr` `0.9.5` baseline with upstream URLs/checksums only and
no `channel` marker until the first fork stable release replaces it. It must not
gain fork-only targets, preview URLs, fork version claims, or a hand-added
channel marker. `distribution/preview.json` is generated from published fork
preview releases; old non-immutable or incomplete legacy previews are not
active builds.

Until the first fork stable release, fork installers (`install.sh`,
`install.ps1`), self-update (`herdr update`), and remote provisioning reject the
imported upstream baseline on the stable channel and require an active fork
stable manifest with `channel: "stable"`. While blocked, use the preview channel
with `HERDR_CHANNEL=preview`, `--channel preview`, or
`herdr channel set preview`; Termux has fork assets only on preview until the
first fork stable release. The first fork stable release, published through the
existing preview -> stable promotion pipeline, replaces the baseline with a
generated fork-origin manifest containing `linux-x86_64`, `linux-aarch64`,
`windows-x86_64`, `termux-aarch64`, and `channel: "stable"`. Manifests are never
hand-edited.

## Update behavior and user-facing channel guidance

### Direct Linux and Windows fork installs

Fork builds keep the upstream channel commands and update flow, but read the
fork-owned manifests:

```bash
herdr channel show            # stable or preview
herdr channel set preview     # opt into fork preview builds
herdr channel set stable      # return a direct install to fork stable
herdr update                  # update from the selected fork channel
```

- Stable is the default for new direct installs, but until the first fork stable
  release replaces the imported upstream baseline, fork builds and remote
  provisioning reject upstream-origin stable manifests and require `channel:
  "stable"`. While stable is blocked, use preview with `HERDR_CHANNEL=preview`,
  `--channel preview`, or `herdr channel set preview`. On direct installs, self-update
  runs during `herdr update` and after `herdr channel set stable` writes config,
  surfacing the stable-unavailable preview guidance. On Termux, `herdr channel set`
  continues to print the out-of-band update guidance instead of attempting self-update.
- Preview is opt-in and may regress; select it at install time with
  `HERDR_CHANNEL=preview` or `--channel preview`, or later with
  `herdr channel set preview`.
- Preview builds default to the preview update channel on every platform when
  config does not override `[update].channel`, so a directly installed preview
  stays on preview until it is switched back deliberately.
- `herdr update`, background update checks, and remote server provisioning use
  the fork manifests and validate fork-origin asset URLs. They must not update a
  fork binary from upstream `herdr.dev` manifests.
- Package-manager installs stay package-manager managed. The fork does not own
  Homebrew, mise, or Nix channels.
- After updating, restart the session to adopt server-side changes; compatible
  servers remain running until then. See
  `docs/next/website/src/content/docs/install.mdx` for the general channel,
  update, and live-handoff behavior.

### Android and Termux

Termux uses the same `herdr-termux-aarch64` asset and `termux-aarch64`
manifest key in both channels, but updates are always out-of-band:

- `herdr update` exits before network or channel work with
  `self-update is disabled for Android/Termux builds; update with the install script or package manager`.
- Background update checks are disabled.
- `herdr channel set` prints that guidance and does not install or switch a
  binary.
- Until the first fork stable release, stable installs are blocked: the
  imported upstream baseline has no `channel: "stable"` marker or fork
  `termux-aarch64` asset, and the installer rejects it with preview guidance.
  Termux has fork assets only on preview until the first fork stable release.
- Preview installs use the same installer with explicit `HERDR_CHANNEL=preview`
  or `--channel preview`, resolving `distribution/preview.json` and verifying
  `assets.termux-aarch64.sha256`; a manually downloaded verified preview asset
  remains an alternative. The installer never switches channels implicitly.
- After the first fork stable release, stable installs use the fork installer
  (default channel, resolving the generated fork-origin
  `distribution/latest.json` with `channel: "stable"`) or a manually downloaded
  `v*` asset verified against `sha256.termux-aarch64`. To return to stable after
  the first fork stable release, rerun the installer with the default stable
  channel.
- Preview builds carry preview identity (`-preview.<build_id>`) through the
  Termux workflow inputs, so Termux preview binaries report their preview build
  in `herdr --version`.
- Restart the running session after replacing the binary. Stopping a server
  ends pane processes; saved layout and eligible agent sessions restore on the
  next start.

See the [Android/Termux platform contract](android-termux-platform-contract.md)
and the staged [Android and Termux guide](../next/website/src/content/docs/android-termux.mdx)
(also [日本語](../next/website/src/content/docs/ja/android-termux.mdx) ·
[简体中文](../next/website/src/content/docs/zh-cn/android-termux.mdx)).

### Installers

`distribution/install.sh` defaults to the stable channel and resolves the fork
stable manifest; `HERDR_CHANNEL=preview` or `--channel preview` selects
`distribution/preview.json`. Stable requires a fork-origin manifest with
`channel: "stable"`; until the first fork stable release replaces the imported
upstream baseline, stable installs fail before download with preview guidance.
For the selected stable or preview asset, the installer validates the URL
against fork repo `MBanucu/herdr`, channel tag (`v<version>` or
`preview-<build_id>`), and expected asset name, rejecting upstream or other
origins, unexpected tags, unsupported targets, and missing or invalid checksums.
It parses both canonical schemas (stable flat string assets with top-level
`sha256`; preview asset objects with `url` + `sha256`), reads only top-level
`assets`, validates manifest channels, and fails on channel/schema mismatch.
`HERDR_MANIFEST_URL` is a transport/test override, not a channel switch.
Fork-distributed Windows installers use the same explicit
`-Channel`/`HERDR_CHANNEL` selection, fork-origin validation, and schema
validation. Invalid channels or arguments and manifest mismatches fail without
replacing an existing binary, and no installer silently switches channels.

Explicit preview installs:

```bash
curl -fsSL https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/distribution/install.sh \
  | HERDR_CHANNEL=preview sh
curl -fsSL https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/distribution/install.sh \
  | sh -s -- --channel preview
```

## Maintainer release checklist

All release actions require a GitHub-authenticated admin of `MBanucu/herdr`.
Tags are admin-protected, and preview/stable workflows re-check admin permission
for both the original and rerun actor.

### One-time repository prerequisites

- Immutable releases are enabled for `MBanucu/herdr`:
  `gh api -X PUT repos/MBanucu/herdr/immutable-releases` (already enabled in
  normal operation; verify release responses report `"immutable": true`).
- Required repository settings and secrets for fork workflow publication are
  present; no upstream repository secrets are reused.
- A new preview tag must be published after enabling immutable releases; old
  non-immutable previews cannot satisfy stable promotion.

### Before tagging anything

1. Work from an updated checkout; do not tag a dirty tree or an untested sync:

   ```bash
   git fetch origin --prune --tags
   git switch master
   git pull --ff-only origin master
   ```

2. Run repository validation:

   ```bash
   just check
   just release-docs-check
   python3 scripts/fork_sync_check.py --base-ref upstream/master
   python3 scripts/changelog.py validate-latest-json --manifest distribution/latest.json --repo MBanucu/herdr
   python3 scripts/preview.py validate-manifest --manifest distribution/preview.json --repo MBanucu/herdr
   ```

3. Confirm staged docs/translations and release metadata are finalized in
   `docs/next`, no published `docs/preview/` or `docs/versions/` tree was
   hand-edited, and `docs/next/product-announcement.json` is valid. Never edit
   `distribution/latest.json` or `distribution/preview.json` manually.

### Preview release

1. Select a source commit that is reachable from `origin/master` and contains
   the tag-triggered Preview workflow. Publish a preview even for a hotfix. For
   an isolated hotfix, create `release/<name>` from the current published
   stable tag, apply only the reviewed fix, push that branch, preview its tip,
   and ensure the fix also reaches `master`.
2. Create and push the annotated preview tag with the project recipe:

   ```bash
   just preview <commit-or-ref>
   ```

   `just preview` validates the source with `scripts/release.py preview-source`
   and creates/pushes `preview-<commit-date>-<12-char-sha>`. Do not hand-craft
   or move tags.
3. Watch the `Preview` workflow to completion. It validates the admin actor and
   rerun actor, runs checks, builds the three native targets plus Termux, stages
   `herdr-termux-aarch64`, creates and publishes an immutable prerelease,
   verifies immutable status and exact four-asset digests, then generates,
   validates, and commits `distribution/preview.json` to `master` (retrying
   rebase/push on concurrent `master` changes).
4. Verify the published preview before promoting anything:

   ```bash
   build_id=2026-12-15-85b6e33a5447   # example: use the new preview build id
   gh api "repos/MBanucu/herdr/releases/tags/preview-$build_id" \
     --jq '{immutable, draft, prerelease, target_commitish, assets: [.assets[] | {name, digest}]}'
   python3 scripts/preview.py validate-manifest --manifest distribution/preview.json --repo MBanucu/herdr
   ```

   Check: tag and full commit match `build_id`; `immutable` is `true`; `draft`
   is `false`; `prerelease` is `true`; asset names are exactly
   `herdr-linux-x86_64`, `herdr-linux-aarch64`, `herdr-windows-x86_64.zip`, and
   `herdr-termux-aarch64`; each `sha256:` digest matches the corresponding
   `distribution/preview.json` active `assets` entry and
   `builds.<build_id>`; notes contain only the build identifier and comparison
   link.
5. If the Preview workflow fails before publication, fix the workflow/config and
   rerun it; do not hand-edit manifests or upload/replace release assets. If the
   source is wrong, publish a new preview tag from a corrected commit rather
   than moving the old tag.

### Stable promotion

Stable promotion starts from a published immutable preview tag, never from
current `master` and never by merging newer `master` into the candidate.

1. Check out the selected preview in an isolated checkout/branch:

   ```bash
   git fetch origin --prune --tags
   git switch -c release/<version> preview-<build_id>
   ```

2. Prepare release-only metadata:

   ```bash
   just release-prepare <version> preview-<build_id>
   ```

   This verifies the published preview is immutable with exact assets, runs
   `just pre-release-check` (docs contract, render scaling, release smoke), runs
   `changelog.py prepare`, copies `CHANGELOG.md` to
   `docs/next/CHANGELOG.md`, bumps only the `herdr` version in `Cargo.toml` /
   `Cargo.lock`, runs `just check`, and commits `release: v<version>`. Allowed
   release-preparation differences from the preview are limited to
   `CHANGELOG.md`, `docs/next/CHANGELOG.md`, staged READMEs,
   `docs/next/product-announcement.json`, `skills/herdr/SKILL.md`, the `herdr`
   package version in Cargo metadata, and regular staged docs under
   `docs/next/website/src/content/docs/`. Any code, dependency, workflow, or
   other change requires a new preview.

3. Inspect the release commit/diff against the preview and confirm only allowed
   release-preparation files changed. Then publish:

   ```bash
   just release-publish <version> preview-<build_id>
   ```

   (`just release <version> preview-<build_id>` runs prepare then publish when
   starting from a clean preview checkout.) `just release-publish` requires a
   clean tree, validates version/docs/manifest/provenance with
   `scripts/release.py check`, and creates an annotated `v<version>` tag with
   exactly one `Preview: <preview-tag>` trailer and exactly one
   `Previous-Stable: v<previous>` trailer naming the currently published stable
   release. It pushes only the tag.
4. Watch the `Release` workflow to completion. `validate-release-source`
   re-checks the admin actor, published immutable preview, release-only diff,
   valid manifests, increasing version, and `Previous-Stable`; build jobs verify
   the tag matches `Cargo.toml`; release verification requires an immutable,
   published, non-prerelease release with exactly the four fork assets; and
   `update-fork-latest-json` runs
   `changelog.py sync-latest-json --version <version> --repo MBanucu/herdr`,
   validates the result, clears `docs/next/product-announcement.json` when it
   matches the tag, and commits only the generated manifest updates (with
   rebase/push retries).
5. Verify the stable release and both manifests:

   ```bash
   version=0.9.6   # use the released version
   gh api "repos/MBanucu/herdr/releases/tags/v$version" \
     --jq '{immutable, draft, prerelease, assets: [.assets[] | {name, digest}]}'
   python3 scripts/changelog.py validate-latest-json --manifest distribution/latest.json --repo MBanucu/herdr
   python3 scripts/changelog.py verify-release-state --version "$version" --repo MBanucu/herdr \
     --live-url https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/distribution/latest.json
   python3 scripts/preview.py validate-manifest --manifest distribution/preview.json --repo MBanucu/herdr
   ```

   Check: `immutable` is `true`; `draft` and `prerelease` are `false`; asset
   names are exactly the four supported targets; every `.digest` (without the
   `sha256:` prefix) equals the manifest digest; stable URLs are
   `https://github.com/MBanucu/herdr/releases/download/v<version>/<asset>`;
   `releases.<version>` mirrors top-level metadata; `releases.0.9.5` (and other
   imported upstream history) keeps its upstream origin and shape; no preview URL
   appears anywhere under a stable version. `verify-release-state` checks the
   GitHub release against the local and live stable manifests and confirms asset
   URLs resolve.

6. Post-release cleanup:

   - Delete the temporary `release/<version>`/hotfix branch locally and remotely
     after publication and metadata reconciliation; ensure any hotfix fix is
     also on `master`.
   - Remove temporary checkouts, notes, sha files, and local test artifacts. Do
     not delete published tags, immutable releases, or retained preview releases.
   - Confirm the generated `distribution/latest.json` (and any
     `docs/next/product-announcement.json` clear) commit is on `master` and the
     working tree is clean.
   - Fork releases do not run upstream-only jobs such as Nix package dispatch,
     upstream docs version snapshots, or automatic issue closing; handle any
     fork release tracking manually.

## Legacy and hand-edited manifest repair

Validation is authoritative. Never hand-edit `distribution/latest.json` or
`distribution/preview.json`, hand-fill checksums, or resolve a merge conflict by
choosing JSON hunks. If a manifest is stale, mixed-origin, missing assets, or
contains preview URLs under stable, restore a generated file or regenerate it
from published GitHub release metadata.

Common legacy symptoms:

- A stable entry mixing upstream stable URLs with a fork preview Termux URL, or
  adding `termux-aarch64`/macOS assets to the imported upstream baseline.
- Preview URLs, `preview.json` references, or wrong-repository/wrong-tag URLs
  anywhere in `distribution/latest.json`.
- Missing or extra targets, missing/mismatched lowercase 64-hex digests,
  `releases.<version>` not mirroring top level, or archived entries mixing
  origins.
- Stale/missing `distribution/preview.json` active build, checksum mismatch with
  the published preview release, or an old incomplete/non-immutable preview
  treated as active.

Repair procedures:

- **Stable newer published release:** from a clean checkout with authenticated
  `gh`, run the same generator the release workflow uses, inspect the diff,
  validate, and open/merge a PR:

  ```bash
  python3 scripts/changelog.py sync-latest-json --version <version> --repo MBanucu/herdr \
    --output distribution/latest.json \
    --protocol <protocol> --endpoint-generation <endpoint-generation>
  python3 scripts/changelog.py validate-latest-json --manifest distribution/latest.json --repo MBanucu/herdr
  ```

  `sync-latest-json` requires the checked-in manifest version to be older than
  the target release, preserves archived entries from the checked-in manifest,
  and clears the announcement file when one is present.

- **Same-version or corrupted stable manifest:** find the last known-good
  generated commit with `git log -p -- distribution/latest.json`, restore that
  generated file (or reset to the unmodified imported upstream `0.9.5`
  baseline before the first fork stable), and validate. If a published stable
  version must be regenerated and the checked-in manifest is older than it,
  rerun the `update-fork-latest-json` job for that release tag or use
  `sync-latest-json`. Do not manually patch the JSON. Repair the unmodified
  upstream baseline only by restoring the exact imported upstream file.

- **Preview manifest stale or missing:** rerun the `Preview` workflow for the
  published `preview-*` tag. It reuses an existing immutable release only when
  its tag/commit/assets/digests exactly match the run artifacts, then
  regenerates, validates, and commits `distribution/preview.json`. If
  regenerating locally, preserve the existing generated manifest so archived
  `builds` are retained, and pass metadata and asset digests from the published
  release (not guessed values):

  ```bash
  python3 scripts/preview.py manifest --output distribution/preview.json --repo MBanucu/herdr \
    --tag preview-<build_id> --build-id <build_id> --commit <full-sha> \
    --built-at <utc-timestamp> --base-version <version> --protocol <n> \
    --endpoint-generation <n> --notes <published-notes-file> \
    --sha-file <asset-digest-json> --retain 30
  python3 scripts/preview.py validate-manifest --manifest distribution/preview.json --repo MBanucu/herdr
  ```

  Never invent checksums or edit archived build entries by hand. Old legacy
  releases/tags such as `termux-*`, raw `herdr` assets, and incomplete preview
  releases stay untouched for provenance but are not added to current manifests.

## Incident rollback and recovery

Published immutable releases, tags, and assets are append-only history. Do not
delete, retag, overwrite, or move a published release, and never force-push
`master`.

- **Failed workflow before publication:** fix the workflow/configuration and
  rerun the same tag/workflow. Reruns are admin-gated and serialized by workflow
  concurrency. If a tag was pushed for the wrong source and never produced a
  release or manifest entry, an admin may remove that unpublished tag after
  incident review and publish a new preview from the corrected commit.
- **Bad preview:** do not rewrite the preview tag or release. Publish a new
  preview from a corrected commit (`just preview <ref>`); the manifest keeps the
  previous builds archived. After the first fork stable release, users can
  return to stable; before it, stable is blocked, so users must move to a
  corrected preview. Termux users must replace the binary out-of-band.
- **Bad stable:** do not reuse the version, tag, or assets. Fix the source,
  publish a new preview, and promote a new higher patch stable through the normal
  checklist. Publish complete release notes identifying the issue.
- **Urgent stable manifest rollback:** prefer publishing the corrective stable.
  If a manifest must stop offering a bad stable immediately, revert the
  generated manifest commit through a reviewed PR (never hand-edit), restore
  the prior validated generated manifest, and rerun the validators. This only
  affects clients that have not yet updated; clients already on the bad binary
  need the corrective release or a manual reinstall. Record the incident and
  ensure the next stable version is higher than every published stable tag.
- **Manifest publication race or retry exhaustion:** rerun the manifest job or
  let the next workflow retry; confirm the generated commit landed on `master`
  and passes validators. Do not resolve concurrent manifest edits by hand.
- **Accidental manifest edit or sync conflict:** restore the generated file from
  the last good generated commit or regenerate with the commands above,
  validate, and commit the regenerated result through a PR.

## Related contracts and guides

- [Fork release, asset, and update-channel contract](fork-release-update-contract.md)
- [Fork ownership and upstream sync guide](fork-upstream-sync.md) and
  [`fork-upstream-ownership.json`](fork-upstream-ownership.json)
- [Android/Termux platform contract](android-termux-platform-contract.md) and
  the staged [Android and Termux guide](../next/website/src/content/docs/android-termux.mdx)
- [Freebuff session identity ownership](freebuff-session-identity.md) and the
  staged [integrations guide](../next/website/src/content/docs/integrations.mdx)
  (`#freebuff`), with [Japanese](../next/website/src/content/docs/ja/integrations.mdx)
  and [Simplified Chinese](../next/website/src/content/docs/zh-cn/integrations.mdx)
  translations
- Vendor patch indexes:
  [`vendor/portable-pty.patches.md`](../../vendor/portable-pty.patches.md) and
  [`vendor/libghostty-vt.patches.md`](../../vendor/libghostty-vt.patches.md)
