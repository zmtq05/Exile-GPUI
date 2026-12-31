from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch
from urllib.request import Request

from bench_http import replay_requests
import bench_replay as replay
import build_mirror as mirror
import bench_workflow as workflow


class ReplayTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.previous = Path(tmp.name)
        self.prior = {}
        index = '{"economyLeagues":[{"name":"A & B","displayName":"리그"}]}'
        quote = '{"core":{"primary":"chaos"},"lines":[{"id":"orb","primaryValue":0}]}'
        with patch("time.time", return_value=42):
            for game in mirror.FETCH_TYPES:
                data = mirror.build_game(game, lambda url: index if url.endswith("/index-state") else quote)
                del data["leagues"]["A & B"]["Currency"]
                file = self.previous / f"{game}.json"
                mirror.write_mirror(file, data)
                self.prior[file] = file.read_bytes()

    def test_replays_missing_feeds_and_checks_both_timestamp_policies(self):
        for mode, stamp in [("refresh", 43), ("offline", 42)]:
            with self.subTest(mode=mode), redirect_stdout(StringIO()):
                replies, expected, now, feeds = replay.workload(self.previous, mode)
                kinds = sum(map(len, mirror.FETCH_TYPES.values()))
                self.assertEqual(len(feeds), kinds - 2)
                self.assertEqual(len(replies), kinds + 2)
                _, files = replay.trial(mirror, self.previous, mode == "offline", replies, expected, now)
                for raw in files.values():
                    data = json.loads(raw)
                    self.assertEqual(data["generated_at"], 43)
                    self.assertEqual(data["index_fetched_at"], stamp)
                    group = data["leagues"]["A & B"]
                    self.assertNotIn("Currency", group)
                    self.assertEqual({entry["fetched_at"] for entry in group.values()}, {stamp})
        self.assertEqual({path: path.read_bytes() for path in self.previous.iterdir()}, self.prior)

    def test_replays_only_the_first_four_leagues_and_handles_old_index_times(self):
        index = json.dumps({"economyLeagues": [
            {"name": str(i), "displayName": f"리그 {i}"} for i in range(5)
        ]})
        for path, raw in self.prior.items():
            old = json.loads(raw)
            old.pop("index_fetched_at")
            entries = old["leagues"]["A & B"]
            old["index_state"] = index
            entries["Retired"] = next(iter(entries.values()))
            old["leagues"] = {str(i): entries for i in range(5)}
            mirror.write_mirror(path, old)
        for mode in ("refresh", "offline"):
            with self.subTest(mode=mode), redirect_stdout(StringIO()):
                replies, expected, now, feeds = replay.workload(self.previous, mode)
                total = sum(map(len, mirror.FETCH_TYPES.values()))
                self.assertEqual(len(replies), 2 + 4 * total)
                self.assertEqual(len(feeds), 4 * (total - 2))
                _, files = replay.trial(mirror, self.previous, mode == "offline", replies, expected, now)
                for game, raw in files.items():
                    data = json.loads(raw)
                    self.assertEqual(list(data["leagues"]), ["0", "1", "2", "3"])
                    self.assertEqual(data["index_fetched_at"], 42 if mode == "offline" else 43)
                    for group in data["leagues"].values():
                        self.assertEqual(set(group), set(mirror.FETCH_TYPES[game]) - {"Currency"})

    def test_rejects_invalid_metadata_and_a_game_without_replayable_feeds(self):
        path = self.previous / "poe1.json"
        for override in (
            {"game": "poe2"}, {"format_version": True}, {"generated_at": -1},
            {"index_fetched_at": 1.5}, {"generated_at": 2**64 - 1},
        ):
            with self.subTest(override=override):
                mirror.write_mirror(path, json.loads(self.prior[path]) | override)
                with self.assertRaisesRegex(ValueError, "metadata|timestamp"):
                    replay.workload(self.previous, "refresh")
        old = json.loads(self.prior[path])
        old["leagues"]["retired"] = old["leagues"].pop("A & B")
        mirror.write_mirror(path, old)
        with self.assertRaisesRegex(ValueError, "poe1: empty snapshot"):
            replay.workload(self.previous, "validate")

    def test_replay_uses_the_same_strict_snapshot_reader_as_refresh(self):
        path = self.previous / "poe1.json"
        for raw, error in [(b'{"game":1,"game":2}', "중복 JSON"), (b'{"value":NaN}', "JSON 숫자")]:
            with self.subTest(raw=raw), self.assertRaisesRegex(ValueError, error):
                path.write_bytes(raw)
                replay.workload(self.previous, "refresh")

    def test_incomplete_work_and_stale_timestamps_fail_the_benchmark(self):
        with redirect_stdout(StringIO()):
            replies, expected, now, _ = replay.workload(self.previous, "refresh")
        with self.assertRaisesRegex(AssertionError, "skipped"):
            replay.trial(mirror, self.previous, False, replies | {"unused": None}, expected, now)
        with self.assertRaisesRegex(AssertionError, "timestamp"):
            replay.trial(mirror, self.previous, True, replies, expected, now)

    def test_trial_rejects_changed_http_settings(self):
        url = "https://poe.ninja/poe1/api/data/index-state"
        baseline = SimpleNamespace(urlopen=None, time=None)
        for agent, timeout in [("wrong", 15), ("Exile-GPUI/market-mirror", 14)]:
            request = Request(url, headers={"User-Agent": agent})
            baseline.main = lambda: baseline.urlopen(request, timeout=timeout)
            with (
                self.subTest(agent=agent, timeout=timeout),
                self.assertRaisesRegex(AssertionError, "unexpected HTTP settings"),
            ):
                replay.trial(baseline, self.previous, False, {url: b"{}"}, {}, 43)

    def test_replay_counts_utf8_bytes_and_consumes_each_reply_once(self):
        url = "https://poe.ninja/poe1/api/data/index-state"
        request = Request(url, headers={"User-Agent": "Exile-GPUI/market-mirror"})
        for body in ["리그", "리그".encode()]:
            with self.subTest(body=body), replay_requests({url: body}, False) as fetch:
                with fetch(request, timeout=15) as response:
                    self.assertEqual(response.status, 200)
                    self.assertEqual(response.headers["Content-Length"], "6")
                    self.assertEqual(response.read(), "리그".encode())
                with self.assertRaisesRegex(AssertionError, "repeated request"):
                    fetch(request, timeout=15)

    def test_warmups_do_not_count_and_each_pair_reverses_order(self):
        calls = []

        def trial(name, *args):
            calls.append(name)
            return len(calls) * 1_000_000, {"file": b"same"}

        output = StringIO()
        versions = [("first", "a"), ("second", "b")]
        with (
            patch.multiple(replay, WARMUPS=1, SAMPLES=2, REPEATS=2, trial=trial),
            redirect_stdout(output),
        ):
            replay.benchmark(self.previous, versions, "refresh", raw=True)
        order = ["".join(calls[i:i+4]) for i in range(0, len(calls), 4)]
        self.assertEqual(order, ["bbaa", "aabb", "bbaa"])
        self.assertIn("median=8.50 p95=11.50 range=5.50..11.50 ms", output.getvalue())
        rows = [json.loads(line) for line in output.getvalue().splitlines() if line.startswith("[")]
        self.assertEqual(rows, [[5.5, 11.5], [7.5, 9.5]])

    def test_even_whitespace_changes_between_runs_are_rejected(self):
        variants = [(1, {"file": b"{}"}), (1, {"file": b"{} "})]
        with (
            patch.object(replay, "trial", side_effect=variants),
            redirect_stdout(StringIO()),
            self.assertRaisesRegex(AssertionError, "bytes"),
        ):
            replay.benchmark(self.previous, [("current", mirror)], "offline", raw=False)

    def test_validation_measures_every_feed_and_omits_warmups(self):
        output = StringIO()
        warmups, samples, repeats = 1, 2, 2
        with (
            patch.multiple(replay, WARMUPS=warmups, SAMPLES=samples, REPEATS=repeats),
            patch.object(mirror, "check_overview", wraps=mirror.check_overview) as validate,
            redirect_stdout(output),
        ):
            replay.benchmark(self.previous, [("current", mirror)], "validate", raw=True)
        feeds = sum(len(kinds) - 1 for kinds in mirror.FETCH_TYPES.values())
        passes = 1 + (warmups + samples) * repeats
        self.assertEqual(validate.call_count, passes * feeds)
        self.assertIn("validate current n=2x2", output.getvalue())

    def test_workflow_check_matches_the_deployed_script(self):
        source = Path(__file__).resolve().parents[2] / ".github/workflows/market-mirror.yml"
        self.assertIn(f"python3 -B - < tools/market-mirror/{workflow.CHECK_SCRIPT}", source.read_text(encoding="utf-8"))

    def test_check_preserves_only_missing_snapshots_and_validates_both_games(self):
        root = self.previous
        dist = root / "dist"
        prev = root / "prev"
        dist.mkdir()
        prev.mkdir()
        fresh = self.prior[root / "poe1.json"]
        (dist / "poe1.json").write_bytes(fresh)
        (prev / "poe1.json").write_bytes(b"{}")
        script = Path(workflow.__file__).with_name(workflow.CHECK_SCRIPT)

        def check(game):
            env = dict(os.environ, GAME=game, PYTHONPATH=str(script.parent))
            return subprocess.run(
                [sys.executable, "-B", "-"], input=script.read_bytes(), cwd=root, env=env, capture_output=True,
            )

        check("poe1").check_returncode()
        self.assertEqual((dist / "poe1.json").read_bytes(), fresh)
        self.assertNotEqual(check("all").returncode, 0)
        (prev / "poe2.json").write_bytes(b'{"leagues":{}}')
        self.assertNotEqual(check("poe1").returncode, 0)
        self.assertEqual((dist / "poe2.json").read_bytes(), (prev / "poe2.json").read_bytes())

    @unittest.skipUnless(sys.platform.startswith("linux") and Path("/proc/self/status").exists(), "Linux wait4 RSS")
    def test_workflow_measures_fresh_processes_and_preserves_inputs(self):
        output = StringIO()
        modules = [("current", Path(mirror.__file__).resolve())]
        with patch.object(replay, "WARMUPS", 0), redirect_stdout(output):
            workflow.benchmark(self.previous, modules, raw=True, samples_per_side=1)
        report = output.getvalue()
        self.assertIn("unavailable=2", report)
        self.assertIn(f"unavailable={2 + sum(map(len, mirror.FETCH_TYPES.values()))}", report)
        runs = [json.loads(line) for line in report.splitlines() if line.startswith("[")]
        self.assertEqual(list(map(len, runs)), [1, 1])
        for (row,) in runs:
            self.assertAlmostEqual(row["build_ms"] + row["check_ms"], row["ms"])
            self.assertGreater(min(row.values()), 0)
            self.assertGreater(row["check_kib"], row["parent_kib"])
            self.assertGreaterEqual(row["rss_kib"], row["check_kib"])
        self.assertEqual({p: p.read_bytes() for p in self.previous.iterdir()}, self.prior)

    def test_workflow_rejects_wrong_failure_counts_and_changed_output_bytes(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "dist").mkdir()
        (root / "dist/poe1.json").write_bytes(b"{} ")
        step = {"messages": []}
        for failures, expected in [(1, "request failures"), (0, "output changed")]:
            with (
                self.subTest(failures=failures), patch.object(workflow, "run_step", return_value=step),
                self.assertRaisesRegex(AssertionError, expected),
            ):
                workflow.run_workflow(root, Path(mirror.__file__), 1, {"poe1.json": b"{}"}, failures)
