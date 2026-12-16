"""Check fork ownership, generated manifests, and upstream sync boundaries.

Run without arguments for static checks that work without an upstream remote.
Pass ``--base-ref upstream/master`` after fetching upstream to also reject any
fork diff path that is not classified in docs/decisions/fork-upstream-ownership.json.
See docs/decisions/fork-upstream-sync.md.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Any

try:
    from scripts.changelog import validate_latest_manifest
    from scripts.fork_release_profile import FORK_RELEASE_PROFILE
    from scripts.preview import validate_preview_manifest
except ModuleNotFoundError:  # executed directly from scripts/
    from changelog import validate_latest_manifest
    from fork_release_profile import FORK_RELEASE_PROFILE
    from preview import validate_preview_manifest

REPO_ROOT = Path(__file__).resolve().parents[1]
OWNERSHIP_PATH = Path("docs/decisions/fork-upstream-ownership.json")
COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
UPSTREAM_MANIFEST_URLS = (
    "https://herdr.dev/latest.json",
    "https://herdr.dev/preview.json",
)
RUNTIME_MANIFEST_PATHS = ("src/update.rs", "src/remote/attach.rs")
INSTALLER_MANIFEST_PATHS = ("distribution/install.ps1", "distribution/install.sh")


def load_ownership(repo_root: Path = REPO_ROOT) -> dict[str, Any]:
    path = repo_root / OWNERSHIP_PATH
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise ValueError(f"{OWNERSHIP_PATH}: cannot read ownership map: {exc}") from exc
    if not isinstance(data, dict):
        raise ValueError(f"{OWNERSHIP_PATH}: ownership map must be a JSON object")
    return data


def ownership_paths(ownership: dict[str, Any]) -> tuple[set[str], list[str]]:
    declared: set[str] = set()
    errors: list[str] = []
    groups = ownership.get("groups")
    if not isinstance(groups, list):
        return declared, [f"{OWNERSHIP_PATH}: groups must be a list"]
    for index, group in enumerate(groups):
        if not isinstance(group, dict):
            errors.append(f"{OWNERSHIP_PATH}: groups[{index}] must be an object")
            continue
        group_id = group.get("id", f"groups[{index}]")
        paths = group.get("paths")
        if not isinstance(paths, list) or not paths:
            errors.append(f"{OWNERSHIP_PATH}: {group_id} must list at least one path")
            continue
        for raw_path in paths:
            if not isinstance(raw_path, str) or not raw_path.strip():
                errors.append(f"{OWNERSHIP_PATH}: {group_id} has an empty path")
                continue
            if raw_path.startswith("/") or ".." in Path(raw_path).parts:
                errors.append(
                    f"{OWNERSHIP_PATH}: {group_id} path must be repository-relative: {raw_path}"
                )
                continue
            if raw_path in declared:
                errors.append(
                    f"{OWNERSHIP_PATH}: duplicate ownership path: {raw_path}"
                )
                continue
            declared.add(raw_path)
    return declared, errors


def validate_ownership(
    ownership: dict[str, Any], repo_root: Path = REPO_ROOT
) -> list[str]:
    errors: list[str] = []
    if ownership.get("schema_version") != 1:
        errors.append(f"{OWNERSHIP_PATH}: schema_version must be 1")
    for key in ("upstream_repository", "fork_repository"):
        value = ownership.get(key)
        if not isinstance(value, str) or not value.strip():
            errors.append(f"{OWNERSHIP_PATH}: {key} must be a non-empty string")

    audited = ownership.get("audited_against")
    if not isinstance(audited, dict):
        errors.append(f"{OWNERSHIP_PATH}: audited_against must be an object")
    else:
        for key in ("upstream_commit", "fork_commit"):
            value = audited.get(key)
            if not isinstance(value, str) or not COMMIT_RE.fullmatch(value):
                errors.append(
                    f"{OWNERSHIP_PATH}: audited_against.{key} must be a 40-character commit"
                )
        date = audited.get("date")
        if not isinstance(date, str) or not DATE_RE.fullmatch(date):
            errors.append(
                f"{OWNERSHIP_PATH}: audited_against.date must be YYYY-MM-DD"
            )

    categories = ownership.get("categories")
    category_ids: set[str] = set()
    if not isinstance(categories, list) or not categories:
        errors.append(f"{OWNERSHIP_PATH}: categories must be a non-empty list")
    else:
        for index, category in enumerate(categories):
            if not isinstance(category, dict):
                errors.append(f"{OWNERSHIP_PATH}: categories[{index}] must be an object")
                continue
            category_id = category.get("id")
            if not isinstance(category_id, str) or not category_id.strip():
                errors.append(f"{OWNERSHIP_PATH}: categories[{index}] needs an id")
                continue
            if category_id in category_ids:
                errors.append(f"{OWNERSHIP_PATH}: duplicate category id: {category_id}")
                continue
            category_ids.add(category_id)
            for field in ("owner", "upstream_disposition", "description"):
                value = category.get(field)
                if not isinstance(value, str) or not value.strip():
                    errors.append(
                        f"{OWNERSHIP_PATH}: category {category_id} needs a non-empty {field}"
                    )

    groups = ownership.get("groups")
    group_ids: set[str] = set()
    if not isinstance(groups, list) or not groups:
        errors.append(f"{OWNERSHIP_PATH}: groups must be a non-empty list")
    else:
        for index, group in enumerate(groups):
            if not isinstance(group, dict):
                errors.append(f"{OWNERSHIP_PATH}: groups[{index}] must be an object")
                continue
            group_id = group.get("id")
            if not isinstance(group_id, str) or not group_id.strip():
                errors.append(f"{OWNERSHIP_PATH}: groups[{index}] needs an id")
            elif group_id in group_ids:
                errors.append(f"{OWNERSHIP_PATH}: duplicate group id: {group_id}")
            else:
                group_ids.add(group_id)
            label = group_id if isinstance(group_id, str) and group_id else f"groups[{index}]"
            category = group.get("category")
            if category not in category_ids:
                errors.append(
                    f"{OWNERSHIP_PATH}: {label} references unknown category {category!r}"
                )
            for field in ("surface", "reason"):
                value = group.get(field)
                if not isinstance(value, str) or not value.strip():
                    errors.append(f"{OWNERSHIP_PATH}: {label} needs a non-empty {field}")
            paths = group.get("paths")
            if not isinstance(paths, list) or not paths:
                errors.append(
                    f"{OWNERSHIP_PATH}: {label} must list at least one path"
                )

    declared, path_errors = ownership_paths(ownership)
    errors.extend(path_errors)
    for raw_path in sorted(declared):
        target = repo_root / raw_path
        if not target.is_file():
            errors.append(
                f"{OWNERSHIP_PATH}: declared path does not exist: {raw_path}"
            )
    return errors


def validate_manifests(repo_root: Path = REPO_ROOT) -> list[str]:
    errors: list[str] = []
    checks = (
        ("distribution/latest.json", validate_latest_manifest),
        ("distribution/preview.json", validate_preview_manifest),
    )
    for relative, validator in checks:
        path = repo_root / relative
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            validator(data)
        except (OSError, ValueError) as exc:
            errors.append(f"{relative}: {exc}")
    return errors


def validate_fork_endpoints(repo_root: Path = REPO_ROOT) -> list[str]:
    errors: list[str] = []
    profile = FORK_RELEASE_PROFILE
    for relative in RUNTIME_MANIFEST_PATHS + INSTALLER_MANIFEST_PATHS:
        path = repo_root / relative
        try:
            content = path.read_text(encoding="utf-8")
        except OSError as exc:
            errors.append(f"{relative}: cannot read fork endpoint file: {exc}")
            continue
        if profile.stable_manifest_url not in content:
            errors.append(
                f"{relative}: missing fork stable manifest URL {profile.stable_manifest_url}"
            )
        for upstream_url in UPSTREAM_MANIFEST_URLS:
            if upstream_url in content:
                errors.append(
                    f"{relative}: must not contain upstream manifest URL {upstream_url}"
                )
    for relative in RUNTIME_MANIFEST_PATHS + (
        "distribution/install.ps1",
        "distribution/install.sh",
    ):
        path = repo_root / relative
        try:
            content = path.read_text(encoding="utf-8")
        except OSError:
            continue
        if profile.preview_manifest_url not in content:
            errors.append(
                f"{relative}: missing fork preview manifest URL {profile.preview_manifest_url}"
            )
    install_cmd = repo_root / "distribution/install.cmd"
    try:
        install_cmd_content = install_cmd.read_text(encoding="utf-8")
    except OSError as exc:
        errors.append(f"distribution/install.cmd: cannot read installer: {exc}")
    else:
        fork_installer_url = (
            "https://raw.githubusercontent.com/MBanucu/herdr/refs/heads/master/"
            "distribution/install.ps1"
        )
        if fork_installer_url not in install_cmd_content:
            errors.append(
                "distribution/install.cmd: missing fork install.ps1 URL"
            )
    return errors


def changed_paths(repo_root: Path, base_ref: str) -> list[str]:
    try:
        resolved = subprocess.check_output(
            ["git", "rev-parse", "--verify", f"{base_ref}^{{commit}}"],
            cwd=repo_root,
            text=True,
            stderr=subprocess.STDOUT,
        ).strip()
    except subprocess.CalledProcessError as exc:
        raise ValueError(
            f"cannot resolve base ref {base_ref!r}; fetch upstream first "
            f"({exc.output.strip()})"
        ) from exc
    output = subprocess.check_output(
        ["git", "diff", "--name-only", "--no-renames", f"{resolved}...HEAD"],
        cwd=repo_root,
        text=True,
    )
    return sorted(line for line in output.splitlines() if line.strip())


def check_delta(changed: list[str], ownership: dict[str, Any]) -> list[str]:
    declared, errors = ownership_paths(ownership)
    if errors:
        return errors
    return [
        f"unclassified fork change relative to upstream: {path}; "
        "restore the upstream-owned file or add a documented ownership entry"
        for path in sorted(changed)
        if path not in declared
    ]


def run_checks(repo_root: Path = REPO_ROOT, base_ref: str | None = None) -> list[str]:
    errors: list[str] = []
    try:
        ownership = load_ownership(repo_root)
    except ValueError as exc:
        return [str(exc)]
    errors.extend(validate_ownership(ownership, repo_root))
    errors.extend(validate_manifests(repo_root))
    errors.extend(validate_fork_endpoints(repo_root))
    if base_ref:
        try:
            changed = changed_paths(repo_root, base_ref)
        except (ValueError, subprocess.CalledProcessError) as exc:
            errors.append(str(exc))
        else:
            errors.extend(check_delta(changed, ownership))
    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Validate fork ownership map, generated manifests, and sync boundaries"
    )
    parser.add_argument(
        "--base-ref",
        help="upstream git ref whose fork diff must be fully classified (for example upstream/master)",
    )
    args = parser.parse_args(argv)
    errors = run_checks(REPO_ROOT, args.base_ref)
    if errors:
        print("fork sync check failed:", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1
    print("fork ownership map: OK")
    print("stable manifest (distribution/latest.json): OK")
    print("preview manifest (distribution/preview.json): OK")
    print("fork release endpoints: OK")
    if args.base_ref:
        print(f"fork diff classified against {args.base_ref}: OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
