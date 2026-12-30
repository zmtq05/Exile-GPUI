"""Replay the pinned Linux benchmarks from docs/perf-baseline.md.

Select any of CACHE + SCHEMA, ESSENCES, MAPS and PREVIOUS in the environment.
Use DIRECT=1 for direct Node execution including routes. The default uses npm.
"""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
from statistics import median
import subprocess
import sys
import tempfile
import time


REPO = Path(__file__).resolve().parents[2]
REVISIONS = ("b2720be6", "72ec2e5c")
PATCHES = {"poe1": "3.30.0.9.2", "poe2": "1.0.1.2.2"}
SCHEMA_HASH = "6f25e6da3117e96baa476754546331263607fbd37a42a84478ca1733282c32eb"
INDEX_HASHES = {
    "poe1": "acba52398aed46282a643b6478a3d74cc82d52de31330ca78ee89dae3997a61e",
    "poe2": "54e351e41af084d7a425dd2566285ece5ff8f0ceed04c5207e1c4e489e69e59f",
}
SNAPSHOTS = {
    "poe1.json": "acedb6e32fa4c28f36ca785a8ffec01b7c5f93888cfdf2f1a0957f3519c294ad",
    "poe2.json": "4cda1639e87287476758c41b8e43e89e143b1b15776964321ed883f15444c4bd",
}
REPOE = {
    "ESSENCES": ("essences", "poe1.py", "d106df28700db65c33d74306033763ca93114d7d"),
    "MAPS": ("map-mods", "poe1_lines.py", "3d39e5ceb9d593976afd17cf5354f940990d082a"),
}
FIXTURES = {
    "essences": "crates/core/data/essences-poe1.txt",
    "map-mods": "crates/core/tests/fixtures/poe1-map-mod-lines.txt",
}
TREES = {
    ("poe1", "routes"): "c772a75941c8d712b91648aa2637bd9fe10c8c351d2195494f5998998dbd82c6",
    ("poe1", "tables"): "283644d998500834bb95bb23f7520785d3b6701f67fe5b25e9a8c3b4e50dba37",
    ("poe1", "assets"): "0d2dc1e0dcb5a914e158b1898e29ae89a5867b4a235a119ae3dee37fb60f7bde",
    ("poe2", "tables"): "d15b5a237fdee9b7f9dcf28f04738050e401678a28933af10d8610afdc1722f2",
    ("poe2", "assets"): "bd872cd5adf070a693fc7d023f0f50fbb9dfda012fc21b61830cec01244fac73",
}
CHECK = """
import json, sys
from pathlib import Path
from build_mirror import FETCH_TYPES, check_groups, check_size
count = 0
for game in FETCH_TYPES:
    path = Path(sys.argv[1]) / (game + ".json")
    check_size(game, path.stat().st_size)
    groups = json.loads(path.read_bytes())["leagues"]
    check_groups(game, groups)
    count += sum(map(len, groups.values()))
print(count)
"""


def digest(path):
    with path.open("rb") as raw:
        return hashlib.file_digest(raw, "sha256").hexdigest()


def patch_dir(game):
    return Path("" if game == "poe1" else game) / PATCHES[game]


def raw_dir(game):
    return Path("build") / ("" if game == "poe1" else game) / "raw" / PATCHES[game]


def check_digest(path, expected):
    if digest(path) != expected:
        raise ValueError(f"SHA-256 mismatch: {path}")


def select(inputs, direct, cold):
    jobs = []
    if ("CACHE" in inputs) != ("SCHEMA" in inputs) or (cold and "CACHE" not in inputs):
        raise ValueError("CACHE and SCHEMA are both required for extraction")
    if "CACHE" in inputs:
        check_digest(inputs["SCHEMA"], SCHEMA_HASH)
        for game in PATCHES:
            check_digest(inputs["CACHE"] / patch_dir(game) / "_.index.bin", INDEX_HASHES[game])
            jobs.extend((game, task) for task in ("tables", "assets"))
    for name, (folder, script, commit) in REPOE.items():
        if name in inputs:
            head = subprocess.check_output(["git", "-C", inputs[name], "rev-parse", "HEAD"], text=True)
            if head.strip() != commit:
                raise ValueError(f"{name} requires RePoE {commit}")
            jobs.append((folder, script))
    if "PREVIOUS" in inputs:
        for file, expected in SNAPSHOTS.items():
            check_digest(inputs["PREVIOUS"] / file, expected)
        jobs.append(("market-mirror", "check"))
    if "CACHE" in inputs and direct:
        jobs.append(("poe1", "routes"))
    if not jobs:
        raise ValueError("No input selected")
    return jobs


