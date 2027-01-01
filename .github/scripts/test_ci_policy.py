import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys
import tempfile
import textwrap
import tomllib
import unittest
from unittest.mock import patch
import zipfile

import windows_tests
from ci_fixtures import copy_datapack_rules, init_repo
from ci_policy import check_results, classify, select

WORKFLOWS = Path(__file__).resolve().parents[1] / "workflows"
MAIN_PUSH_EXPR = "github.event_name == 'push' && github.ref == 'refs/heads/main'"


def pr_jobs(windows):
    return {
        "scripts": {"result": "success"},
        "changes": {"result": "success", "outputs": {
            "app": "true", "rust": "true", "extract": "false", "docs": "true", "formal": "true"}},
        "docs": {"result": "success"},
        "formal": {"result": "success"},
        "windows": {"result": windows},
        "ubuntu": {"result": "success"},
        "extract": {"result": "skipped"},
        "windows-release": {"result": "skipped"},
    }


def ci_jobs():
    ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
    parts = re.split(r"^  ([\w-]+):\s*$", ci.split("\njobs:\n", 1)[1], flags=re.M)
    return dict(zip(parts[1::2], parts[2::2], strict=True))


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


PLATFORM = WORKFLOWS.parents[1] / "crates/platform/src"


def rust_exports(source, children=()):
    """Collect public paths from rustfmt-formatted modules and their inherent impls."""
    names = set(re.findall(
        r"^pub\s+(?:(?:async |const |unsafe )*fn|struct|enum|type|const)\s+(\w+)",
        source, re.M,
    ))
    aliases = {}
    for path in re.findall(r"^pub use ([^;]+);", source, re.M):
        items = path.split("{", 1)[-1].rstrip("}").split(",")
        for item in filter(None, map(str.strip, items)):
            original, _, alias = item.split("::")[-1].partition(" as ")
            aliases[original] = alias or original
            names.add(alias or original)
    for code in (source, *children):
        for owner, body in re.findall(r"^impl (\w+) \{\n(.*?)^\}", code, re.M | re.S):
            owner = aliases.get(owner, owner)
            if owner in names:
                methods = re.findall(r"^    pub (?:const |unsafe |async )*(?:fn|const) (\w+)", body, re.M)
                names.update(f"{owner}::{method}" for method in methods)
    return names


WINDOWS_ONLY_PLATFORM_MODULES = {"console", "diag", "elevation", "process", "tray"}


def missing_platform_exports(src, stubs, lib=None):
    lib = (src / "lib.rs").read_text("utf8") if lib is None else lib
    windows = set(re.findall(r"^#\[cfg\(windows\)\]\s+pub mod (\w+);", lib, re.M))
    shared = re.findall(r"^#\[cfg\(not\(windows\)\)\]\s+(pub use unsupported::[^;]+;)", lib, re.M)
    exported = rust_exports("\n".join(shared))
    expected_shared = windows - WINDOWS_ONLY_PLATFORM_MODULES
    if not expected_shared:
        raise ValueError("No shared platform modules found in lib.rs")
    bodies = dict(re.findall(r"^pub mod (\w+) \{\n(.*?)^\}", stubs, re.M | re.S))
    missing = [f"lib::{module}" for module in sorted(expected_shared - exported)]
    for module in sorted(expected_shared & exported):
        path = src / f"{module}.rs"
        if not path.exists():
            path = src / module / "mod.rs"
        children = (p.read_text("utf8") for p in (src / module).glob("*.rs") if p != path)
        expected = rust_exports(path.read_text("utf8"), children)
        actual = rust_exports(textwrap.dedent(bodies.get(module, "")))
        missing.extend(f"{module}::{name}" for name in sorted(expected - actual))
    return missing


