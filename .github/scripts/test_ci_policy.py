import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

from ci_policy import check_results, classify, select

WORKFLOWS = Path(__file__).resolve().parents[1] / "workflows"
MAIN_PUSH_EXPR = "github.event_name == 'push' && github.ref == 'refs/heads/main'"


def rust_cache_save_ifs(text):
    """Return {job_id: [save_if_value_or_None, ...]} for jobs using Swatinem/rust-cache."""
    lines = text.splitlines()
    jobs = {}
    in_jobs = False
    job = None
    i = 0
    while i < len(lines):
        line = lines[i]
        if line == "jobs:":
            in_jobs = True
            i += 1
            continue
        if in_jobs and line and not line[0].isspace() and not line.startswith("#"):
            in_jobs = False
            job = None
        if in_jobs:
            m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
            if m:
                job = m.group(1)
            elif job and re.match(r"^\s+-\s+uses:\s+Swatinem/rust-cache@", line):
                step_indent = len(line) - len(line.lstrip())
                save_if = None
                j = i + 1
                while j < len(lines):
                    sub = lines[j]
                    stripped = sub.lstrip()
                    if stripped and not stripped.startswith("#"):
                        indent = len(sub) - len(stripped)
                        if indent <= step_indent:
                            break
                        sm = re.match(r"^\s+save-if:\s*(.+?)\s*$", sub)
                        if sm:
                            save_if = sm.group(1)
                    j += 1
                jobs.setdefault(job, []).append(save_if)
                i = j
                continue
        i += 1
    return jobs


def workflow_env(text):
    """Return active key-value pairs from the top-level workflow `env:` block."""
    env = {}
    in_env = False
    for line in text.splitlines():
        if line == "env:":
            in_env = True
            continue
        if in_env:
            if line and not line[0].isspace() and not line.startswith("#"):
                break
            m = re.match(r"^  ([A-Za-z0-9_]+):\s*(.+?)\s*$", line)
            if m:
                env[m.group(1)] = m.group(2)
    return env