def prepare(base, inputs):
    for rev in REVISIONS:
        root = base / rev
        root.mkdir()
        with tempfile.TemporaryFile(dir=base) as archive:
            subprocess.run(
                ["git", "archive", rev, "tools/extract", "tools/essences", "tools/map-mods",
                 "tools/market-mirror", *FIXTURES.values()],
                cwd=REPO, stdout=archive, check=True,
            )
            archive.seek(0)
            subprocess.run(["tar", "-xf", "-"], stdin=archive, cwd=root, check=True)
        if "CACHE" in inputs:
            dest = root / "tools/extract"
            subprocess.run(["npm", "ci", "--prefix", dest, "--no-audit", "--no-fund"], check=True)
            shutil.copyfile(inputs["SCHEMA"], dest / "schema/schema.min.json")
            for game in PATCHES:
                part = patch_dir(game)
                shutil.copytree(inputs["CACHE"] / part, dest / ".cache" / part)


def measure(command, cwd, log, env=None):
    with log.open("wb") as out:
        start = time.monotonic_ns()
        proc = subprocess.Popen(command, cwd=cwd, env=env, stdout=out, stderr=subprocess.STDOUT)
        _, status, usage = os.wait4(proc.pid, 0)
        elapsed = (time.monotonic_ns() - start) / 1e6
        proc.returncode = os.waitstatus_to_exitcode(status)
    if proc.returncode:
        raise RuntimeError(f"{command[0]} exited with {proc.returncode}, see {log}")
    cpu = (usage.ru_utime + usage.ru_stime) * 1000
    return elapsed, cpu, usage.ru_maxrss


def extract(root, game, task, direct, log, source=None):
    env = None
    if source is not None:
        hook = Path(__file__).with_name("bench_cache.mjs").resolve().as_uri()
        env = dict(os.environ, GAME=game, PATCH=PATCHES[game], SOURCE=str(source))
    args = [] if task == "routes" else ["--game", game, "--patch", PATCHES[game]]
    if direct:
        cmd = ["node", "--import", "tsx"]
        if source is not None:
            cmd.extend(["--import", hook])
        return measure([*cmd, f"src/{task}.ts", *args], root / "tools/extract", log, env)
    if source is not None:
        env["NODE_OPTIONS"] = "--import " + hook
    return measure(["npm", "run", "--prefix", "tools/extract", task, "--", *args], root, log, env)


def output(game, task):
    if task == "routes":
        return Path("build/routes")
    return raw_dir(game) / ("icons" if task == "assets" else "tables")


def tree_hash(root):
    tree = hashlib.sha256()
    for path in sorted(p for p in root.rglob("*") if p.is_file()):
        tree.update(f"{path.relative_to(root)} {digest(path)}\n".encode())
    return tree.hexdigest()


def metadata(root, game):
    path = root / raw_dir(game) / "extract-meta.json"
    meta = json.loads(path.read_bytes())
    stamp = meta.pop("fetched_at")
    assert stamp.endswith("Z"), path
    expected = {
        "patch": PATCHES[game],
        "tool": "pathofexile-dat@16.0.1",
        "schema_sha256": SCHEMA_HASH,
        "index_sha256": INDEX_HASHES[game],
    }
    if game == "poe2":
        expected["game"] = game
    assert meta == expected, path
    return stamp


