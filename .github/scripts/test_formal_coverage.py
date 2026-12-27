from pathlib import Path
import tempfile
import unittest

from formal_coverage import find_drift, validate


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

    def test_find_drift_tracks_each_skill_sharing_a_file(self):
        coverage = {"b": ("x",), "a": ("x",)}
        paths = ["x"]
        self.assertEqual(find_drift(paths, coverage), [("a", ["x"]), ("b", ["x"])])
        paths.append(".agents/skills/a/SKILL.md")
        self.assertEqual(find_drift(paths, coverage), [("b", ["x"])])
        paths.append(".agents/skills/b/SKILL.md")
        self.assertEqual(find_drift(paths, coverage), [])

    def test_win32_hook_coverage_includes_wheel(self):
        drifted = find_drift(["crates/platform/src/hook/wheel.rs"])
        self.assertEqual(drifted, [("verify-win32-hook-capture", ["crates/platform/src/hook/wheel.rs"])])

    def test_settings_coverage_tracks_input_and_live_edits(self):
        paths = [
            "crates/app/src/ui/settings_edit/focus.rs",
            "crates/app/src/ui/settings_window/finder.rs",
            "crates/app/src/ui/settings_window/finder_routes.rs",
            "crates/app/src/ui/settings_window/font_list.rs",
            "crates/app/src/ui/settings_window/home.rs",
            "crates/app/src/ui/settings_window/window_overrides.rs",
        ]
        self.assertEqual(dict(find_drift(paths)).get("verify-settings-persistence"), paths)


if __name__ == "__main__":
    unittest.main()
