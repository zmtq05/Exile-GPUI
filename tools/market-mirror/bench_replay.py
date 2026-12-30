"""Replay the first four leagues of saved poe1.json and poe2.json without HTTP.

python3 tools/market-mirror/bench_replay.py <snapshot-dir> [--baseline <old-build_mirror.py>]
"""

import argparse
from contextlib import redirect_stdout
import importlib.util
from io import BytesIO, StringIO
import json
import math
from pathlib import Path
from statistics import median
import sys
from tempfile import TemporaryDirectory
import time
from types import SimpleNamespace
from unittest.mock import patch
from urllib.parse import urlencode
import urllib.request

import build_mirror


WARMUPS = 3
SAMPLES = 20
REPEATS = 5


def workload(previous, mode):
    snapshots = {}
    for game in build_mirror.FETCH_TYPES:
        with (previous / f"{game}.json").open("rb") as f:
            snapshot = json.loads(
                build_mirror.read_limited(f, game), object_pairs_hook=build_mirror.unique_fields,
                parse_constant=build_mirror.invalid_number,
            )
        if (
            not isinstance(snapshot, dict) or snapshot.get("game") != game
            or type(snapshot.get("format_version")) is not int or snapshot["format_version"] != 1
            or not build_mirror.valid_timestamp(snapshot.get("generated_at"))
            or not build_mirror.valid_timestamp(snapshot.get("index_fetched_at", snapshot["generated_at"]))
        ):
            raise ValueError(f"{game}: invalid snapshot metadata")
        build_mirror.check_groups(game, snapshot.get("leagues"))
        snapshots[game] = snapshot
    now = max(mirror["generated_at"] for mirror in snapshots.values()) + 1
    if not build_mirror.valid_timestamp(now):
        raise ValueError("replay timestamp out of range")
    expected = {}
    replies = {}
    feeds = []
    lines = 0
    for game, mirror in snapshots.items():
        base = f"https://poe.ninja/{game}/api"
        names = build_mirror.league_names(mirror.get("index_state"))
        replies[f"{base}/data/index-state"] = mirror["index_state"].encode()
        groups = {}
        for league in names[:4]:
            entries = mirror["leagues"].get(league, {})
            used = {}
            for kind in build_mirror.FETCH_TYPES[game]:
                query = urlencode({"league": league, "type": kind})
                entry = entries.get(kind)
                body = None
                if entry:
                    used[kind] = {
                        "fetched_at": now if mode == "refresh" else entry["fetched_at"], "body": entry["body"],
                    }
                    body = entry["body"].encode()
                    feeds.append((game, entry["body"]))
                    lines += len(json.loads(body)["lines"])
                replies[f"{base}/economy/exchange/current/overview?{query}"] = body
            if used:
                groups[league] = used
        if not groups:
            raise ValueError(f"{game}: empty snapshot in the first four leagues")
        index_time = mirror.get("index_fetched_at", mirror["generated_at"])
        expected[game] = {
            "game": game, "format_version": 1, "generated_at": now, "index_state": mirror["index_state"],
            "index_fetched_at": now if mode == "refresh" else index_time, "leagues": groups,
        }
    print(f"{mode} requests={0 if mode == 'validate' else len(replies)} feeds={len(feeds)} lines={lines}")
    return replies, expected, now, feeds


def trial(module, previous, offline, replies, expected, now):
    pending = replies.copy()

    def fetch(request, timeout):
        url = request.full_url
        if url not in pending:
            raise AssertionError(f"unexpected or repeated request {url}")
        body = pending.pop(url)
        if offline or body is None:
            raise OSError("missing reply")
        response = BytesIO(body)
        response.headers = {"Content-Length": str(len(body))}
        return response

    with TemporaryDirectory() as out:
        argv = ["build_mirror.py", "--previous", str(previous), "--out-dir", out]
        # Older revisions import urlopen at module scope.
        provider = module if hasattr(module, "urlopen") else urllib.request
        with (
            patch.object(provider, "urlopen", fetch),
            patch.object(module, "time", SimpleNamespace(time=lambda: now)),
            patch.object(sys, "argv", argv), redirect_stdout(StringIO()),
        ):
            start = time.perf_counter_ns()
            module.main()
            elapsed = time.perf_counter_ns() - start
        if pending:
            raise AssertionError(f"skipped {len(pending)} requests")
        if {path.name for path in Path(out).iterdir()} != {f"{game}.json" for game in expected}:
            raise AssertionError("unexpected output files")
        files = {game: (Path(out) / f"{game}.json").read_bytes() for game in expected}
        if any(json.loads(raw) != expected[game] for game, raw in files.items()):
            raise AssertionError("unexpected output or timestamp")
        return elapsed, files


def benchmark(previous, modules, mode, raw):
    replies, expected, now, feeds = workload(previous, mode)
    samples = {name: [] for name, _ in modules}
    reference = None
    for i in range(WARMUPS + SAMPLES):
        for name, module in (modules if i % 2 else reversed(modules)):
            elapsed = 0
            for _ in range(REPEATS):
                if mode == "validate":
                    start = time.perf_counter_ns()
                    for game, body in feeds:
                        module.check_overview(body, game)
                    elapsed += time.perf_counter_ns() - start
                else:
                    ns, files = trial(module, previous, mode == "offline", replies, expected, now)
                    if reference is None:
                        reference = files
                    if files != reference:
                        raise AssertionError("output bytes changed")
                    elapsed += ns
            if i >= WARMUPS:
                samples[name].append(elapsed / (1e6 * REPEATS))
    if reference:
        print(f"{mode} bytes={sum(map(len, reference.values()))}")
    for name, values in samples.items():
        p95 = sorted(values)[math.ceil(.95 * len(values)) - 1]
        print(f"{mode} {name} n={len(values)}x{REPEATS} median={median(values):.2f} p95={p95:.2f} "
              f"range={min(values):.2f}..{max(values):.2f} ms")
        if raw:
            print(json.dumps(values))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path)
    parser.add_argument("--baseline", type=Path, help="trusted build_mirror.py to import and compare")
    parser.add_argument("--raw", action="store_true")
    args = parser.parse_args()
    modules = [("current", build_mirror)]
    if args.baseline:
        spec = importlib.util.spec_from_file_location("baseline", args.baseline)
        if spec is None or spec.loader is None:
            parser.error("--baseline needs a Python source file")
        baseline = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(baseline)
        modules.insert(0, ("baseline", baseline))
    for mode in ("validate", "refresh", "offline"):
        benchmark(args.previous, modules, mode, args.raw)


if __name__ == "__main__":
    main()
