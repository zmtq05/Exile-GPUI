"""Replay the market-mirror build and validation in fresh Linux processes.

Usage: python3 bench_workflow.py <snapshot-dir> [--baseline <old-build_mirror.py>]
"""

import os
import sys
import time


def measure():
    # Start from a small -S parent. Linux can include the parent's resident
    # pages before exec in the child's ru_maxrss.
    with open("/proc/self/status") as info:
        resident = int(next(line for line in info if line.startswith("VmRSS:")).split()[1])
    command = [sys.executable, "-B", *sys.argv[2:]]
    start = time.monotonic_ns()
    pid = os.fork()
    if not pid:
        os.execv(command[0], command)
    _, status, usage = os.wait4(pid, 0)
    ms = (time.monotonic_ns() - start) / 1e6
    if os.waitstatus_to_exitcode(status):
        raise SystemExit("measured command failed")
    if usage.ru_maxrss <= resident + 1024:
        raise SystemExit("parent RSS may mask the measured process")
    print(ms, (usage.ru_utime + usage.ru_stime) * 1000, usage.ru_maxrss, resident)


def collect():
    from io import BytesIO
    import json
    from pathlib import Path
    from types import SimpleNamespace
    import build_mirror
    import urllib.request

    del sys.argv[1]
    pending, now, offline = json.loads(Path("scenario.json").read_bytes())

    def fetch(request, timeout):
        if request.get_header("User-agent") != "Exile-GPUI/market-mirror" or timeout != 15:
            raise AssertionError("unexpected HTTP settings")
        if request.full_url not in pending:
            raise AssertionError(f"unexpected or repeated request {request.full_url}")
        body = pending.pop(request.full_url)
        if offline or body is None:
            raise OSError("missing reply")
        response = BytesIO(body.encode())
        response.headers = {"Content-Length": str(len(response.getbuffer()))}
        response.status = 200
        return response

    urllib.request.urlopen = fetch
    if hasattr(build_mirror, "urlopen"):
        build_mirror.urlopen = fetch
    build_mirror.time = SimpleNamespace(time=lambda: now)
    sys.argv[0] = build_mirror.__file__
    if Path(build_mirror.__file__).resolve() != Path(os.environ["PYTHONPATH"]) / "build_mirror.py":
        raise AssertionError("wrong build_mirror.py")
    build_mirror.main()
    if pending:
        raise AssertionError(f"skipped {len(pending)} requests")


# Keep the validation command identical to .github/workflows/market-mirror.yml.
CHECK = """import json
import os
from pathlib import Path
from shutil import copyfile
from build_mirror import FETCH_TYPES, check_groups, check_size

for game in FETCH_TYPES:
    path = Path("dist") / f"{game}.json"
    previous = Path("prev") / path.name
    if not path.exists() and previous.exists():
        copyfile(previous, path)
    if os.environ["GAME"] in ("all", game) or path.exists():
        check_size(game, path.stat().st_size)
        check_groups(game, json.loads(path.read_bytes())["leagues"])
"""


def run_step(root, module, seed, command, stdin=None):
    import subprocess

    env = dict(os.environ, PYTHONPATH=str(module.parent), GAME="all", PYTHONHASHSEED=str(seed))
    args = [sys.executable, "-SB", "bench_workflow.py", "--measure", *command]
    length = stdin.stat().st_size if stdin else None
    if length == 0:
        raise AssertionError("empty validation code")
    with open(stdin or os.devnull, "rb") as source:
        result = subprocess.run(args, cwd=root, env=env, stdin=source, stdout=subprocess.PIPE, check=True)
        if stdin and source.tell() != length:
            raise AssertionError("validation code not consumed")
    *messages, stats = result.stdout.splitlines()
    ms, cpu, rss, parent = stats.split()
    return {
        "ms": float(ms), "cpu": float(cpu), "rss": int(rss),
        "messages": messages, "parent": int(parent),
    }


