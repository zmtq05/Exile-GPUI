from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import bench_pipelines as bench


class PipelineBenchTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory(prefix="pipeline bench ")
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        self.enterContext(patch.object(os, "getloadavg", return_value=(0, 0, 0), create=True))

    def test_invalid_selection_fails_before_installing_or_running_anything(self):
        env = os.environ.copy()
        for name in ("CACHE", "SCHEMA", "ESSENCES", "MAPS", "PREVIOUS", "DIRECT"):
            env.pop(name, None)
        for args, options, message in (
            ([], {}, "No input selected"),
            ([], {"CACHE": "."}, "CACHE and SCHEMA"),
            ([], {"SCHEMA": "schema.json"}, "CACHE and SCHEMA"),
            (["--cold"], {"MAPS": "."}, "CACHE and SCHEMA"),
            ([], {"DIRECT": "yes"}, "DIRECT must be"),
            ([], {"PYTHONOPTIMIZE": "1"}, "verification requires assertions"),
        ):
            with self.subTest(options=options):
                result = subprocess.run(
                    [sys.executable, "-B", bench.__file__, *args],
                    env={**env, **options}, cwd=self.base, text=True, capture_output=True,
                )
                self.assertEqual(result.returncode, 2)
                self.assertIn(message, result.stderr)
                self.assertNotIn("work=", result.stdout)

    def test_rejects_changed_input_before_sampling(self):
        (self.base / "poe1.json").write_text("{}")
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            bench.select({"PREVIOUS": self.base}, direct=False, cold=False)
        with patch.object(subprocess, "check_output", return_value="wrong\n"):
            with self.assertRaisesRegex(ValueError, "MAPS requires RePoE"):
                bench.select({"MAPS": self.base}, direct=False, cold=False)

    def test_python_inputs_are_independent_of_node_and_the_snapshot(self):
        for name, (folder, script, commit) in bench.REPOE.items():
            with patch.object(subprocess, "check_output", return_value=commit + "\n"):
                jobs = bench.select({name: self.base}, direct=True, cold=False)
            self.assertEqual(jobs, [(folder, script)])

    def test_both_games_use_the_same_jobs_in_both_modes_except_routes(self):
        inputs = {"CACHE": self.base, "SCHEMA": self.base / "schema.json"}
        expected = [(game, task) for game in ("poe1", "poe2") for task in ("tables", "assets")]
        with patch.object(bench, "check_digest") as verify:
            self.assertEqual(bench.select(inputs, False, True), expected)
            self.assertEqual(verify.call_count, 3)
            self.assertEqual(bench.select(inputs, True, True), expected + [("poe1", "routes")])

    def test_warmups_are_discarded_and_revision_order_alternates(self):
        calls = []

        def sample(base, rev, *args):
            calls.append(rev)
            return len(calls), 1, 1

        with patch.object(bench, "warm_job", sample), redirect_stdout(StringIO()):
            bench.warm(self.base, [("market-mirror", "check")], {}, direct=False)
        old, new = bench.REVISIONS
        self.assertEqual(calls, [new, old, old, new] * 11 + [new, old])
        raw = json.loads((self.base / "samples.json").read_text())
        self.assertEqual([len(v) for v in raw.values()], [20, 20])
        self.assertEqual(raw[f"market-mirror check {old}"][0], [7, 1, 1])

    def test_totals_pair_times_and_peak_memory_before_taking_percentiles(self):
        samples = {}
        for game in bench.PATCHES:
            for rev in bench.REVISIONS:
                samples[game, "tables", rev] = [(i, 2, i + 10) for i in range(1, 21)]
                samples[game, "assets", rev] = [(21 - i, 3, 25) for i in range(1, 21)]
        stream = StringIO()
        with redirect_stdout(stream):
            bench.report(self.base / "samples.json", samples, totals=True)
        totals = [line for line in stream.getvalue().splitlines() if "tables + assets" in line]
        self.assertEqual(len(totals), 4)
        for row in totals:
            self.assertIn("[(21.0, 21, 21, 21), (5.0, 5, 5, 5), (25.0, 29, 25, 30)]", row)
        self.assertEqual(len(json.loads((self.base / "samples.json").read_text())), 8)

    def test_market_statistics_pool_sixty_samples_and_reject_a_partial_log(self):
        for run, first in enumerate((1, 21, 41), start=1):
            lines = []
            for mode in ("validate", "refresh", "offline"):
                for side in ("baseline", "current"):
                    lines.append(f"{mode} {side} n=20x5 median=...")
                    lines.append(json.dumps(list(range(first, first + 20))))
            path = self.base / f"market-{run}.log"
            path.write_text("\n".join(lines))
        stream = StringIO()
        with redirect_stdout(stream):
            bench.report_replays(self.base)
        self.assertEqual(stream.getvalue().count("median=30.50 p95=57.00 range=1.00..60.00 ms"), 6)
        path.write_text("\n".join(lines[:-1]))
        with self.assertRaises(AssertionError):
            bench.report_replays(self.base)

    def test_unpublished_outputs_and_stale_metadata_cannot_count_as_work(self):
        rev = bench.REVISIONS[0]
        root = self.base / rev
        game = "poe2"
        raw = root / bench.raw_dir(game)
        stamp = "2026-12-30T00:00:00.000Z"
        fetched = {}

        def publish(*args):
            dest = root / bench.output(game, "tables")
            (dest / ".must-publish").unlink()
            (dest / "example.json").write_text("[]")
            (raw / "extract-meta.json").write_text(json.dumps({
                "game": game, "patch": bench.PATCHES[game], "tool": "pathofexile-dat@16.0.1",
                "fetched_at": stamp, "schema_sha256": bench.SCHEMA_HASH,
                "index_sha256": bench.INDEX_HASHES[game],
            }))
            return 1, 1, 1

        def sample():
            return bench.warm_job(self.base, rev, game, "tables", {}, True, fetched)

        (self.base / "cli.log").write_text("")
        with patch.object(bench, "extract", return_value=(1, 1, 1)), self.assertRaises(AssertionError):
            sample()
        with patch.object(bench, "extract", publish):
            with self.assertRaises(AssertionError):
                sample()
            digest = bench.tree_hash(root / bench.output(game, "tables"))
            with patch.dict(bench.TREES, {(game, "tables"): digest}):
                self.assertEqual(sample(), (1, 1, 1))
                with self.assertRaisesRegex(AssertionError, "stale"):
                    sample()

    def test_failed_process_preserves_diagnostics_and_does_not_return_a_timing(self):
        if not hasattr(os, "wait4"):
            self.enterContext(patch.object(bench, "wait_for_usage", lambda proc: (proc.wait(), None)))
        log = self.base / "cli.log"
        with self.assertRaisesRegex(RuntimeError, "exited with 3"):
            bench.measure([sys.executable, "-c", "print('incomplete'); raise SystemExit(3)"], self.base, log)
        self.assertEqual(log.read_text().strip(), "incomplete")

    def test_cdn_replays_exact_local_bytes_once_and_rejects_unexpected_requests(self):
        (self.base / "a%40b@c.bin").write_bytes(bytes(range(256)))
        hook = Path(bench.__file__).with_name("bench_cache.mjs").as_uri()
        program = """
            import assert from "node:assert/strict";
            const url = process.argv[1];
            await assert.rejects(fetch(url.replace("Bundles2", "other")));
            await assert.rejects(fetch(url.replace(".bin", ".txt")));
            const response = await fetch(url);
            assert.equal(response.status, 200);
            assert.deepEqual([...new Uint8Array(await response.arrayBuffer())], [...Array(256).keys()]);
            await assert.rejects(fetch(url));
        """
        for game, host in [("poe1", "patch"), ("poe2", "patch-poe2")]:
            url = f"https://{host}.poecdn.com/1.2/Bundles2/a@b/c.bin"
            subprocess.run(
                ["node", "--import", hook, "--input-type=module", "-e", program, url],
                env=dict(os.environ, GAME=game, PATCH="1.2", SOURCE=str(self.base)), check=True,
            )

    def test_cold_replay_uses_a_new_directory_and_the_correct_stage_order(self):
        for direct, rounds, warmups in ((False, 12, 3), (True, 9, 1)):
            calls = []

            def replay(base, tmp, rev, game, stages, mode, requests):
                self.assertEqual(mode, direct)
                self.assertEqual(list(tmp.iterdir()), [])
                (tmp / "one-shot").touch()
                calls.append((tmp, stages))
                return 1, 2, 3

            with patch.object(bench, "cold_job", replay), redirect_stdout(StringIO()):
                bench.cold(self.base, direct)
            stages = {("tables",), ("assets",)} if direct else {("tables", "assets")}
            self.assertEqual({job for _, job in calls}, stages)
            self.assertEqual(len(calls), len(stages) * 4 * (rounds + warmups))
            self.assertFalse(any(path.exists() for path, _ in calls))
            raw = json.loads((self.base / "cold.json").read_text())
            self.assertEqual(len(raw), 4 * len(stages))
            self.assertTrue(all(len(rows) == rounds for rows in raw.values()))


if __name__ == "__main__":
    unittest.main()
