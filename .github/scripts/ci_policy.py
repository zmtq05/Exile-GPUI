"""Select PR jobs and verify the selected jobs actually passed."""

import json
import os
import re
import subprocess
import sys

from formal_coverage import COVERAGE


# Rust tests read extract/vendor, guide*, tools/replay and tools/datapack.
NO_RUST = re.compile(
    rb"\.md\Z|^docs/|^\.agents/|^LICENSE-|^\.github/|^\.githooks/"
    rb"|^(deny\.toml|about\.toml|about\.hbs|paseo\.json|\.gitignore|\.rgignore)\Z"
    rb"|^tools/(tests/|wine/|owner-checks/|release/|market-mirror/|essences/|map-mods/|[^/]+\.(ps1|sh|py)\Z)"
    rb"|^tools/extract/(src/|schema/|package(-lock)?\.json\Z|tsconfig[^/]*\.json\Z)"
)
# datapack-build/Cargo.toml is checked by the app's invariant tests.
DATAPACK_ONLY = re.compile(
    rb"^crates/datapack-build/(src|tests)/(?!(?s:.*)\.rs\Z)|^tools/replay/"
    # Core embeds this reward list in the app.
    rb"|^tools/datapack/(?!rune-rewards-poe2\.txt\Z)"
    # 앱의 오리아나 경험치 경고 테스트가 6장 가이드를 읽는다.
    rb"|^guide/|^guide-poe2/(?!act-6\.toml\Z)"
)

# Inputs read by tools/check-docs.ps1 in addition to Markdown and local link targets.
DOC_INPUTS = {
    b"Cargo.toml", b"Cargo.lock", b"rust-toolchain.toml",
    b"tools/check-docs.ps1", b"tools/tests/check-docs.ps1",
    b"crates/app/src/tray.rs", b"crates/app/src/copy.rs",
    b"crates/app/src/ui/widgets/hold_confirm.rs", b"crates/core/src/names.rs",
    b"crates/platform/src/hook/dispatch.rs", b"crates/core/src/settings/mod.rs",
    b"crates/core/src/settings/hotkey.rs",
    b"crates/datapack-build/src/hints.rs", b"tools/datapack/hints/poe2/NOTICE-Exile-UI-hints.txt",
}


COVERAGE_INPUTS = {b".github/scripts/formal_coverage.py", b".github/scripts/formal_coverage.toml"}


def formal_models(paths):
    # Empty arguments run every model. Always validate new or removed specs.
    if b"tools/check-formal-models.sh" in paths or paths & COVERAGE_INPUTS:
        return True, ""
    models = {name for name, sources in COVERAGE.items() if any(p.encode() in paths for p in sources)}
    for path in paths:
        match = re.fullmatch(rb"\.agents/skills/([^/]+)/spec/[^/]+\.(tla|cfg)", path)
        if match:
            skill = match[1].decode(errors="replace")
            if skill not in COVERAGE:
                return True, ""
            models.add(skill)
    return bool(models), " ".join(sorted(models))


def python_tests(paths):
    suites = set()
    for path in paths:
        if path in COVERAGE_INPUTS:
            suites.update(("test_ci_policy", "test_formal_coverage"))
        elif path.startswith(b".github/scripts/"):
            module = path.split(b"/")[-1].removeprefix(b"test_")
            if module not in (b"check_privacy.py", b"ci_policy.py", b"codex_review_publisher.py",
                              b"formal_coverage.py", b"datapack_download.py"):
                return "discover"
            suites.add("test_" + module[:-3].decode())
        elif path.startswith(b".githooks/"):
            suites.add("test_check_privacy")
        elif path.startswith(b"crates/platform/src/") or path in (
            b".github/workflows/release.yml", b".github/workflows/ui-shots.yml",
            b"tools/release/package.ps1", b"tools/verify-pr.ps1",
        ):
            suites.add("test_ci_policy")
        elif path.startswith(b".github/workflows/codex-review-"):
            suites.add("test_codex_review_publisher")
        elif path == b".github/workflows/datapack.yml" or path.startswith(b"crates/app/assets/screen-checks/"):
            suites.add("test_datapack_download")
            if path == b".github/workflows/datapack.yml":
                suites.add("test_ci_policy")
    return " ".join(sorted(suites))