def warm_job(base, rev, game, task, inputs, direct, fetched):
    root = base / rev
    tools = root / "tools"
    log = base / "cli.log"
    if task == "check":
        row = measure([sys.executable, "-B", "-c", CHECK, inputs["PREVIOUS"]], tools / game, log)
        assert log.read_text().strip() == "68", log
    elif game in FIXTURES:
        dest = root / (task + ".txt")
        dest.write_bytes(b"FAIL")
        data = inputs["ESSENCES" if game == "essences" else "MAPS"]
        row = measure([sys.executable, "-B", tools / game / task, data, "--output", dest], "/tmp", log)
        check_digest(dest, digest(root / FIXTURES[game]))
    else:
        dest = root / output(game, task)
        dest.mkdir(parents=True, exist_ok=True)
        marker = dest / ".must-publish"
        marker.write_bytes(b"FAIL")
        row = extract(root, game, task, direct, log)
        assert "받는 중" not in log.read_text(), log
        assert not marker.exists() and tree_hash(dest) == TREES[game, task], dest
        if task == "tables":
            stamp = metadata(root, game)
            assert stamp != fetched.get((game, rev)), "stale table metadata"
            fetched[game, rev] = stamp
    return row


def combined(rows):
    return sum(r[0] for r in rows), sum(r[1] for r in rows), max(r[2] for r in rows)


def order(i):
    return REVISIONS if i % 2 else REVISIONS[::-1]


def stats(values):
    return median(values), sorted(values)[math.ceil(0.95 * len(values)) - 1], min(values), max(values)


def report(path, samples, totals=False):
    path.write_text(json.dumps({" ".join(k): rows for k, rows in samples.items()}))
    if totals:
        samples = samples.copy()
        for game in PATCHES:
            for rev in REVISIONS:
                pairs = zip(samples[game, "tables", rev], samples[game, "assets", rev], strict=True)
                samples[game, "tables + assets", rev] = [combined(pair) for pair in pairs]
    print(path, "wall ms, CPU ms, RSS KiB (median, p95, min, max)")
    for name, rows in sorted(samples.items()):
        print(name, [stats(v) for v in zip(*rows, strict=True)])
        if name[-1] == REVISIONS[1]:
            prior = samples[name[:-1] + (REVISIONS[0],)]
            print("lower", [sum(b[k] < a[k] for a, b in zip(prior, rows, strict=True)) for k in range(3)])


def warm(base, jobs, inputs, direct):
    samples, fetched = {}, {}
    for i in range(-2, 21):
        for game, task in jobs:
            for rev in order(i):
                row = warm_job(base, rev, game, task, inputs, direct, fetched)
                if i > 0:
                    samples.setdefault((game, task, rev), []).append(row)
        print(f"round={i} load={os.getloadavg()[0]:.2f}", flush=True)
    report(base / "samples.json", samples, totals="CACHE" in inputs)


def report_replays(base):
    # Pool the raw five-run means. Percentiles of the three summaries would
    # give a different result from the 60-sample baseline.
    groups = {
        f"{task} {side}": []
        for task in ("validate", "refresh", "offline")
        for side in ("baseline", "current")
    }
    for run in range(1, 4):
        log = base / f"market-{run}.log"
        lines = log.read_text().splitlines()
        for name, values in groups.items():
            indices = [i for i, line in enumerate(lines) if line.startswith(f"{name} n=20x5 ")]
            assert len(indices) == 1 and indices[0] + 1 < len(lines), (log, name)
            samples = json.loads(lines[indices[0] + 1])
            assert len(samples) == 20 and all(math.isfinite(x) and x > 0 for x in samples), (log, name)
            values.extend(samples)
    for name, values in groups.items():
        mid, p95, low, high = stats(values)
        print(f"{name} n={len(values)}x5 median={mid:.2f} p95={p95:.2f} range={low:.2f}..{high:.2f} ms")


def market(base, previous):
    before, after = (base / rev / "tools/market-mirror" for rev in REVISIONS)

    def replay(script, name):
        log = base / f"market-{name}.log"
        print(log, flush=True)
        with log.open("wb") as out:
            subprocess.run(
                [sys.executable, "-B", after / script, previous, "--baseline", before / "build_mirror.py", "--raw"],
                stdout=out, check=True,
            )
        return log

    for run in range(1, 4):
        replay("bench_replay.py", run)
    report_replays(base)
    workflow = replay("bench_workflow.py", "workflow")
    for line in workflow.read_text().splitlines():
        if not line.startswith("["):
            print(line)


