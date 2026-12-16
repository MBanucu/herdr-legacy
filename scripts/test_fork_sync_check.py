from __future__ import annotations

import copy
import unittest
from pathlib import Path

from scripts import fork_sync_check


REPO_ROOT = Path(__file__).resolve().parents[1]


class ForkSyncCheckTests(unittest.TestCase):
    def setUp(self) -> None:
        self.ownership = fork_sync_check.load_ownership(REPO_ROOT)

    def test_current_ownership_map_is_valid(self) -> None:
        self.assertEqual(
            fork_sync_check.validate_ownership(self.ownership, REPO_ROOT), []
        )

    def test_current_manifests_and_endpoints_are_valid(self) -> None:
        self.assertEqual(fork_sync_check.validate_manifests(REPO_ROOT), [])
        self.assertEqual(fork_sync_check.validate_fork_endpoints(REPO_ROOT), [])

    def test_check_delta_accepts_declared_fork_paths(self) -> None:
        self.assertEqual(
            fork_sync_check.check_delta(
                ["src/platform/android.rs", "scripts/fork_release_profile.py"],
                self.ownership,
            ),
            [],
        )

    def test_check_delta_rejects_unclassified_upstream_owned_path(self) -> None:
        errors = fork_sync_check.check_delta(["README.md"], self.ownership)
        self.assertEqual(len(errors), 1)
        self.assertIn("unclassified fork change relative to upstream: README.md", errors[0])

    def test_duplicate_path_is_rejected(self) -> None:
        ownership = copy.deepcopy(self.ownership)
        ownership["groups"][0]["paths"].append("scripts/fork_release_profile.py")
        errors = fork_sync_check.validate_ownership(ownership, REPO_ROOT)
        self.assertTrue(any("duplicate ownership path" in error for error in errors))

    def test_missing_declared_path_is_rejected(self) -> None:
        ownership = copy.deepcopy(self.ownership)
        ownership["groups"][0]["paths"].append("docs/decisions/missing.md")
        errors = fork_sync_check.validate_ownership(ownership, REPO_ROOT)
        self.assertTrue(
            any("declared path does not exist: docs/decisions/missing.md" in error for error in errors)
        )

    def test_unknown_category_is_rejected(self) -> None:
        ownership = copy.deepcopy(self.ownership)
        ownership["groups"][0]["category"] = "unknown"
        errors = fork_sync_check.validate_ownership(ownership, REPO_ROOT)
        self.assertTrue(any("references unknown category" in error for error in errors))

    def test_ci_and_just_wire_the_sync_check(self) -> None:
        ci = (REPO_ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        justfile = (REPO_ROOT / "justfile").read_text(encoding="utf-8")
        self.assertIn("scripts/fork_sync_check.py --base-ref upstream/master", ci)
        self.assertIn("git fetch --no-tags https://github.com/herdrdev/herdr.git", ci)
        self.assertIn("scripts.test_fork_sync_check", justfile)
        self.assertIn("fork-sync-check:", justfile)


if __name__ == "__main__":
    unittest.main()