class PlatformExportsTest(unittest.TestCase):
    def test_missing_shared_module_reexport(self):
        lib = (PLATFORM / "lib.rs").read_text("utf8").replace(", send,", ",")
        stubs = (PLATFORM / "unsupported.rs").read_text("utf8")
        self.assertEqual(missing_platform_exports(PLATFORM, stubs, lib), ["lib::send"])

    def test_missing_aliased_method_and_grouped_export(self):
        stubs = (PLATFORM / "unsupported.rs").read_text("utf8")
        changed = stubs.replace("pub fn capture_with_timing(", "fn capture_with_timing(")
        changed = changed.replace("pub fn restore_if_sequence(", "fn restore_if_sequence(")
        self.assertEqual(missing_platform_exports(PLATFORM, changed),
                         ["capture::Capturer::capture_with_timing", "clipboard::restore_if_sequence"])

    def test_missing_function(self):
        stubs = (PLATFORM / "unsupported.rs").read_text("utf8")
        changed = stubs.replace("pub fn primary_button_down(", "fn primary_button_down(")
        self.assertEqual(missing_platform_exports(PLATFORM, changed),
                         ["mouse_pos::primary_button_down"])

    def test_platform_exports(self):
        stubs = (PLATFORM / "unsupported.rs").read_text("utf8")
        missing = missing_platform_exports(PLATFORM, stubs)
        self.assertFalse(missing, "Missing from unsupported.rs: " + ", ".join(missing))


