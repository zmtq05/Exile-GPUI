from pathlib import Path
import tempfile
import unittest

from formal_coverage import COVERAGE, find_drift, validate


class FormalCoverageTest(unittest.TestCase):
    def test_repo_coverage_is_valid(self):
        repo_root = Path(__file__).resolve().parents[2]
        self.assertEqual(validate(repo_root), [])

    def test_validate_catches_unregistered_skill_and_missing_file(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / ".agents/skills/demo-a/spec").mkdir(parents=True)
            (root / ".agents/skills/demo-a/spec/DemoA.tla").write_text("---- MODULE DemoA ----\n====")
            (root / ".agents/skills/demo-b/spec").mkdir(parents=True)
            (root / ".agents/skills/demo-b/spec/DemoB.tla").write_text("---- MODULE DemoB ----\n====")
            (root / "crates/core/src").mkdir(parents=True)
            (root / "crates/core/src/a.rs").write_text("")

            errors = validate(
                root,
                coverage={
                    "demo-a": ("crates/core/src/a.rs", "crates/core/src/missing.rs"),
                    "stale-skill": ("crates/core/src/a.rs",),
                },
            )
            joined = "\n".join(errors)
            self.assertIn("demo-b", joined)
            self.assertIn("stale-skill", joined)
            self.assertIn("crates/core/src/missing.rs", joined)

    def test_find_drift_reports_touched_skills_without_skill_update(self):
        drifted = find_drift(["crates/platform/src/send.rs"])
        self.assertEqual(drifted, [("clipboard-transactions", ["crates/platform/src/send.rs"])])

    def test_find_drift_clears_when_matching_skill_is_updated(self):
        drifted = find_drift([
            "crates/platform/src/send.rs",
            ".agents/skills/clipboard-transactions/SKILL.md",
        ])
        self.assertEqual(drifted, [])

    def test_find_drift_reports_multiple_skills_for_shared_file(self):
        drifted = find_drift(["crates/app/src/save_queue.rs"])
        skills = [skill for skill, _ in drifted]
        self.assertEqual(skills, ["slot-persistence", "verify-settings-persistence"])
        self.assertIn("slot-persistence", COVERAGE)

    def test_win32_hook_coverage_includes_wheel(self):
        drifted = find_drift(["crates/platform/src/hook/wheel.rs"])
        self.assertEqual(drifted, [("verify-win32-hook-capture", ["crates/platform/src/hook/wheel.rs"])])


if __name__ == "__main__":
    unittest.main()