def run_workflow(root, module, seed, reference, failures):
    target = root / "dist"
    command = ["bench_workflow.py", "--collect", "--game", "all", "--previous", "prev", "--out-dir", "dist"]
    build = run_step(root, module, seed, command)
    messages = build["messages"]
    if len(messages) != failures or any(b"missing reply" not in msg for msg in messages):
        raise AssertionError("unexpected request failures")
    check = run_step(root, module, seed, ["-"], root / "check.py")
    files = {path.name: path.read_bytes() for path in target.iterdir()}
    if files != reference or check["messages"]:
        raise AssertionError("workflow output changed")
    for filename in reference:
        (target / filename).unlink()
    return {
        "ms": build["ms"] + check["ms"], "build_ms": build["ms"], "check_ms": check["ms"],
        "parent_kib": max(build["parent"], check["parent"]),
        "cpu_ms": build["cpu"] + check["cpu"],
        "rss_kib": max(build["rss"], check["rss"]), "check_kib": check["rss"],
    }


def benchmark(previous, modules, raw, samples_per_side=40):
    import json
    import math
    from pathlib import Path
    from statistics import median
    from tempfile import TemporaryDirectory
    from bench_replay import WARMUPS, build_mirror, trial, workload

    script = Path(__file__).read_bytes()
    samples = {}
    with TemporaryDirectory() as tmp:
        cases = {}
        for mode in ("refresh", "offline"):
            root = Path(tmp) / mode
            root.mkdir()
            (root / "dist").mkdir()
            replies, expected, now, _ = workload(previous, mode)
            (root / "prev").mkdir()
            for game in build_mirror.FETCH_TYPES:
                name = f"{game}.json"
                (root / "prev" / name).write_bytes((previous / name).read_bytes())
            (root / "bench_workflow.py").write_bytes(script)
            (root / "check.py").write_text(CHECK, encoding="utf-8")
            offline = mode == "offline"
            responses = {url: None if body is None else body.decode() for url, body in replies.items()}
            scenario = json.dumps([responses, now, offline], ensure_ascii=False)
            (root / "scenario.json").write_text(scenario, encoding="utf-8")
            _, files = trial(build_mirror, root / "prev", offline, replies, expected, now)
            reference = {f"{game}.json": content for game, content in files.items()}
            failures = len(replies) if offline else sum(value is None for value in replies.values())
            cases[mode] = root, reference, failures
            print(f"{mode} bytes={sum(map(len, files.values()))} unavailable={failures}")
        for i in range(1 - WARMUPS, samples_per_side + 1):
            for mode, (root, reference, failures) in cases.items():
                for name, module in (modules if i % 2 else reversed(modules)):
                    row = run_workflow(root, module, 31700 + i, reference, failures)
                    if i > 0:
                        samples.setdefault((mode, name), []).append(row)
    for (mode, name), rows in sorted(samples.items()):
        for field in rows[0]:
            values = [r[field] for r in rows]
            p95 = sorted(values)[math.ceil(0.95 * len(values)) - 1]
            print(f"{mode} {name} {field} n={len(rows)} median={median(values):.2f} "
                  f"p95={p95:.2f} range={min(values):.2f}..{max(values):.2f}")
        if raw:
            print(json.dumps(rows))


def main():
    import argparse
    from pathlib import Path

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path)
    parser.add_argument("--baseline", type=Path, help="trusted build_mirror.py to compare")
    parser.add_argument("--raw", action="store_true")
    args = parser.parse_args()
    if not sys.platform.startswith("linux") or not Path("/proc/self/status").exists():
        parser.error("workflow RSS measurement requires Linux")
    modules = [("current", Path(__file__).resolve().with_name("build_mirror.py"))]
    if args.baseline:
        baseline = args.baseline.resolve()
        if baseline.name != "build_mirror.py" or not baseline.is_file():
            parser.error("--baseline needs a build_mirror.py file")
        modules.insert(0, ("baseline", baseline))
    benchmark(args.previous, modules, args.raw)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--measure"]:
        measure()
    elif sys.argv[1:2] == ["--collect"]:
        collect()
    else:
        main()
