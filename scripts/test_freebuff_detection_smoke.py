import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from scripts import freebuff_detection_smoke as smoke


def freebuff_manifest(
    root: Path,
    agent_id: str = "freebuff",
    version: str = "2026.12.15.3",
) -> Path:
    path = root / "freebuff.toml"
    path.write_text(
        f'''id = "{agent_id}"
version = "{version}"
min_engine_version = 1
updated_at = "2026-12-15T00:00:00Z"

[[rules]]
id = "idle"
state = "idle"
contains = ["Enter a coding task"]
''',
        encoding="utf-8",
        newline="\n",
    )
    return path


def fake_probe(binary: str) -> str:
    if binary == "herdr":
        return "herdr 0.9.5"
    if binary == "freebuff":
        return "0.2.38"
    raise AssertionError(f"unexpected version probe: {binary}")


class FreebuffDetectionSmokeTests(unittest.TestCase):
    def stage(
        self,
        root: Path,
        *,
        run_dir: Path | None = None,
        manifest: Path | None = None,
        app_dir: str = "herdr",
        session: str | None = "smoke-freebuff-test",
    ) -> dict:
        manifest_path = manifest or freebuff_manifest(root)
        with patch.object(smoke, "probe_cli_version", side_effect=fake_probe):
            return smoke.stage_run(
                manifest_path=manifest_path,
                run_dir=run_dir,
                app_dir=app_dir,
                session=session,
            )

    def test_stage_refuses_preexisting_override_without_touching_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            override = run / "config" / "herdr" / "agent-detection" / "freebuff.toml"
            override.parent.mkdir(parents=True)
            sentinel = b"user-owned override\n"
            override.write_bytes(sentinel)
            manifest = freebuff_manifest(root)

            with self.assertRaisesRegex(smoke.SmokeError, "pre-existing override"):
                self.stage(root, run_dir=run, manifest=manifest)

            self.assertEqual(override.read_bytes(), sentinel)
            self.assertFalse((run / "metadata.json").exists())
            self.assertFalse((run / "config" / "herdr" / "config.toml").exists())

    def test_stage_records_and_never_touches_preexisting_user_global_override(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home = root / "home"
            user_override = home / ".config" / "herdr" / "agent-detection" / "freebuff.toml"
            user_override.parent.mkdir(parents=True)
            sentinel = b"user-global override\n"
            user_override.write_bytes(sentinel)
            run = root / "run"
            manifest = freebuff_manifest(root)

            with patch.dict(
                os.environ,
                {"HOME": str(home), "XDG_CONFIG_HOME": ""},
            ):
                metadata = self.stage(root, run_dir=run, manifest=manifest)
                self.assertEqual(user_override.read_bytes(), sentinel)
                self.assertTrue(metadata["user_override"]["existed"])
                self.assertEqual(
                    metadata["user_override"]["sha256"],
                    smoke.sha256_bytes(sentinel),
                )
                result = smoke.cleanup_run(run, delete_run_dir=True)

            self.assertEqual(user_override.read_bytes(), sentinel)
            self.assertTrue(result["user_override_unchanged"])

    def test_stage_creates_isolated_config_and_exact_manifest_override(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "smoke-run"
            manifest = freebuff_manifest(root)

            metadata = self.stage(
                root,
                run_dir=run,
                manifest=manifest,
                app_dir="herdr",
                session="smoke-freebuff-stage",
            )

            override = Path(metadata["override_path"])
            self.assertEqual(override.read_bytes(), manifest.read_bytes())
            self.assertEqual(metadata["freebuff_cli_version"], "0.2.38")
            self.assertEqual(metadata["herdr_version"], "herdr 0.9.5")
            self.assertEqual(metadata["manifest_version"], "2026.12.15.3")
            self.assertEqual(metadata["app_dir"], "herdr")
            self.assertEqual(metadata["session"], "smoke-freebuff-stage")
            config = Path(metadata["config_path"]).read_text(encoding="utf-8")
            self.assertIn("allow_nested = true", config)
            self.assertIn("manifest_check = false", config)
            self.assertIn("onboarding = false", config)
            self.assertTrue((run / "metadata.json").is_file())
            self.assertEqual(
                json.loads((run / "metadata.json").read_text(encoding="utf-8"))["tool"],
                smoke.SMOKE_TOOL_ID,
            )

    def test_stage_rejects_wrong_agent_manifest_without_creating_override(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            manifest = freebuff_manifest(root, agent_id="codex")

            with self.assertRaisesRegex(smoke.SmokeError, "expected 'freebuff'"):
                self.stage(root, run_dir=run, manifest=manifest)

            self.assertFalse(run.exists())

    def test_validate_session_rejects_default_and_whitespace(self):
        for value in ("default", "DEFAULT", "", "  ", "smoke test"):
            with self.subTest(value=value):
                with self.assertRaises(smoke.SmokeError):
                    smoke.validate_session(value)
        self.assertEqual(smoke.validate_session("smoke-freebuff-1"), "smoke-freebuff-1")

    def test_default_run_parent_honors_termux_tmpdir_and_prefix(self):
        prefix = "/data/data/com.termux/files/usr"
        self.assertEqual(
            smoke.default_run_parent(
                {"TMPDIR": f"{prefix}/tmp", "PREFIX": prefix},
                var_tmp_available=False,
            ),
            Path(f"{prefix}/tmp"),
        )
        self.assertEqual(
            smoke.default_run_parent({"PREFIX": prefix}, var_tmp_available=True),
            Path(f"{prefix}/tmp"),
        )
        self.assertEqual(
            smoke.default_run_parent({}, var_tmp_available=True),
            Path("/var/tmp"),
        )
        self.assertEqual(
            smoke.default_run_parent({}, var_tmp_available=False),
            Path(tempfile.gettempdir()),
        )

    def test_cleanup_removes_only_staged_override_and_can_delete_run(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            metadata = self.stage(root, run_dir=run)
            override = Path(metadata["override_path"])

            result = smoke.cleanup_run(run)
            self.assertEqual(result["override_status"], "removed")
            self.assertFalse(override.exists())
            self.assertTrue((run / "metadata.json").is_file())
            self.assertTrue(Path(metadata["config_path"]).is_file())

            second = smoke.cleanup_run(run)
            self.assertEqual(second["override_status"], "absent")

            deleted = smoke.cleanup_run(run, delete_run_dir=True)
            self.assertTrue(deleted["run_dir_removed"])
            self.assertFalse(run.exists())

    def test_cleanup_refuses_modified_override(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            metadata = self.stage(root, run_dir=run)
            override = Path(metadata["override_path"])
            override.write_bytes(b"changed by someone else\n")

            with self.assertRaisesRegex(smoke.SmokeError, "modified override"):
                smoke.cleanup_run(run)

            self.assertEqual(override.read_bytes(), b"changed by someone else\n")
            self.assertTrue(run.is_dir())

    def test_cleanup_rejects_directory_without_smoke_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(smoke.SmokeError, "not a staged smoke run"):
                smoke.cleanup_run(Path(tmp))

    def test_reload_clears_inherited_session_env_and_verifies_override_status(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            metadata = self.stage(root, run_dir=run)
            calls: list[tuple[list[str], dict[str, str]]] = []

            def fake_run(argv, env, timeout=30.0):
                calls.append((list(argv), dict(env)))
                if argv[1:] == ["server", "reload-agent-manifests"]:
                    return subprocess.CompletedProcess(argv, 0, b"reloaded\n", b"")
                if argv[1:] == ["server", "agent-manifests", "--json"]:
                    payload = {
                        "result": {
                            "manifests": [
                                {
                                    "agent": "freebuff",
                                    "source": metadata["override_path"],
                                    "source_kind": "local override",
                                    "active_version": metadata["manifest_version"],
                                }
                            ]
                        }
                    }
                    return subprocess.CompletedProcess(
                        argv, 0, json.dumps(payload).encode(), b""
                    )
                raise AssertionError(f"unexpected command: {argv}")

            inherited = {
                "HERDR_SOCKET_PATH": "/parent/socket",
                "HERDR_CLIENT_SOCKET_PATH": "/parent/client",
                "HERDR_WORKSPACE_ID": "w1",
                "HERDR_TAB_ID": "w1:t1",
                "HERDR_PANE_ID": "w1:p1",
                "HERDR_SESSION": "default",
                "HERDR_ENV": "1",
            }
            with patch.dict(os.environ, inherited), patch.object(
                smoke, "run_command_bytes", side_effect=fake_run
            ):
                record = smoke.reload_run(run)

            self.assertTrue(record["verified_override_source"])
            self.assertTrue(record["verified_manifest_version"])
            self.assertEqual(record["session"], "smoke-freebuff-test")
            self.assertTrue((run / "reload.json").is_file())
            self.assertEqual(len(calls), 2)
            env = calls[0][1]
            for key in (
                "HERDR_SOCKET_PATH",
                "HERDR_CLIENT_SOCKET_PATH",
                "HERDR_WORKSPACE_ID",
                "HERDR_TAB_ID",
                "HERDR_PANE_ID",
            ):
                self.assertNotIn(key, env)
            self.assertEqual(env["HERDR_ENV"], "1")
            self.assertEqual(env["HERDR_SESSION"], "smoke-freebuff-test")
            self.assertEqual(env["XDG_CONFIG_HOME"], metadata["isolated_config_home"])
            self.assertEqual(env["XDG_STATE_HOME"], metadata["isolated_state_home"])
            self.assertEqual(env["XDG_RUNTIME_DIR"], metadata["isolated_runtime_dir"])
            self.assertEqual(env["HERDR_CONFIG_PATH"], metadata["config_path"])

    def test_capture_records_versions_detection_ansi_and_pane_osc_fields(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            metadata = self.stage(root, run_dir=run)
            pane = "w9:p2"
            detection = b"thinking... \xe2\x96\xa0 Esc\n"

            def fake_run(argv, env, timeout=30.0):
                if argv[1:] == [
                    "agent",
                    "read",
                    pane,
                    "--source",
                    "detection",
                    "--format",
                    "text",
                ]:
                    return subprocess.CompletedProcess(argv, 0, detection, b"")
                if argv[1:] == [
                    "agent",
                    "read",
                    pane,
                    "--source",
                    "detection",
                    "--format",
                    "ansi",
                ]:
                    return subprocess.CompletedProcess(argv, 0, detection, b"")
                if argv[1:] == [
                    "agent",
                    "read",
                    pane,
                    "--source",
                    "visible",
                    "--format",
                    "ansi",
                ]:
                    return subprocess.CompletedProcess(
                        argv, 0, b"\x1b[31mthinking... \x1b[0m\n", b""
                    )
                if argv[1:] == ["agent", "explain", pane, "--json"]:
                    payload = {
                        "agent": "freebuff",
                        "state": "working",
                        "matched_rule": {
                            "id": "freebuff_working_status",
                            "state": "working",
                        },
                        "fallback_reason": None,
                        "visible_idle": False,
                        "visible_working": True,
                        "visible_blocker": False,
                        "screen_detection_skipped": False,
                        "skip_state_update": False,
                        "skipped_update_reason": None,
                        "warning": None,
                        "manifest_source": metadata["override_path"],
                        "manifest_version": metadata["manifest_version"],
                    }
                    return subprocess.CompletedProcess(
                        argv, 0, json.dumps(payload).encode(), b""
                    )
                if argv[1:] == ["pane", "get", pane]:
                    payload = {
                        "result": {
                            "pane": {
                                "terminal_title": "Freebuff: working",
                                "agent_status": "working",
                                "agent_session": {
                                    "kind": "id",
                                    "source": "herdr:freebuff",
                                    "value": "2026-12-15T22-56-52.492Z",
                                },
                                "scroll": {"viewport_rows": 41},
                            }
                        }
                    }
                    return subprocess.CompletedProcess(
                        argv, 0, json.dumps(payload).encode(), b""
                    )
                raise AssertionError(f"unexpected command: {argv}")

            with patch.object(smoke, "run_command_bytes", side_effect=fake_run):
                summary = smoke.capture_run(
                    run,
                    pane=pane,
                    label="working status",
                    expect_state="working",
                    expect_rule="freebuff_working_status",
                    note="untimed thinking status",
                )
                second = smoke.capture_run(run, pane=pane, label="second")

            self.assertEqual(summary["freebuff_cli_version"], "0.2.38")
            self.assertEqual(summary["manifest_version"], "2026.12.15.3")
            self.assertEqual(summary["state"], "working")
            self.assertEqual(summary["matched_rule"], "freebuff_working_status")
            self.assertTrue(summary["detection_ansi_byte_identical_to_text"])
            self.assertEqual(summary["detection_ansi_csi_count"], 0)
            self.assertEqual(summary["visible_ansi_csi_count"], 2)
            self.assertEqual(summary["terminal_title"], "Freebuff: working")
            self.assertEqual(
                summary["agent_session"]["value"], "2026-12-15T22-56-52.492Z"
            )
            self.assertEqual(summary["viewport_rows"], 41)
            evidence_dir = Path(summary["evidence_dir"])
            self.assertEqual(evidence_dir.name, "001-working-status")
            for filename in (
                "detection.txt",
                "detection.ansi",
                "visible.ansi",
                "explain.json",
                "pane.json",
                "summary.json",
            ):
                self.assertTrue((evidence_dir / filename).is_file(), filename)
            self.assertEqual(second["sequence"], 2)
            outcomes = json.loads((run / "outcomes.json").read_text(encoding="utf-8"))
            self.assertEqual(outcomes["freebuff_cli_version"], "0.2.38")
            self.assertEqual(outcomes["manifest_version"], "2026.12.15.3")
            self.assertEqual(len(outcomes["outcomes"]), 2)

    def test_capture_expectation_mismatch_saves_evidence_before_failing(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            metadata = self.stage(root, run_dir=run)
            pane = "w9:p2"

            def fake_run(argv, env, timeout=30.0):
                if argv[1] == "agent" and argv[2] == "read":
                    return subprocess.CompletedProcess(argv, 0, b"screen\n", b"")
                if argv[1] == "agent" and argv[2] == "explain":
                    payload = {
                        "agent": "freebuff",
                        "state": "idle",
                        "matched_rule": None,
                        "fallback_reason": "default_known_agent_idle_fallback",
                        "manifest_source": metadata["override_path"],
                        "manifest_version": metadata["manifest_version"],
                    }
                    return subprocess.CompletedProcess(
                        argv, 0, json.dumps(payload).encode(), b""
                    )
                if argv[1] == "pane" and argv[2] == "get":
                    return subprocess.CompletedProcess(
                        argv, 0, json.dumps({"result": {"pane": {}}}).encode(), b""
                    )
                raise AssertionError(f"unexpected command: {argv}")

            with patch.object(smoke, "run_command_bytes", side_effect=fake_run):
                with self.assertRaisesRegex(smoke.SmokeError, "expected state"):
                    smoke.capture_run(
                        run,
                        pane=pane,
                        label="idle",
                        expect_state="blocked",
                        expect_rule="none",
                    )
            self.assertTrue((run / "evidence" / "001-idle" / "summary.json").is_file())
            outcomes = json.loads((run / "outcomes.json").read_text(encoding="utf-8"))
            self.assertEqual(len(outcomes["outcomes"]), 1)

    def test_capture_rejects_wrong_manifest_source_before_writing_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            metadata = self.stage(root, run_dir=run)
            pane = "w9:p2"

            def fake_run(argv, env, timeout=30.0):
                if argv[1] == "agent" and argv[2] == "read":
                    return subprocess.CompletedProcess(argv, 0, b"screen\n", b"")
                if argv[1] == "agent" and argv[2] == "explain":
                    payload = {
                        "agent": "freebuff",
                        "state": "working",
                        "manifest_source": "bundled",
                        "manifest_version": metadata["manifest_version"],
                    }
                    return subprocess.CompletedProcess(
                        argv, 0, json.dumps(payload).encode(), b""
                    )
                if argv[1] == "pane" and argv[2] == "get":
                    return subprocess.CompletedProcess(
                        argv, 0, json.dumps({"result": {"pane": {}}}).encode(), b""
                    )
                raise AssertionError(f"unexpected command: {argv}")

            with patch.object(smoke, "run_command_bytes", side_effect=fake_run):
                with self.assertRaisesRegex(smoke.SmokeError, "does not match staged override"):
                    smoke.capture_run(run, pane=pane, label="working")
            self.assertFalse((run / "evidence").exists())


if __name__ == "__main__":
    unittest.main()