class CiPolicyTest(unittest.TestCase):
    @unittest.skipUnless(shutil.which("pwsh"), "requires PowerShell 7")
    def test_local_runner_parameters(self):
        result = subprocess.run(
            ["pwsh", "-NoProfile", "-Command",
             "(Get-Command ./tools/verify-pr.ps1 -ErrorAction Stop).Parameters.Keys"],
            cwd=WORKFLOWS.parents[1], check=True, capture_output=True, text=True,
        )
        self.assertLessEqual({"SkipRust", "SkipFormal", "Fast"}, set(result.stdout.splitlines()))

    def test_pipeline_suites_run_in_required_ci_and_fast_local_checks(self):
        jobs = ci_jobs()
        scripts = jobs["scripts"].splitlines()
        local = (WORKFLOWS.parents[1] / "tools/verify-pr.ps1").read_text(encoding="utf-8")
        fast = local.split("if (!$SkipFormal", 1)[0]
        self.assertIn("    needs: changes", scripts)
        self.assertIn("        working-directory: .github/scripts", scripts)
        self.assertIn("          SUITES: ${{ needs.changes.outputs.python }}", scripts)
        self.assertIn('          python3 -m unittest "${suites[@]}"', scripts)
        self.assertIn("        if: needs.changes.outputs.market == 'true'", scripts)
        self.assertIn("        if: needs.changes.outputs.publish == 'true'", scripts)
        self.assertRegex(jobs["ci-ok"], r"(?m)^    needs: \[.*\bscripts\b")
        self.assertIn("    Invoke-Check { python -m unittest discover -s .github/scripts }", fast.splitlines())
        self.assertIn("      - run: python3 tools/test-pipelines.py", scripts)
        self.assertIn("    Invoke-Check { python tools/test-pipelines.py }", fast.splitlines())
        runner = str(WORKFLOWS.parents[1] / "tools/test-pipelines.py")
        with patch("builtins.print"), patch("subprocess.run") as run:
            run.return_value.returncode = 0
            runpy.run_path(runner, run_name="__main__")
        self.assertEqual([call.args[0] for call in run.call_args_list], [
            [sys.executable, "-m", "unittest", "discover", "-s", f"tools/{suite}"]
            for suite in ("essences", "map-mods", "extract", "datapack")
        ])
        with patch("builtins.print"), patch("subprocess.run") as run, self.assertRaises(SystemExit) as exit:
            run.return_value.returncode = 2
            runpy.run_path(runner, run_name="__main__")
        self.assertEqual(exit.exception.code, 2)
        run.assert_called_once()

    def test_core_checks_run_in_required_ubuntu_and_full_local_checks(self):
        ubuntu = ci_jobs()["ubuntu"].splitlines()
        local = (WORKFLOWS.parents[1] / "tools/verify-pr.ps1").read_text(encoding="utf-8")
        command = "bash tools/formal-traces/run.sh --check"
        self.assertIn(f"        run: {command}", ubuntu)
        self.assertIn("        run: python3 tools/datapack/check_core.py", ubuntu)
        rust = local.split("if (!$SkipRust -and !$Fast) {", 1)[1].split("\n    }", 1)[0]
        self.assertIn("Invoke-Check { python tools/datapack/check_core.py --pack-only }", rust)
        formal = local.split("if (!$SkipFormal -and !$Fast) {", 1)[1].split("\n    }", 1)[0]
        self.assertIn(f"if (!$SkipRust) {{\n            Invoke-Check {{ {command} }}", formal)

    def test_trace_replay_follows_core_models_and_inputs(self):
        for path in (
            b".agents/skills/log-campaign-map/spec/LogCampaignMap.tla",
            b".agents/skills/wheel-paste-acquire/spec/WheelPasteAcquire.cfg",
            b".github/scripts/formal_coverage.toml",
            b"tools/check-formal-models.sh",
            b"tools/formal-traces/run.sh",
            b"tools/formal-traces/trace_config.py",
            b"tools/formal-traces/log-campaign-map/MapLogTrace.tla",
            b"tools/formal-traces/log-campaign-map/test_replay_map_log.py",
            b"crates/core/tests/formal_traces.rs",
            b"crates/datapack-build/src/main.rs",
        ):
            with self.subTest(path=path):
                self.assertTrue(classify([path])["rust"])

    @unittest.skipUnless(shutil.which("pwsh"), "requires PowerShell 7")
    def test_release_package_matches_updater(self):
        root = WORKFLOWS.parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            script = "tools/release/package.ps1"
            for name in (script, "tools/release/app-version.ps1", "crates/app/Cargo.toml", "crates/core/src/datapack/meta.rs",
                         "LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_NOTICES.md",
                         "crates/app/assets/fonts/LICENSE.txt"):
                (work / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(root / name, work / name)
            manifest = work / "crates/app/Cargo.toml"
            version = tomllib.loads(manifest.read_text("utf8"))["package"]["version"]
            manifest.write_text(f'[dependencies.other]\nversion = "9.9.9"\n[package]\n  version = "{version}"\n', "utf8")
            workflow = (WORKFLOWS / "release.yml").read_text("utf8")
            resolve = workflow.split("      - name: Resolve version\n")[1].split("      - run:")[0]
            command = textwrap.dedent(resolve.split("run: |\n")[1])
            env = dict(os.environ, GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_OUTPUT="output")
            subprocess.run(["pwsh", "-NoProfile", "-Command", command], cwd=work, env=env, check=True)
            self.assertEqual((work / "output").read_text("utf8").strip(), f"version={version}")
            build = work / "target/release"
            build.mkdir(parents=True)
            (build / "exile-gpui.exe").write_bytes(b"app")
            (build / "exile_gpui.pdb").write_bytes(b"symbols")
            subprocess.run(["pwsh", "-NoProfile", "-File", script,
                            "-Version", version, "-Commit", "test"], cwd=work, check=True)
            out = work / "release"
            name = f"exile-gpui-{version}-windows-x64.zip"
            data = (out / name).read_bytes()
            self.assertEqual(json.loads((out / "app-manifest.json").read_bytes()), {
                "manifest_version": 1, "version": version, "file": name, "size": len(data),
                "sha256": hashlib.sha256(data).hexdigest(),
            })
            with zipfile.ZipFile(out / name) as archive:
                self.assertCountEqual(archive.namelist(), ["exile-gpui.exe", "LICENSE-MIT",
                                                          "LICENSE-APACHE", "THIRD_PARTY_NOTICES.md"])
                self.assertEqual(archive.read("exile-gpui.exe"), b"app")

    def test_datapack_schedule_uses_the_first_asset_from_the_same_league(self):
        workflow = (WORKFLOWS / "datapack.yml").read_text("utf8")
        due = workflow.split("      - name: 확인 주기\n")[1].split("      - name:")[0]
        script = textwrap.dedent(due.split("run: |\n")[1]).replace("${{ github.event_name }}", "schedule")
        for game, patch, older, recent, expected in [
            ("poe2", "1.0", "1.0.0.3", "1.0", "true"),
            ("poe2", "0.4.2.1", "0.4.2.0", "0.4.2.1", "false"),
            ("poe1", "3.029.1", "3.29.0", "3.029.1", "false"),
            ("poe1", "3.29.2", "3.28.1", "3.290.1", "false"),
        ]:
            with self.subTest(game=game, patch=patch), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                copy_datapack_rules(work)
                (work / "published").mkdir()
                (work / "published/manifest.json").write_text(json.dumps({"packs": [{"game": game, "patch": patch}]}))
                assets = [{"name": f"datapack-{game}-f2-{version}-12345678.zip", "created_at": date}
                          for version, date in [(recent, "2026-11-02T00:00:00Z"), (older, "2026-01-01T00:00:00Z")]]
                (work / "assets.json").write_text(json.dumps({"assets": assets}))
                env = dict(os.environ, REPO="test", GITHUB_OUTPUT="output", EARLY_DAYS="14", SCHEDULE="47 * * * *")
                command = 'gh() { cat assets.json; }\n' + script.replace("date -u +%s", "date -u -d 2026-11-03 +%s")
                result = subprocess.run(["bash", "-c", command], cwd=work, env=env, capture_output=True)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual((work / "output").read_text().strip(), f"due={expected}")

    def test_datapack_publish_routes(self):
        workflow = (WORKFLOWS / "datapack.yml").read_text("utf8")
        split = workflow.split("      - id: split\n")[1].split("\n  publish-auto:")[0]
        script = textwrap.dedent(split.split("run: |\n")[1]).replace("${{ github.run_id }}", "1")
        compare = workflow.split("      - name: 공개 팩과 비교\n")[1].split("      - uses:")[0]
        build = textwrap.dedent(compare.split("run: |\n")[1]).replace("${{ steps.pack.outputs.dir }}", "new")
        for schema, reused, patch, route in [
            ("false", "false", "0.4.2.1", "auto"),
            ("false", "true", "0.4.1.2", "auto"),
            ("false", "true", "0.04.1.2", "auto"),
            ("false", "true", "0.4", "review"),
            ("false", "true", "0.4.2.1", "review"),
            ("true", "false", "0.4.1.2", "hold"),
            ("true", "true", "0.4.2.1", "hold"),
        ]:
            with self.subTest(schema=schema, reused=reused, patch=patch), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)
                copy_datapack_rules(work)
                (work / "old").mkdir()
                (work / "new/game").mkdir(parents=True)
                (work / "new/game/data").touch()
                (work / "new.zip").touch()
                env = dict(os.environ, REPO="test", GITHUB_OUTPUT="output", GITHUB_STEP_SUMMARY="summary",
                           GAME="poe2", PATCH=patch, old="old", old_patch="0.4.1.1", PUBLISHING="true",
                           SCHEMA_CHANGED=schema, WIKI_REUSED=reused)
                result = subprocess.run(["bash", "-c", build], cwd=work, env=env, capture_output=True)
                self.assertEqual(result.returncode, 0, result.stderr)
                (work / "out").rename(work / "datapack-poe2")
                subprocess.run(["bash", "-c", "gh() { :; }\n" + script], cwd=work, check=True, env=env)
                output = (work / "output").read_text("utf8").splitlines()
                self.assertEqual(output, [f"{key}={json.dumps(['poe2'] if key == route else [])}"
                                          for key in ("auto", "review")] +
                                 ["held=" + ("datapack-poe2" if route == "hold" else "")])

    def test_schema_hold_alert_fails_with_recovery_steps(self):
        workflow = (WORKFLOWS / "datapack.yml").read_text("utf8")
        self.assertIn("held: ${{ steps.split.outputs.held }}", workflow)
        alert = workflow.split("\n  schema-hold-alert:\n")[1]
        self.assertIn("needs: decide", alert)
        self.assertIn("if: needs.decide.outputs.held != ''", alert)
        self.assertIn("HELD: ${{ needs.decide.outputs.held }}", alert)
        script = textwrap.dedent(alert.split("run: |\n")[1])
        result = subprocess.run(["bash", "-c", script], env=dict(os.environ, HELD="datapack-poe1"),
                                capture_output=True)
        self.assertEqual(result.returncode, 1)
        for message in (b"::error::", b"datapack-poe1", b"source.json"):
            self.assertIn(message, result.stdout)

    def test_pr_scope(self):
        for paths, expected in [
            (["README.md"], {"docs", "links"}),
            (["AGENTS.md"], {"docs", "links"}),
            ([".githooks/pre-commit"], {"python"}),
            ([".github/scripts/ci_policy.py"], {"python"}),
            (["tools/release/package.ps1"], {"python"}),
            (["tools/demo.ps1"], {"docs", "demo"}),
            (["tools/dummy-game.ps1"], {"docs", "demo"}),
            (["tools/dummy-game-path.ps1"], {"docs", "demo"}),
            (["tools/wine-tests.py", "tools/wine/gaps.toml"], set()),
            (["tools/release/publish-datapack.ps1"], {"publish"}),
            (["tools/release/datapack-patch.ps1"], {"publish"}),
            (["tools/datapack/refresh-pack.ps1"], {"publish", "rust"}),
            (["tools/market-mirror/build_mirror.py"], {"market"}),
            (["deny.toml"], {"license"}),
            (["tools/extract/src/config.ts"], {"extract"}),
            (["crates/app/src/main.rs"], {"app"}),
            (["crates/platform/tests/unit/log_reader.rs"], {"app"}),
            (["crates/app/src/tray.rs"], {"app", "formal"}),
            (["crates/core/src/names.rs"], {"rust", "app"}),
            (["crates/core/src/settings/hotkey.rs"], {"rust", "app"}),
            (["crates/core/src/timer.rs"], {"rust", "app", "formal"}),
            (["crates/core/src/stash_ninja/tab.rs"], {"rust", "app", "market"}),
            (["crates/core/src/stash_ninja/view.rs"], {"rust", "app"}),
            (["tools/datapack/build.toml"], {"rust"}),
            (["tools/datapack/check_core.py"], {"rust"}),
            (["tools/datapack/rune-rewards-poe2.txt"], {"rust", "app"}),
            ([".github/workflows/datapack.yml"], {"python", "publish"}),
            ([".agents/skills/gpui-test/SKILL.md"], {"docs", "links"}),
            ([".agents/skills/overlay-pipeline/SKILL.md"], {"docs", "links"}),
            ([".agents/skills/overlay-pipeline/spec/OverlayPipeline.cfg"], {"formal"}),
            (["docs/develop/build.md", "tools/demo.ps1", "tools/extract/package.json"],
             {"docs", "links", "demo", "extract"}),
        ]:
            with self.subTest(paths=paths):
                scope = classify([p.encode() for p in paths])
                self.assertEqual({k for k, v in scope.items() if k != "models" and v}, expected)

    def test_python_tests_follow_their_inputs(self):
        for path, suite in [
            (b"tools/release/app-version.ps1", "test_ci_policy"),
            (b"tools/release/package.ps1", "test_ci_policy"),
            (b"tools/verify-pr.ps1", "test_ci_policy"),
            (b"tools/test-pipelines.py", "test_ci_policy"),
            (b"crates/platform/src/clipboard/mod.rs", "test_ci_policy"),
            (b"crates/platform/src/unsupported.rs", "test_ci_policy"),
            (b".githooks/pre-commit", "test_check_privacy"),
            (b".github/scripts/ci_policy.py", "test_ci_policy"),
            (b".github/scripts/formal_coverage.py", "test_ci_policy test_formal_coverage"),
            (b".github/scripts/git_changes.py", "test_ci_policy test_formal_coverage"),
            (b".github/scripts/formal_coverage.toml", "test_ci_policy test_formal_coverage"),
            (b".github/scripts/test_formal_coverage.py", "test_formal_coverage"),
            (b".github/workflows/datapack.yml", "test_ci_policy test_datapack_download"),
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

    def test_every_ci_job_has_a_time_limit(self):
        jobs = ci_jobs()
        self.assertIn("ci-ok", jobs)
        for name, body in jobs.items():
            with self.subTest(job=name):
                self.assertRegex(body, r"(?m)^    timeout-minutes: [1-9]\d*$")

    def test_windows_matrix_keeps_workspace_checks(self):
        windows = ci_jobs()["windows"]
        self.assertIn("        suite: [checks, unit, app]", windows.splitlines())
        self.assertNotIn("continue-on-error", windows)
        self.assertIn("      - run: python .github/scripts/windows_tests.py ${{ matrix.suite }}", windows.splitlines())
        self.assertEqual(classify([b".github/scripts/windows_tests.py"]), classify(None))
        for suite, command in (
            ("unit", "cargo fmt --check"),
            ("checks", "cargo clippy --workspace --all-targets -- -D warnings"),
            ("checks", "cargo build --workspace --examples --profile test"),
            ("app", "cargo test --workspace --doc"),
        ):
            self.assertIn(f"if: matrix.suite == '{suite}'\n        run: {command}\n", windows)

    def test_windows_groups_cover_each_test_name_once_in_any_metadata_order(self):
        def package(name, *targets):
            return {"name": name, "targets": [{"kind": ["test"], "name": t} for t in targets]}

        app = package("exile-app", "ui", "logic", "new_app_test")
        app["targets"].extend({"kind": [kind], "name": kind} for kind in ("lib", "bin", "example"))
        packages = [
            package("exile-core", "core", "mutant_kills"),
            package("datapack-build", "datapack", "mutant_kills"),
            app,
            package("exile-platform", "capture"),
            package("new-crate", "another_test", "logic"),
        ]
        expected = {
            "checks": ["--bins", "--test", "core", "--test", "datapack", "--test", "mutant_kills"],
            "unit": ["--lib", "--test", "another_test", "--test", "capture"],
            "app": ["--test", "logic", "--test", "new_app_test", "--test", "ui"],
        }
        self.assertEqual(windows_tests.test_groups(packages), expected)
        self.assertEqual(windows_tests.test_groups(reversed(packages)), expected)
        with self.assertRaises(ValueError):
            windows_tests.test_groups([package("exile-core", "core"), package("exile-app", "logic")])
        with self.assertRaises(ValueError):
            windows_tests.test_groups([package("exile-platform", "ui")])

    def test_windows_runner_propagates_metadata_and_test_failures(self):
        packages = [{"name": "exile-app", "targets": [{"kind": ["test"], "name": "ui"}]}]
        with patch("windows_tests.subprocess.check_output") as metadata, patch("windows_tests.subprocess.run") as run:
            metadata.side_effect = subprocess.CalledProcessError(1, "cargo metadata")
            with self.assertRaises(subprocess.CalledProcessError):
                windows_tests.main("app")
            run.assert_not_called()
            metadata.side_effect = None
            metadata.return_value = json.dumps({"packages": packages})
            run.return_value.returncode = 7
            self.assertEqual(windows_tests.main("app"), 7)
            run.assert_called_once_with(["cargo", "test", "--workspace", "--test", "ui"])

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
                         {"log-campaign-map", "slot-persistence", "overlay-pipeline",
                          "verify-settings-persistence"})
        for path in (b"tools/check-formal-models.sh", b".github/scripts/formal_coverage.py",
                     b".github/scripts/formal_coverage.toml", b".github/scripts/git_changes.py",
                     b".agents/skills/unregistered/spec/New.tla"):
            with self.subTest(path=path):
                scope = classify([path])
                self.assertTrue(scope["formal"])
                self.assertEqual(scope["models"], "")
                self.assertTrue(scope["rust"])

    def test_shared_tlc_inputs_run_all_models_and_replay(self):
        for path in (b"tools/tlc/prepare.sh", b"tools/tlc/tla2tools.pin", b"tools/tlc/tlc.args"):
            with self.subTest(path=path):
                scope = classify([path, b".agents/skills/overlay-pipeline/spec/OverlayPipeline.cfg"])
                self.assertTrue(scope["formal"])
                self.assertEqual(scope["models"], "")
                self.assertTrue(scope["rust"])
                self.assertFalse(scope["app"])

    def test_changed_files(self):
        for paths, expected in [
            ([b"docs/develop/build.md"], (False, False, False)),
            ([b"guide/route.json"], (True, False, False)),
            ([b"guide-poe2/act-6.toml"], (True, True, False)),
            ([b"guide-poe2/act-5.toml"], (True, False, False)),
            ([b"crates/datapack-build/Cargo.toml"], (True, True, False)),
            ([b"crates/datapack-build/tests/fixtures/cargo_page.json"], (True, False, False)),
            ([b"tools/extract/src/tables.ts"], (False, False, True)),
            ([b"tools/extract/vendor/db.json"], (True, True, True)),
            ([b"crates/app/src/app.rs", b"docs/develop/build.md"], (False, True, False)),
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
            git = init_repo(root)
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

    def test_empty_diff_and_failed_diff_have_different_scopes(self):
        with patch("git_changes.subprocess.run") as git:
            git.return_value = subprocess.CompletedProcess([], 0, b"")
            self.assertEqual(select("pull_request", "base"), classify([]))
            git.return_value = subprocess.CompletedProcess([], 1, b"")
            self.assertEqual(select("pull_request", "base"), classify(None))

    def test_gate_enforces_selected_jobs(self):
        needs = pr_jobs(windows="success")
        self.assertEqual(check_results(needs, "false"), [])
        for job in ("changes", "scripts", "docs", "formal", "windows", "ubuntu"):
            self.assertTrue(check_results({k: v for k, v in needs.items() if k != job}, "false"))
            for result in ("failure", "cancelled", "skipped"):
                with self.subTest(job=job, result=result):
                    bad = needs | {job: needs[job] | {"result": result}}
                    self.assertTrue(check_results(bad, "false"))
        self.assertTrue(check_results(needs, "true"))
        self.assertTrue(check_results(needs | {"changes": {"result": "success"}}, "false"))
        self.assertTrue(check_results(needs | {"extra": {"result": "skipped"}}, "false"))

    def test_docs_pr_still_requires_docs(self):
        scope = dict.fromkeys(("app", "rust", "extract", "formal"), "false") | {"docs": "true"}
        needs = {job: {"result": "skipped"} for job in ("windows", "windows-release", "ubuntu", "extract")}
        needs["changes"] = {"result": "success", "outputs": scope}
        needs["scripts"] = {"result": "success"}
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
        needs = pr_jobs(windows="skipped")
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
        windows_save = f"${{{{ {MAIN_PUSH_EXPR} && matrix.suite == 'checks' }}}}"
        ci_text = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        self.assertEqual(
            rust_cache_save_ifs(ci_text),
            {"windows": [windows_save], "windows-release": [None], "ubuntu": [main_push_save]},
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
