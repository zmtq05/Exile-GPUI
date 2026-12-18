import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from ci_policy import check_results, classify, select


class CiPolicyTest(unittest.TestCase):
    def test_changed_files(self):
        for paths, expected in [
            ([b"docs/usage.md"], (False, False, False)),
            ([b"guide/route.json"], (True, False, False)),
            ([b"crates/datapack-build/Cargo.toml"], (True, True, False)),
            ([b"crates/datapack-build/tests/fixtures/cargo_page.json"], (True, False, False)),
            ([b"tools/extract/src/tables.ts"], (False, False, True)),
            ([b"tools/extract/vendor/db.json"], (True, True, True)),
            ([b"crates/app/src/app.rs", b"docs/usage.md"], (True, True, False)),
            ([b"guide/x", b"crates/core/src/lib.rs"], (True, True, False)),
            ([b".github/workflows/ci.yml"], (True, True, True)),
            ([b"new-tool"], (True, True, False)),
        ]:
            with self.subTest(paths=paths):
                self.assertEqual(classify(paths), dict(zip(("rust", "app", "extract"), expected)))

    def test_datapack_build_code_selects_windows(self):
        for paths in [
            [b"crates/datapack-build/src/staging.rs"],
            [b"crates/datapack-build/tests/datapack/pack.rs"],
            [b"crates/datapack-build/tests/windows\ncase.rs"],
            [b"crates/datapack-build/src/wiki/mod.rs", b"guide/route.json"],
        ]:
            with self.subTest(paths=paths):
                self.assertEqual(classify(paths), {"rust": True, "app": True, "extract": False})
        for paths in [[b"tools/datapack/config.toml"], [b"tools/replay/run.json"], [b"guide-poe2/acts.json"]]:
            with self.subTest(paths=paths):
                self.assertEqual(classify(paths), {"rust": True, "app": False, "extract": False})

    def test_rename_from_app_to_docs_selects_windows(self):
        script = Path(__file__).resolve().with_name("ci_policy.py")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "user.name=CI", "-c", "user.email=ci@example.invalid", *args],
                    cwd=root, text=True,
                ).strip()

            git("init", "-q")
            (root / "app.rs").write_text("fixture")
            git("add", "app.rs")
            git("commit", "-qm", "base")
            base = git("rev-parse", "HEAD")
            (root / "docs").mkdir()
            git("mv", "app.rs", "docs/notes.md")
            git("commit", "-qm", "move")
            selected = subprocess.check_output(
                [sys.executable, script, "select"], cwd=root, text=True,
                env=os.environ | {"GITHUB_EVENT_NAME": "pull_request", "BASE_SHA": base},
            )
            self.assertEqual(set(selected.splitlines()), {"rust=true", "app=true", "extract=false"})

    def test_main_and_missing_base_run_all_checks(self):
        for event in ("push", "pull_request"):
            with self.subTest(event=event):
                self.assertEqual(select(event, None), {"rust": True, "app": True, "extract": True})

    def test_gate_enforces_selected_jobs(self):
        needs = {
            "changes": {"result": "success", "outputs": {"app": "true", "rust": "true", "extract": "false"}},
            "docs": {"result": "success"},
            "formal": {"result": "success"},
            "windows": {"result": "success"},
            "ubuntu": {"result": "success"},
            "extract": {"result": "skipped"},
            "windows-release": {"result": "skipped"},
        }
        self.assertEqual(check_results(needs, "false"), [])
        for job in ("changes", "docs", "formal", "windows", "ubuntu"):
            for result in ("failure", "cancelled", "skipped"):
                with self.subTest(job=job, result=result):
                    bad = needs | {job: needs[job] | {"result": result}}
                    self.assertTrue(check_results(bad, "false"))
        self.assertTrue(check_results(needs, "true"))
        self.assertTrue(check_results({k: v for k, v in needs.items() if k != "formal"}, "false"))
        self.assertTrue(check_results(needs | {"changes": {"result": "success"}}, "false"))
        self.assertTrue(check_results(needs | {"extra": {"result": "skipped"}}, "false"))

    def test_docs_pr_still_requires_docs(self):
        scope = dict.fromkeys(("app", "rust", "extract"), "false")
        needs = {job: {"result": "skipped"} for job in ("windows", "windows-release", "ubuntu", "extract")}
        needs["changes"] = {"result": "success", "outputs": scope}
        needs["docs"] = {"result": "success"}
        needs["formal"] = {"result": "success"}
        self.assertEqual(check_results(needs, "false"), [])
        needs["docs"]["result"] = "skipped"
        self.assertTrue(check_results(needs, "false"))

    def test_evidence_names_both_revisions_even_when_a_required_job_is_skipped(self):
        needs = {
            "changes": {"result": "success", "outputs": {"app": "true", "rust": "true", "extract": "false"}},
            "docs": {"result": "success"},
            "formal": {"result": "success"},
            "windows": {"result": "skipped"},
            "windows-release": {"result": "skipped"},
            "ubuntu": {"result": "success"},
            "extract": {"result": "skipped"},
        }
        script = Path(__file__).resolve().with_name("ci_policy.py")
        with tempfile.TemporaryDirectory() as temp:
            summary = Path(temp) / "summary.md"
            result = subprocess.run(
                [sys.executable, script, "check"],
                env=os.environ | {
                    "BASE_SHA": "b" * 40,
                    "PR_HEAD_SHA": "a" * 40,
                    "GITHUB_SHA": "c" * 40,
                    "GITHUB_STEP_SUMMARY": str(summary),
                    "NEEDS": json.dumps(needs),
                    "RELEASE": "false",
                    "RUN_URL": "https://github.com/example/app/actions/runs/1",
                },
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn("windows: expected success, got skipped", result.stderr)
            self.assertTrue(summary.is_file(), "CI did not record the execution evidence")
            report = summary.read_text(encoding="utf-8")
            self.assertIn(f"PR head: `{'a' * 40}`", report)
            self.assertIn(f"PR base: `{'b' * 40}`", report)
            self.assertIn(f"Tested revision: `{'c' * 40}`", report)
            self.assertIn("[Job logs](https://github.com/example/app/actions/runs/1)", report)
            self.assertIn("| windows | success | skipped |", report)
            self.assertIn("| extract | skipped | skipped |", report)