def classify(paths, deleted=False):
    if paths is None or b".github/workflows/ci.yml" in paths:
        checks = ("rust", "app", "extract", "docs", "links", "demo", "owner", "formal", "license", "publish", "market")
        return dict.fromkeys(checks, True) | {"models": "", "python": "discover"}

    paths = set(paths)
    rust = [path for path in paths if not NO_RUST.search(path)]
    links = deleted or bool(paths & DOC_INPUTS) or any(
        p.startswith(b"docs/") or p in (b"README.md", b"AGENTS.md", b"THIRD_PARTY_NOTICES.md")
        or re.fullmatch(rb"\.agents/skills/[^/]+/SKILL\.md", p)
        for p in paths
    )
    demo = bool(paths & {b"tools/demo.ps1", b"tools/tests/demo-reset.ps1"})
    owner = any(p.startswith(b"tools/owner-checks/") or p in (
        b"docs/owner-checks-todo.md", b"tools/owner-checks.ps1",
        b"tools/tests/owner-checks.ps1", b"tools/tests/owner-game.ps1",
    ) for p in paths)
    formal, models = formal_models(paths)
    replay = formal and (not models or any(
        source.startswith("crates/core/") for model in models.split() for source in COVERAGE[model]
    ))
    return {
        # Ubuntu builds core and datapack-build only. Windows tests the whole workspace.
        "rust": replay or any(not p.startswith((b"crates/app/", b"crates/platform/")) for p in rust),
        "app": any(not DATAPACK_ONLY.match(path) for path in rust),
        "extract": any(p.startswith(b"tools/extract/") for p in paths),
        "docs": links or demo or owner,
        "links": links,
        "demo": demo,
        "owner": owner,
        "formal": formal,
        "models": models,
        "license": bool(paths & {b"about.toml", b"deny.toml", b"tools/check-license-lists.py"}),
        "python": python_tests(paths),
        "publish": bool(paths & {b"tools/release/publish-datapack.ps1", b"tools/tests/publish-datapack.ps1",
                                 b".github/workflows/datapack.yml"}),
        "market": any(
            p.startswith(b"tools/market-mirror/")
            or p in (b".github/workflows/market-mirror.yml", b"crates/core/src/stash_ninja/tab.rs")
            for p in paths
        ),
    }


def select(event, base):
    if event == "pull_request" and base:
        diff = subprocess.run(
            ["git", "diff", "--no-renames", "--name-status", "-z", base, "HEAD", "--"],
            stdout=subprocess.PIPE,
        )
        if diff.returncode == 0:
            # Treat a rename as deletion + addition. Any deletion can break a local doc link.
            fields = diff.stdout.split(b"\0")[:-1]
            return classify(fields[1::2], deleted=b"D" in fields[::2])
    return classify(None)


def job_results(needs, release):
    scope = needs.get("changes", {}).get("outputs", {})
    required = {
        "changes": "true",
        "docs": scope.get("docs"),
        "formal": scope.get("formal"),
        "windows": scope.get("app"),
        "ubuntu": scope.get("rust"),
        "extract": scope.get("extract"),
        "windows-release": release,
    }
    results = []
    for job in sorted(required.keys() | needs.keys()):
        # A newly added prerequisite defaults to required.
        expected = {"true": "success", "false": "skipped"}.get(required.get(job, "true"))
        results.append((job, expected, needs.get(job, {}).get("result")))
    return results


def check_results(needs, release):
    return [
        f"{job}: expected {expected or 'a valid scope'}, got {actual}"
        for job, expected, actual in job_results(needs, release)
        if expected is None or actual != expected
    ]


def write_summary(path, results):
    lines = ["### CI evidence", ""]
    if head := os.getenv("PR_HEAD_SHA"):
        lines.append(f"- PR head: `{head}`")
        lines.append(f"- PR base: `{os.environ['BASE_SHA']}`")
    lines.extend([
        f"- Tested revision: `{os.environ['GITHUB_SHA']}`",
        f"- [Job logs]({os.environ['RUN_URL']})",
        "",
        "| Job | Expected | Result |",
        "| --- | --- | --- |",
    ])
    lines.extend(
        f"| {job} | {expected or 'invalid scope'} | {actual or 'missing'} |"
        for job, expected, actual in results
    )
    with open(path, "a", encoding="utf-8") as summary:
        summary.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    if sys.argv[1:] == ["select"]:
        for name, enabled in select(os.environ["GITHUB_EVENT_NAME"], os.getenv("BASE_SHA")).items():
            print(f"{name}={str(enabled).lower() if isinstance(enabled, bool) else enabled}")
    elif sys.argv[1:] == ["check"]:
        needs = json.loads(os.environ["NEEDS"])
        release = os.environ["RELEASE"]
        if path := os.getenv("GITHUB_STEP_SUMMARY"):
            write_summary(path, job_results(needs, release))
        errors = check_results(needs, release)
        for error in errors:
            print(error, file=sys.stderr)
        sys.exit(bool(errors))
    else:
        sys.exit("usage: ci_policy.py {select|check}")
