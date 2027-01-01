import subprocess


def git_changes(base, *, cwd=None, stderr=None) -> list[tuple[bytes, bytes]] | None:
    diff = subprocess.run(
        ["git", "diff", "--no-renames", "--name-status", "-z", base, "HEAD", "--"],
        cwd=cwd, stdout=subprocess.PIPE, stderr=stderr,
    )
    if diff.returncode != 0:
        return None
    fields = iter(diff.stdout.split(b"\0")[:-1])
    return list(zip(fields, fields, strict=True))