def cold_job(base, tmp, rev, game, stages, direct, requests):
    origin = base / rev
    src = origin / "tools/extract"
    dst = tmp / "tools/extract"
    for part in ("src", "vendor", "schema"):
        shutil.copytree(src / part, dst / part)
    for name in ("package.json", "tsconfig.json", "package-lock.json"):
        shutil.copyfile(src / name, dst / name)
    (dst / "node_modules").symlink_to(src / "node_modules", target_is_directory=True)
    source = src / ".cache" / patch_dir(game)
    log = base / "cold.log"
    calls, urls = [], []
    for task in stages:
        calls.append(extract(tmp, game, task, direct, log, source))
        text = log.read_text()
        assert "다시 받는다" not in text, log
        urls.extend(line.removeprefix("받는 중: ") for line in text.splitlines() if line.startswith("받는 중: "))
    cache = dst / ".cache" / patch_dir(game)
    cached = [p for p in cache.rglob("*") if p.is_file()]
    tables, icons = (27, 15) if game == "poe1" else (30, 46)
    expected = (tables if stages[0] == "tables" else icons) if direct else tables + icons - 1
    assert len(set(urls)) == len(urls) == len(cached) == expected, (game, stages, urls)
    assert urls == requests.setdefault((game, stages), urls), "request order changed"
    for path in cached:
        check_digest(path, digest(source / path.relative_to(cache)))
    for action in stages:
        folder = output(game, action)
        assert tree_hash(tmp / folder) == tree_hash(origin / folder) == TREES[game, action], folder
    if "tables" in stages:
        metadata(tmp, game)
        metadata(origin, game)
    return combined(calls)


def cold(base, direct):
    jobs = [("tables",), ("assets",)] if direct else [("tables", "assets")]
    samples, requests = {}, {}
    for i in (range(10) if direct else range(-2, 13)):
        for game in PATCHES:
            for stages in jobs:
                for rev in order(i):
                    with tempfile.TemporaryDirectory(dir=base) as tmp:
                        row = cold_job(base, Path(tmp), rev, game, stages, direct, requests)
                    if i > 0:
                        samples.setdefault((game, *stages, rev), []).append(row)
        print(f"cold round={i} load={os.getloadavg()[0]:.2f}", flush=True)
    report(base / "cold.json", samples)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cold", action="store_true", help="also replay CDN requests with empty caches")
    args = parser.parse_args()
    if not sys.platform.startswith("linux"):
        parser.error("Linux is required for wait4 RSS in KiB")
    if not __debug__:
        parser.error("verification requires assertions")
    if os.getenv("DIRECT", "0") not in ("0", "1"):
        parser.error("DIRECT must be 0 (npm) or 1 (node)")
    direct = os.getenv("DIRECT") == "1"
    inputs = {k: Path(os.environ[k]).resolve() for k in ("CACHE", "SCHEMA", *REPOE, "PREVIOUS") if os.getenv(k)}
    try:
        jobs = select(inputs, direct, args.cold)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    base = Path(tempfile.mkdtemp(prefix="exile-bench-")).resolve()
    print(f"work={base}", flush=True)
    print("jobs", jobs, flush=True)
    print(f"Python {sys.version.split()[0]}, revisions {', '.join(REVISIONS)}", flush=True)
    if "CACHE" in inputs:
        node = subprocess.check_output(["node", "--version"], text=True).strip()
        npm = subprocess.check_output(["npm", "--version"], text=True).strip()
        print(f"Node {node}, npm {npm}, direct={direct}", flush=True)
    prepare(base, inputs)
    warm(base, jobs, inputs, direct)
    if "PREVIOUS" in inputs:
        market(base, inputs["PREVIOUS"])
    if args.cold:
        cold(base, direct)


if __name__ == "__main__":
    main()
