"""Check staged additions or each incoming commit without printing matched text."""

import argparse
import re
import subprocess
import sys


# The dummy game and replay generator use Client 1 for synthetic events.
CLIENT = re.compile(rb"\[[A-Z]+ Client (?!1\])[0-9]+\]")
SESSION = re.compile(rb"""\bPOESESSID["']?\s*[:=]\s*["']?[a-z0-9_-]{16,}""", re.I)
GAME_LOG = re.compile(rb"(?:^|/)(?:KakaoClient[^/]*|Client)\.txt$", re.I)
HUNK = re.compile(rb"@@ -[0-9,]+ \+([0-9]+)")


def first_issue(base):
    if base:
        # Include intermediate commits even when a later commit removes the leak.
        command = ["log", "--format=", "--diff-merges=first-parent", f"{base}..HEAD"]
    else:
        command = ["diff", "--cached"]
    git = ["git", "-c", "core.quotePath=false", *command, "--no-renames",
           "--diff-filter=AMT", "--no-ext-diff", "--no-textconv", "--no-color"]

    # Binary files do not have patch hunks. Check their paths too.
    paths = subprocess.check_output([*git, "--name-only", "-z", "--"])
    if any(GAME_LOG.search(path) for path in paths.split(b"\0")):
        return "KakaoClient*.txt 또는 Client.txt를 커밋에서 제외하세요."

    patch = subprocess.check_output([
        *git, "--patch", "--unified=0", "--inter-hunk-context=0", "--no-prefix", "--",
    ])
    line_number = None
    for line in patch.split(b"\n"):
        if line.startswith(b"diff --git "):
            line_number = None
        elif line_number is None and line.startswith(b"+++ "):
            path = line[4:].rstrip(b"\t").decode("utf-8", "replace")
        elif match := HUNK.match(line):
            line_number = int(match[1])
        elif line_number is not None and line.startswith(b"+"):
            if CLIENT.search(line):
                return f"{path}:{line_number} 게임 로그 의심. 합성 데이터로 교체하세요."
            if SESSION.search(line):
                return f"{path}:{line_number} POESESSID 값을 제거하세요."
            line_number += 1
    return None


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    scope = parser.add_mutually_exclusive_group(required=True)
    scope.add_argument("--staged", action="store_true")
    scope.add_argument("--base")
    args = parser.parse_args()
    if args.base is not None and not re.fullmatch("[0-9a-f]{40}", args.base):
        parser.error("유효한 기준 커밋 SHA가 필요합니다.")
    if issue := first_issue(args.base):
        sys.exit(f"[privacy] {issue}")
