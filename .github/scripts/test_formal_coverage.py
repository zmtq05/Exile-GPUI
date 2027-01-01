from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from ci_fixtures import init_repo
from formal_coverage import changed_files_from_git, find_drift, validate


class FormalCoverageTest(unittest.TestCase):
    def test_repo_coverage_is_valid(self):
        repo_root = Path(__file__).resolve().parents[2]
        self.assertEqual(validate(repo_root), [])

    def test_model_inventory_matches_runner_inputs(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            skill = root / ".agents/skills/demo"
            spec = skill / "spec"
            spec.mkdir(parents=True)
            (root / "source").touch()
            coverage = {"demo": ("source",)}
            configs = {"demo": ("Demo.cfg", "DemoFlow.cfg")}
            for path in ("SKILL.md", "spec/Demo.tla", "spec/Demo.cfg", "spec/DemoFlow.cfg"):
                (skill / path).touch()
            self.assertEqual(validate(root, coverage, configs), [])
            self.assertIn("demo: list at least one .cfg in formal_coverage.toml",
                          validate(root, coverage, {}))
            self.assertIn("demo: duplicate config in formal_coverage.toml",
                          validate(root, coverage, {"demo": configs["demo"] * 2}))
            for path, message in (
                ("SKILL.md", "missing SKILL.md"),
                ("spec/Demo.tla", "expected one spec/*.tla"),
                ("spec/Demo.cfg", "missing primary config Demo.cfg"),
                ("spec/DemoFlow.cfg", "missing spec/DemoFlow.cfg"),
            ):
                with self.subTest(path=path):
                    (skill / path).unlink()
                    self.assertIn(message, "\n".join(validate(root, coverage, configs)))
                    (skill / path).touch()
            (spec / "Other.cfg").touch()
            self.assertIn("demo: spec/Other.cfg is missing from formal_coverage.toml",
                          validate(root, coverage, configs))
            (spec / "Other.tla").touch()
            self.assertIn("demo: expected one spec/*.tla, found 2", validate(root, coverage, configs))

    def test_orphan_config_is_not_skipped(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            spec = root / ".agents/skills/orphan/spec"
            spec.mkdir(parents=True)
            (spec / "Flow.cfg").touch()
            self.assertIn("orphan", "\n".join(validate(root, {}, {})))

    def test_worker_and_reload_sources_select_their_models(self):
        for source, skill in (
            ("crates/app/src/capture_worker.rs", "verify-win32-hook-capture"),
            ("crates/app/src/app/coordinator/prices.rs", "lab-and-notices"),
            ("crates/core/src/guide/sources.rs", "lab-and-notices"),
        ):
            with self.subTest(source=source):
                self.assertIn((skill, [source]), find_drift([source]))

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

    def test_removing_a_config_does_not_acknowledge_a_source_change(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)

            git = init_repo(root)
            config = root / ".agents/skills/demo/spec/Flow.cfg"
            config.parent.mkdir(parents=True)
            config.write_text("SPECIFICATION Spec")
            git("add", ".")
            git("commit", "-qm", "base")
            config.unlink()
            (root / "source.rs").write_text("fn changed() {}")
            git("add", "-A")
            git("commit", "-qm", "change source and remove chart config")
            paths = changed_files_from_git(root, "HEAD^")
            self.assertEqual(find_drift(paths, {"demo": ("source.rs",)}), [("demo", ["source.rs"])])

    def test_git_paths_keep_deleted_sources_and_embedded_whitespace(self):
        with patch("git_changes.subprocess.run") as git:
            git.return_value = subprocess.CompletedProcess(
                [], 0, b"D\0.agents/skills/demo/spec/Old.cfg\0D\0old\nfile.rs\0A\0new\tfile.rs\0"
            )
            self.assertEqual(changed_files_from_git(Path("."), "base"), ["old\nfile.rs", "new\tfile.rs"])
            git.return_value = subprocess.CompletedProcess([], 1, b"")
            self.assertIsNone(changed_files_from_git(Path("."), "base"))

    def test_win32_hook_coverage_includes_wheel(self):
        drifted = find_drift(["crates/platform/src/hook/wheel.rs"])
        self.assertEqual(drifted, [("verify-win32-hook-capture", ["crates/platform/src/hook/wheel.rs"])])

    def test_find_drift_only_accepts_the_matching_review_or_spec_files(self):
        source = "crates/platform/src/hook/wheel.rs"
        skill = "verify-win32-hook-capture"
        root = f".agents/skills/{skill}"
        for path in (
            f"{root}/spec/view.mjs",
            f"{root}/notes/SKILL.md",
            f"{root}/SKILL.md.bak",
            f"{root}/spec/archive/Win32HookCapture.tla",
            f"{root}/spec-old/Win32HookCapture.tla",
            f"{root}/spec/Win32HookCapture.cfg.bak",
            f"{root}-old/SKILL.md",
            ".agents/skills/verify-settings-persistence/spec/Settings.tla",
        ):
            with self.subTest(path=path):
                self.assertEqual(find_drift([source, path]), [(skill, [source])])

        for path in (
            f"{root}/SKILL.md",
            f"{root}/spec/Win32HookCapture.tla",
            f"{root}/spec/Win32HookCapture.cfg",
        ):
            with self.subTest(path=path):
                self.assertEqual(find_drift([source, path]), [])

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