class CiPolicyTest(unittest.TestCase):
    def test_pr_scope(self):
        for paths, expected in [
            (["README.md"], {"docs", "links"}),
            (["AGENTS.md"], {"docs", "links"}),
            ([".githooks/pre-commit"], {"python"}),
            ([".github/scripts/ci_policy.py"], {"python"}),
            (["tools/demo.ps1"], {"docs", "demo"}),
            (["tools/release/publish-datapack.ps1"], {"publish"}),
            (["tools/market-mirror/build_mirror.py"], {"market"}),
            (["deny.toml"], {"license"}),
            (["tools/extract/src/config.ts"], {"extract"}),
            (["crates/app/src/main.rs"], {"app"}),
            (["crates/platform/tests/unit/log_reader.rs"], {"app"}),
            (["crates/app/src/tray.rs"], {"app", "docs", "links", "formal"}),
            (["crates/core/src/names.rs"], {"rust", "app", "docs", "links"}),
            (["crates/core/src/settings/hotkey.rs"], {"rust", "app", "docs", "links"}),
            (["crates/core/src/timer.rs"], {"rust", "app", "formal"}),
            (["crates/core/src/stash_ninja/tab.rs"], {"rust", "app", "market"}),
            (["crates/core/src/stash_ninja/view.rs"], {"rust", "app"}),
            (["tools/datapack/build.toml"], {"rust"}),
            (["tools/datapack/rune-rewards-poe2.txt"], {"rust", "app"}),
            ([".github/workflows/datapack.yml"], {"python", "publish"}),
            ([".agents/skills/gpui-test/SKILL.md"], {"docs", "links"}),
            ([".agents/skills/overlay-pipeline/SKILL.md"], {"docs", "links"}),
            ([".agents/skills/overlay-pipeline/spec/OverlayPipeline.cfg"], {"formal"}),
            (["docs/usage.md", "tools/demo.ps1", "tools/extract/package.json"],
             {"docs", "links", "demo", "extract"}),
        ]:
            with self.subTest(paths=paths):
                scope = classify([p.encode() for p in paths])
                self.assertEqual({k for k, v in scope.items() if k != "models" and v}, expected)

    def test_python_tests_follow_their_inputs(self):
        for path, suite in [
            (b".githooks/pre-commit", "test_check_privacy"),
            (b".github/scripts/ci_policy.py", "test_ci_policy"),
            (b".github/scripts/formal_coverage.py", "test_ci_policy test_formal_coverage"),
            (b".github/scripts/formal_coverage.toml", "test_ci_policy test_formal_coverage"),
            (b".github/scripts/test_formal_coverage.py", "test_formal_coverage"),
            (b".github/workflows/datapack.yml", "test_datapack_download"),
            (b".github/scripts/new.py", "discover"),
        ]:
            self.assertEqual(classify([path])["python"], suite)
        scope = classify([b".github/scripts/check_privacy.py", b".github/workflows/ui-shots.yml"])
        self.assertEqual(set(scope["python"].split()), {"test_check_privacy", "test_ci_policy"})

    def test_workflow_passes_scope_to_jobs_and_gate(self):
        ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        for job, flag in (("windows", "app"), ("ubuntu", "rust"), ("docs", "docs"),
                          ("formal", "formal"), ("extract", "extract")):
            self.assertIn(f"  {job}:\n    needs: changes\n    if: needs.changes.outputs.{flag} == 'true'", ci)
        outputs = dict(re.findall(r"^      (\w+): \$\{\{ steps\.filter\.outputs\.(\w+) \}\}", ci, re.M))
        for field in re.findall(r"needs\.changes\.outputs\.(\w+)", ci):
            self.assertEqual(outputs.get(field), field)
        self.assertEqual(set(re.findall(r"steps\.filter\.outputs\.(\w+)", ci)), classify([]).keys())

    def test_ui_shots_pr_paths_exclude_unrelated_tests_and_datapack(self):
        workflow = (WORKFLOWS / "ui-shots.yml").read_text(encoding="utf-8")
        paths = workflow.split("  pull_request:", 1)[1].split("  push:", 1)[0]
        self.assertNotIn("'crates/**'", paths)
        for path in ("crates/app/src/**", "crates/core/src/**", "crates/platform/src/**",
                     "crates/app/tests/ui_shots.rs", "crates/app/tests/ui_shots/**",
                     "crates/core/tests/fixtures/**", "tools/datapack/rune-rewards-poe2.txt"):
            self.assertIn(path, paths)

    def test_formal_models_follow_all_covered_files_and_specs(self):
        scope = classify([b"crates/core/src/map_tracker.rs",
                          b".agents/skills/overlay-pipeline/spec/OverlayPipeline.tla"])
        self.assertEqual(set(scope["models"].split()),
                         {"log-campaign-map", "slot-persistence", "overlay-pipeline"})
        for path in (b"tools/check-formal-models.sh", b".github/scripts/formal_coverage.py",
                     b".github/scripts/formal_coverage.toml", b".agents/skills/unregistered/spec/New.tla"):
            with self.subTest(path=path):
                scope = classify([path])
                self.assertTrue(scope["formal"])
                self.assertEqual(scope["models"], "")

    def test_changed_files(self):
        for paths, expected in [
            ([b"docs/usage.md"], (False, False, False)),
            ([b"guide/route.json"], (True, False, False)),
            ([b"guide-poe2/act-6.toml"], (True, True, False)),
            ([b"guide-poe2/act-5.toml"], (True, False, False)),
            ([b"crates/datapack-build/Cargo.toml"], (True, True, False)),
            ([b"crates/datapack-build/tests/fixtures/cargo_page.json"], (True, False, False)),
            ([b"tools/extract/src/tables.ts"], (False, False, True)),
            ([b"tools/extract/vendor/db.json"], (True, True, True)),
            ([b"crates/app/src/app.rs", b"docs/usage.md"], (False, True, False)),
            ([b"guide/x", b"crates/core/src/lib.rs"], (True, True, False)),
            ([b".github/workflows/ci.yml"], (True, True, True)),
            ([b"new-tool"], (True, True, False)),
        ]:
            with self.subTest(paths=paths):
                scope = classify(paths)
                self.assertEqual((scope["rust"], scope["app"], scope["extract"]), expected)

    def test_datapack_build_code_selects_windows(self):
        for paths in [
            [b"crates/datapack-build/src/staging.rs"],
            [b"crates/datapack-build/tests/datapack/pack.rs"],
            [b"crates/datapack-build/tests/windows\ncase.rs"],
            [b"crates/datapack-build/src/wiki/mod.rs", b"guide/route.json"],
        ]:
            with self.subTest(paths=paths):
                scope = classify(paths)
                self.assertEqual((scope["rust"], scope["app"], scope["extract"]), (True, True, False))
        for paths in [[b"tools/datapack/config.toml"], [b"tools/replay/run.json"], [b"guide-poe2/acts.json"]]:
            with self.subTest(paths=paths):
                scope = classify(paths)
                self.assertEqual((scope["rust"], scope["app"], scope["extract"]), (True, False, False))

    def test_rename_selects_previous_path_and_checks_links(self):
        script = Path(__file__).resolve().with_name("ci_policy.py")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            def git(*args):
                return subprocess.check_output(
                    ["git", "-c", "user.name=CI", "-c", "user.email=ci@example.invalid",
                     "-c", "commit.gpgsign=false", *args],
                    cwd=root, text=True,
                ).strip()

            git("init", "-q")
            (root / "app.rs").write_text("fixture")
            git("add", "app.rs")
            git("commit", "-qm", "base")
            base = git("rev-parse", "HEAD")
            (root / "tools").mkdir()
            git("mv", "app.rs", "tools/run.ps1")
            git("commit", "-qm", "move")
            selected = subprocess.check_output(
                [sys.executable, script, "select"], cwd=root, text=True,
                env=os.environ | {"GITHUB_EVENT_NAME": "pull_request", "BASE_SHA": base},
            )
            self.assertEqual({line for line in selected.splitlines() if line.endswith("=true")},
                             {"rust=true", "app=true", "docs=true", "links=true"})

    def test_main_and_missing_base_run_all_checks(self):
        full = classify([b".github/workflows/ci.yml"])
        self.assertEqual(full.keys(), classify([]).keys())
        self.assertEqual(full["models"], "")
        self.assertEqual(full["python"], "discover")
        self.assertTrue(all(v for k, v in full.items() if k != "models"))
        for event in ("push", "pull_request"):
            self.assertEqual(select(event, None), full)

    def test_gate_enforces_selected_jobs(self):
        needs = {
            "changes": {"result": "success", "outputs": {
                "app": "true", "rust": "true", "extract": "false", "docs": "true", "formal": "true"}},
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
        scope = dict.fromkeys(("app", "rust", "extract", "formal"), "false") | {"docs": "true"}
        needs = {job: {"result": "skipped"} for job in ("windows", "windows-release", "ubuntu", "extract")}
        needs["changes"] = {"result": "success", "outputs": scope}
        needs["docs"] = {"result": "success"}
        needs["formal"] = {"result": "skipped"}
        self.assertEqual(check_results(needs, "false"), [])
        self.assertTrue(check_results(needs | {"formal": {"result": "success"}}, "false"))
        scope["docs"] = "false"
        needs["docs"]["result"] = "skipped"
        self.assertEqual(check_results(needs, "false"), [])
        scope["docs"] = "true"
        self.assertTrue(check_results(needs, "false"))

    def test_evidence_names_both_revisions_even_when_a_required_job_is_skipped(self):
        needs = {
            "changes": {"result": "success", "outputs": {
                "app": "true", "rust": "true", "extract": "false", "docs": "true", "formal": "true"}},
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

    def test_rust_cache_saves_only_on_main_push(self):
        main_push_save = f"${{{{ {MAIN_PUSH_EXPR} }}}}"
        ci_text = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        self.assertEqual(
            rust_cache_save_ifs(ci_text),
            {"windows": [main_push_save], "windows-release": [None], "ubuntu": [main_push_save]},
        )
        self.assertRegex(
            ci_text,
            rf"(?ms)^  windows-release:\n    if: {re.escape(MAIN_PUSH_EXPR)}\n",
        )

        ui_shots_text = (WORKFLOWS / "ui-shots.yml").read_text(encoding="utf-8")
        self.assertEqual(rust_cache_save_ifs(ui_shots_text), {"linux": [main_push_save]})

        release_text = (WORKFLOWS / "release.yml").read_text(encoding="utf-8")
        self.assertEqual(rust_cache_save_ifs(release_text), {"windows": ["false"]})
        ci_dev_debug = workflow_env(ci_text).get("CARGO_PROFILE_DEV_DEBUG")
        release_dev_debug = workflow_env(release_text).get("CARGO_PROFILE_DEV_DEBUG")
        self.assertTrue(ci_dev_debug)
        self.assertEqual(release_dev_debug, ci_dev_debug)

    def test_rust_cache_policy_rejects_missing_save_if(self):
        ci_text = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        without_save_if = re.sub(r"^\s+save-if:.*\n", "", ci_text, flags=re.MULTILINE)
        self.assertEqual(
            rust_cache_save_ifs(without_save_if),
            {"windows": [None], "windows-release": [None], "ubuntu": [None]},
        )
        duplicated = ci_text.replace(
            "      - uses: Swatinem/rust-cache@",
            "      - uses: Swatinem/rust-cache@deadbeef\n      - uses: Swatinem/rust-cache@",
            1,
        )
        self.assertEqual(rust_cache_save_ifs(duplicated)["windows"][0], None)
        commented_env = re.sub(
            r"^  (CARGO_PROFILE_DEV_DEBUG:.*)$", r"  # \1",
            (WORKFLOWS / "release.yml").read_text(encoding="utf-8"),
            flags=re.MULTILINE,
        )
        self.assertIsNone(workflow_env(commented_env).get("CARGO_PROFILE_DEV_DEBUG"))
