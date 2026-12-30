from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import bench_replay as replay
import build_mirror as mirror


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

    def test_incomplete_work_and_stale_timestamps_fail_the_benchmark(self):
        with redirect_stdout(StringIO()):
            replies, expected, now, _ = replay.workload(self.previous, "refresh")
        with self.assertRaisesRegex(AssertionError, "skipped"):
            replay.trial(mirror, self.previous, False, replies | {"unused": None}, expected, now)
        with self.assertRaisesRegex(AssertionError, "timestamp"):
            replay.trial(mirror, self.previous, True, replies, expected, now)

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
