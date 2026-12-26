"""Select PR jobs and verify the selected jobs actually passed."""

import json
import os
import re
import subprocess
import sys


# Files not used by Rust builds or tests. Keep extract/vendor, guide*, tools/replay
# and tools/datapack out of this list: Rust tests read them.
NO_RUST = re.compile(
    rb"\.md\Z|^docs/|^\.agents/|^LICENSE-|^\.github/workflows/(release|deny|claude-review)\.yml\Z"
    rb"|^\.github/dependabot\.yml\Z|^deny\.toml\Z|^tools/[^/]+\.ps1\Z"
    rb"|^tools/extract/(src/|package(-lock)?\.json\Z|tsconfig[^/]*\.json\Z)"
)
# datapack-build/Cargo.toml is checked by the app's invariant tests.
DATAPACK_ONLY = re.compile(
    rb"^crates/datapack-build/(src|tests)/(?!(?s:.*)\.rs\Z)|^tools/(datapack|replay)/"
    # 앱의 오리아나 경험치 경고 테스트가 6장 가이드를 읽는다.
    rb"|^guide/|^guide-poe2/(?!act-6\.toml\Z)"
    rb"|^tools/release/publish-datapack\.ps1\Z|^\.github/workflows/datapack\.yml\Z"
)


def classify(paths):
    rust = [path for path in paths if not NO_RUST.search(path)]
    return {
        "rust": bool(rust),
        "app": any(not DATAPACK_ONLY.match(path) for path in rust),
        "extract": any(
            path.startswith(b"tools/extract/") or path == b".github/workflows/ci.yml"
            for path in paths
        ),
    }


def select(event, base):
    if event == "pull_request" and base:
        diff = subprocess.run(
            ["git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD", "--"],
            stdout=subprocess.PIPE,
        )
        if diff.returncode == 0:
            return classify(diff.stdout.split(b"\0")[:-1])
    return {"rust": True, "app": True, "extract": True}


def job_results(needs, release):
    scope = needs.get("changes", {}).get("outputs", {})
    required = {
        "changes": "true",
        "docs": "true",
        "formal": "true",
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
            print(f"{name}={str(enabled).lower()}")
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
