"""Build anonymous reports from synthetic bytes, then replay without the source files."""

from itertools import product
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import replay_map_log as replay
from test_map_log import CliTestCase, LOGIN, ROOT, TOWN, enter, generate, log, names_file

RUNNER = Path(__file__).with_name("replay_map_log.py").resolve()
EXIT = "NameOriginAfterTown"
THIRD = "NameOriginAfterThirdGeneration"
UNSEEDED = "FinishedUnseededInstanceNeverReopens"


class ReplayTest(CliTestCase):
    def replay(self, *args, ok=True, shell=False):
        self.input.unlink(missing_ok=True)
        self.names.unlink(missing_ok=True)
        command = (["bash", ROOT / "tools/formal-traces/run.sh", "--map-log"] if shell
                   else [sys.executable, RUNNER])
        jar = Path(os.environ.get("TLA2TOOLS", ROOT / "target/formal-checks/tla2tools.jar"))
        env = dict(os.environ, TLA2TOOLS=str(jar.resolve()))
        result = subprocess.run(
            [*command, self.output.name, *args], cwd=self.root, env=env,
            capture_output=True, timeout=90,
        )
        for secret in (b"private", "가짜".encode(), os.fsencode(self.root)):
            self.assertNotIn(secret, result.stdout + result.stderr)
        self.assertEqual(set(self.root.iterdir()), {self.output})
        if ok:
            self.assertEqual(result.returncode, 0, result.stderr)
            return json.loads(result.stdout)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        return result.stderr

    def mixed(self):
        self.names.write_bytes(names_file([
            ("MapA", "가짜 절벽", False), ("MapB", "가짜 점술", False),
            ("MapC", "가짜 해변", False), (TOWN, "가짜 마을", True),
        ]))
        a, b, c = generate("MapA", 71), generate("MapB", 72), generate("MapC", 73)
        na, nb, nc = enter("가짜 절벽"), enter("가짜 점술"), enter("가짜 해변")
        u = generate("MapU")
        return self.analyze(log(
            a, generate(TOWN, 1), enter("가짜 마을"), b, na, nb, LOGIN,
            a, LOGIN, b, nb, LOGIN,
            a, b, na, c, nb, nc, LOGIN,
            u, enter("가짜 이름"), LOGIN, generate("MapU", "42x"),
        ), "--names", self.names, "--finish-after", "21")

    def test_same_observations_different_assumptions(self):
        report = self.mixed()
        example = json.loads(RUNNER.with_name("synthetic-v1.json").read_bytes())
        self.assertEqual(json.dumps(report, sort_keys=True), json.dumps(example, sort_keys=True))
        result = self.replay(shell=True)
        self.assertEqual(json.loads(self.output.read_bytes()), report)
        self.assertEqual(result["order_match_count"], 4)
        self.assertEqual([r["rule"] for r in result["results"]], [EXIT, EXIT, THIRD, UNSEEDED])
        town, login, third, pair = result["results"]
        self.assertEqual(town["observed"]["events"], [1, 2, 4, 5])
        self.assertEqual(town["observed"]["departure"], "town")
        self.assertEqual(login["observed"]["departure"], "login")
        self.assertEqual(town["observed"]["renamed"], [True])
        self.assertEqual(town["observed"]["notice_events"], [5])
        self.assertEqual(town["hypotheses"][0]["origin_matches_pack"], [True])
        self.assertEqual(login["hypotheses"][0]["origin_matches_pack"], [False])
        self.assertEqual(login["observed"]["renamed"], [False])
        self.assertEqual(login["observed"]["name"], {"earlier": False, "current": True})
        for item, a, b in ((town, 1, 2), (login, 3, 4)):
            self.assertEqual({tuple(t["assumed"]["origin_runs"]): t["violated"]
                              for t in item["hypotheses"]}, {(a,): True, (b,): False})
        self.assertEqual(third["observed"]["events"], [13, 14, 15, 16, 17])
        self.assertEqual(third["observed"]["renamed"], [False, True])
        self.assertEqual(third["observed"]["notice_events"], [15, 17])
        self.assertEqual(third["hypotheses"][0]["origin_matches_pack"], [True, True])
        self.assertEqual({tuple(t["assumed"]["origin_runs"]): t["violated"]
                          for t in third["hypotheses"]},
                         {(5, 6): True, (5, 7): False, (6, 5): False, (6, 7): False})
        self.assertEqual(pair["observed"]["events"], [20, 23])
        self.assertEqual(pair["observed"]["last_run"], 8)
        branches = {t["assumed"]["finish_after"]: t for t in pair["hypotheses"]}
        self.assertEqual({n: t["violated"] for n, t in branches.items()},
                         {None: False, 20: True, 21: True, 23: False})
        self.assertEqual(branches[21]["active_run"], 9)
        self.assertEqual(branches[None]["active_run"], 8)
        self.assertIsNone(branches[23]["active_run"])
        self.assertEqual([n for n, t in branches.items() if t["checked_probe"]], [21])
        self.assertEqual(result["tlc_trials"], 12)

    def test_prefix_keeps_the_first_generation_until_a_notice_or_departure(self):
        self.names.write_bytes(names_file([
            ("MapA", "가짜 A", False), ("MapB", "가짜 B", False),
        ]))
        x, y, a, b = [generate("Map" + k, i) for i, k in enumerate("XYAB", 1)]
        na = enter("가짜 A")
        rows = (x, y, a, LOGIN, b, na, LOGIN,
                x, y, enter("가짜 X"), a, LOGIN, b, na, LOGIN,
                a, LOGIN, b, na)
        example = json.loads(RUNNER.with_name("synthetic-prefix-v1.json").read_bytes())
        # Probe the private Rust latch with a distinct name immediately after A.
        # These three synthetic branches never enter the report sent to TLC.
        probes = []
        for match in example["order_matches"]:
            start = match["events"][0]
            probe = self.analyze(log(*rows[:start], enter("가짜 확인")), "--names", self.names)
            self.assertEqual(probe["events"][:-1], example["events"][:start])
            probes.append(probe["events"][-1]["renamed"])
        self.assertEqual(probes, [False, True, True])
        data = self.analyze(log(*rows), "--names", self.names)
        self.assertEqual(json.dumps(data, sort_keys=True), json.dumps(example, sort_keys=True))
        self.assertFalse(data["events"][9]["renamed"])
        result = self.replay(shell=True)
        pending, consumed, empty = result["results"]
        self.assertEqual([h["violated"] for h in pending["hypotheses"]], [False, False])
        self.assertEqual(pending["restored"], {
            "armed_at": 1, "awaiting_before": 1, "awaiting_after_first": 1,
        })
        self.assertEqual(result["tlc_trials"], 6)
        self.assertEqual(result["isolated_trials"], 2)
        for case, run in ((pending, 3), (consumed, 7), (empty, 9)):
            first, current = case["hypotheses"]
            self.assertEqual(case["restored"]["awaiting_after_first"] == run,
                             probes[case["candidate"] - 1])
            self.assertEqual(first["assumed"]["origin_runs"], [run])
            self.assertEqual(first["origin_matches_pack"], [True])
            self.assertEqual(first["model_name_from"], run)
            self.assertEqual(case["observed"]["renamed"], [True])
            self.assertTrue(first["isolated_violated"])
            self.assertFalse(current["isolated_violated"])
            self.assertFalse(current["violated"])
            self.assertEqual(first["verdict_changed"], case is pending)
            self.assertFalse(current["verdict_changed"])
            if case is not pending:
                self.assertIsNone(case["restored"]["awaiting_before"])
                self.assertIsNone(case["restored"]["armed_at"])
                self.assertEqual(case["restored"]["awaiting_after_first"], run)
                self.assertTrue(first["violated"])
        self.assertEqual(self.replay("--candidate", "1")["results"], [pending])

    def test_prefix_isolated_comparison_matches_a_real_range_cut(self):
        x, y, a, b, c = [generate("Map" + k, i) for i, k in enumerate("XYABC", 1)]
        na, nb = enter("가짜 A"), enter("가짜 B")
        full = log(x, y, a, generate(TOWN, 7), b, na, LOGIN, x, y, a, b, na, c, nb)
        self.analyze(full)
        result = self.replay()
        town, third = result["results"]
        self.assertEqual(result["isolated_trials"], 6)
        self.assertEqual(town["observed"]["departure"], "town")
        self.assertEqual(town["restored"]["awaiting_before"], 1)
        self.assertEqual(third["restored"], {
            "armed_at": 8, "awaiting_before": 5, "awaiting_after_first": 5,
        })
        for item, start, end in [(town, "3", "6"), (third, "10", "14")]:
            self.analyze(full, "--from-line", start, "--to-line", end)
            cut, = self.replay()["results"]
            self.assertFalse(cut["prior_notice_pending"])
            for actual, isolated in zip(item["hypotheses"], cut["hypotheses"], strict=True):
                self.assertEqual(actual["isolated_violated"], isolated["violated"])
                self.assertEqual(actual["verdict_changed"],
                                 actual["violated"] != isolated["violated"])
        self.assertEqual([h["verdict_changed"] for h in town["hypotheses"]], [True, False])
        self.assertFalse(any(h["verdict_changed"] for h in third["hypotheses"]))
        self.assertEqual([h["assumed"]["origin_runs"] for h in third["hypotheses"]
                          if h["violated"]], [[7, 8]])

    def test_each_v1_reset_clears_the_latch_before_the_candidate(self):
        self.names.write_bytes(names_file([("MapX", "가짜 X", False)]))
        x, a, b = generate("MapX", 1), generate("MapA", 2), generate("MapB", 3)
        resets = [
            enter("가짜 X"), enter("  "), enter("가짜 다른 이름"), LOGIN,
            generate(TOWN, 1), generate("MapSideArea", 1), generate("G_Else", 1),
            generate("HideoutFixture", 1), generate("MapX", 1, 81),
        ]
        rows = [e for reset in resets for e in (x, reset, a, LOGIN, b, enter("가짜 A"), LOGIN)]
        report = self.analyze(log(*rows), "--names", self.names)
        boundaries = report["events"][1::7]
        self.assertEqual([e["renamed"] for e in boundaries[:3]], [False, False, True])
        self.assertIsNone(boundaries[1]["name_id"])
        self.assertEqual([e["zone"] for e in boundaries[4:]],
                         ["town", "side", "other", "hideout", "map"])
        self.assertFalse(boundaries[-1]["fresh"])
        result = self.replay()
        self.assertEqual(result["isolated_trials"], 0)
        self.assertEqual(len(result["results"]), len(resets))
        for item in result["results"]:
            self.assertEqual(item["restored"], {
                "armed_at": None, "awaiting_before": None,
                "awaiting_after_first": item["observed"]["first_run"],
            })
            self.assertEqual([t["violated"] for t in item["hypotheses"]], [True, False])

    def test_short_histories_against_immediate_rust_renames(self):
        self.names.write_bytes(names_file([("MapX", "가짜 X", False)]))
        actions = ("new", "revisit", LOGIN, generate(TOWN, 5), generate("MapSideArea", 6),
                   generate("HideoutFixture", 7), enter("가짜 X"), enter("  "), enter("가짜 Y"))
        a, b, na = generate("MapA", 8), generate("MapB", 9), enter("가짜 A")
        rows, probes, positions = [], [], []
        for length in range(4):
            for history in product(actions, repeat=length):
                seed = 1
                prefix = [generate("MapX", seed)]
                for action in history:
                    if action == "new":
                        seed += 1
                    prefix.append(generate("MapX", seed) if action in ("new", "revisit") else action)
                positions.append((len(rows) + len(prefix) + 1, len(probes) + len(prefix) + 1))
                rows.extend([*prefix, a, LOGIN, b, na, LOGIN])
                probes.extend([*prefix, a, enter("가짜 확인"), LOGIN, b, na, LOGIN])

        checks = self.analyze(log(*probes), "--names", self.names)["events"]
        self.analyze(log(*rows), "--names", self.names)
        self.input.unlink()
        self.names.unlink()
        result = replay.replay(self.output.read_bytes())
        candidates = {r["observed"]["events"][0]: r for r in result["results"] if r["rule"] == EXIT}
        accepted = 0
        for first_n, probe_index in positions:
            window = candidates[first_n]
            renamed = checks[probe_index]["renamed"]
            accepted += renamed
            self.assertEqual(window["restored"]["awaiting_before"] is None, renamed)
            delayed, current = window["hypotheses"]
            self.assertTrue(delayed["isolated_violated"])
            self.assertEqual(delayed["violated"], renamed)
            self.assertEqual(delayed["verdict_changed"], not renamed)
            self.assertFalse(current["violated"] or current["isolated_violated"])
        self.assertEqual((len(positions), accepted), (820, 728))

    def test_reentry_consumes_an_older_latch_without_moving_the_probe(self):
        x, u = generate("MapX", 4), generate("MapU")
        self.analyze(log(x, u, u, u, LOGIN, u), "--finish-after", "3")
        result = self.replay()
        first, second, third = result["results"]
        self.assertEqual(first["restored"]["awaiting_after_first"], 1)
        self.assertEqual(second["restored"], {
            "armed_at": 1, "awaiting_before": 1, "awaiting_after_first": None,
        })
        self.assertIsNone(third["restored"]["awaiting_before"])
        self.assertIsNone(third["restored"]["awaiting_after_first"])
        self.assertEqual(result["isolated_trials"], 0)
        checked, = [h for item in result["results"] for h in item["hypotheses"]
                    if h["checked_probe"]]
        self.assertIn(checked, second["hypotheses"])
        self.assertEqual(checked["assumed"]["finish_after"], 3)
        self.assertEqual(checked["active_run"], 3)
        self.assertTrue(checked["violated"])

    def test_invalid_rename_before_a_selected_window_is_rejected(self):
        x, y, a, b = [generate("Map" + k, i) for i, k in enumerate("XYAB", 1)]
        report = self.analyze(log(x, y, enter("가짜 X"), a, LOGIN, b, enter("가짜 A")))
        self.assertFalse(report["events"][2]["renamed"])
        report["events"][2]["renamed"] = True
        self.output.write_text(json.dumps(report))
        self.assertIn(b"rename at event 3", self.replay("--candidate", "1", ok=False))

    def test_tlc_rejects_a_lost_owner_or_missing_boundary(self):
        x, y, a, b = [generate("Map" + k, i) for i, k in enumerate("XYAB", 1)]
        self.analyze(log(x, y, a, LOGIN, b, enter("가짜 A")))
        self.input.unlink()
        _, windows = replay.read_report(self.output.read_bytes())
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            replay.setup(work)
            path = work / "MapLogTrace.tla"
            spec = path.read_text()
            for original, mutation, reason in [
                ("!.awaiting = Owner(prior)", "!.awaiting = 0", "LatchRestored violated"),
                ("THEN 1 ELSE -r", "THEN 1 ELSE r", "LatchRestored violated"),
                ("{W.awaitingRun, 0}", "{0}", "did not complete exactly"),
                ("{W.awaitingRun, 0}", "{W.awaitingRun}", "did not complete exactly"),
            ]:
                with self.subTest(mutation=mutation):
                    self.assertEqual(spec.count(original), 1)
                    path.write_text(spec.replace(original, mutation))
                    with self.assertRaisesRegex(replay.Invalid, reason):
                        replay.run_tlc(work, windows)

    def test_no_probe_and_repeated_unseeded_anchor(self):
        u = generate("MapU")
        self.analyze(log(u, u, LOGIN, u))
        result = self.replay("--candidate", "2", "--finish-after", "3")
        item, = result["results"]
        self.assertEqual(item["candidate"], 2)
        self.assertEqual(item["observed"]["events"], [2, 4])
        self.assertFalse(item["observed"]["first_fresh"])
        self.assertEqual({t["assumed"]["finish_after"]: t["violated"]
                          for t in item["hypotheses"]},
                         {None: False, 2: True, 3: True, 4: False})
        self.assertFalse(any(t["checked_probe"] for t in item["hypotheses"]))

    def test_same_seed_control_uses_the_actual_probe_position(self):
        demo = (ROOT / "tools/replay/poe2-maps.txt").read_bytes()
        self.analyze(demo, "--finish-after", "4")
        result = self.replay()
        self.assertEqual(result["order_match_count"], 0)
        control, = result["results"]
        self.assertIsNone(control["candidate"])
        self.assertEqual(control["rule"], "FinishedSeededMapNeverReopens")
        self.assertEqual(control["observed"]["events"], [3, 7])
        self.assertFalse(any(t["violated"] for t in control["hypotheses"]))
        probe, = [t for t in control["hypotheses"] if t["checked_probe"]]
        self.assertEqual(probe["assumed"]["finish_after"], 4)
        self.assertIsNone(probe["active_run"])

    def test_tlc_rejects_changed_name_and_counterfactual_run(self):
        report = self.mixed()
        report["events"][4]["renamed"] = False
        self.output.write_text(json.dumps(report))
        self.assertIn(b"TLC deadlock at candidate 1, event 5", self.replay(ok=False))
        report["events"][4]["renamed"] = True
        report["finish_probe"]["next_map"]["run"] = 8
        self.output.write_text(json.dumps(report))
        self.assertIn(b"TLC deadlock at candidate 4, event 23",
                      self.replay("--candidate", "4", ok=False))

    def test_unknown_and_shared_names_do_not_choose_an_origin(self):
        data = log(generate("MapX", 8), generate("MapA", 10), LOGIN, LOGIN,
                   generate("MapB", 11), enter("MapB"))
        for with_table in (False, True):
            with self.subTest(with_table=with_table):
                options = []
                if with_table:
                    self.names.write_bytes(names_file([
                        ("MapA", "MapB", False), ("MapB", "MapB", False),
                    ]))
                    options = ["--names", self.names]
                self.analyze(data, *options)
                item, = self.replay()["results"]
                self.assertTrue(item["prior_notice_pending"])
                self.assertEqual(item["observed"]["renamed"], [False])
                self.assertEqual(item["observed"]["length"], 5)
                for branch in item["hypotheses"]:
                    self.assertEqual(branch["origin_matches_pack"],
                                     [True if with_table else None])
                self.assertEqual([b["violated"] for b in item["hypotheses"]], [False, False])
                self.assertEqual([b["isolated_violated"] for b in item["hypotheses"]],
                                 [True, False])

    def test_two_on_time_notices_can_match_the_third_order(self):
        self.names.write_bytes(names_file([
            ("MapA", "가짜 A", False), ("MapB", "가짜 B", False), ("MapC", "가짜 C", False),
        ]))
        self.analyze(log(generate("MapA", 11), generate("MapB", 12), enter("가짜 B"),
                         generate("MapC", 13), enter("가짜 C")), "--names", self.names)
        item, = self.replay()["results"]
        supported, = [t for t in item["hypotheses"] if all(t["origin_matches_pack"])]
        self.assertEqual(supported["assumed"]["origin_runs"], [2, 3])
        self.assertFalse(supported["violated"])
        self.assertEqual(item["observed"]["renamed"], [False, False])

    def test_probe_belongs_to_one_interval_even_with_a_shared_endpoint(self):
        u = generate("MapU")
        self.analyze(log(u, u, generate("MapSideArea", 32), LOGIN, u), "--finish-after", "2")
        first, second = self.replay()["results"]
        self.assertEqual(first["observed"]["events"], [1, 2])
        self.assertFalse(any(t["checked_probe"] for t in first["hypotheses"]))
        probe, = [t for t in second["hypotheses"] if t["checked_probe"]]
        self.assertEqual(probe["assumed"]["finish_after"], 2)
        self.assertTrue(probe["violated"])
        self.replay("--finish-after", "3", ok=False)
        self.replay("--candidate", "1", "--finish-after", "3", ok=False)
        self.replay("--candidate", "2", "--finish-after", "1", ok=False)

    def test_pinned_jar_required_before_starting_tlc(self):
        self.mixed()
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "private-jar"
            with patch.dict(os.environ, TLA2TOOLS=str(path)):
                self.assertIn(b"offline", self.replay(ok=False))
                path.write_bytes(b"invalid")
                self.assertIn(b"checksum", self.replay(ok=False))

    def test_original_diagnostics_and_missing_terminal_guard_in_scratch_copy(self):
        self.mixed()
        self.input.unlink()
        self.names.unlink()
        _, windows = replay.read_report(self.output.read_bytes())
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            replay.setup(work)
            config = work / "MapLogTrace.cfg"
            original = config.read_text()
            for rule, index in ((EXIT, 0), (THIRD, 2), (UNSEEDED, 3)):
                config.write_text(original + f"\nINVARIANT {rule}\n")
                with self.assertRaisesRegex(replay.Invalid, rf"{rule} violated \(exit 12\)"):
                    replay.run_tlc(work, [windows[index]])
            config.write_text(original)
            # Leave a legal, complete trace but remove one hypothesis at Init.
            spec = work / "MapLogTrace.tla"
            spec.write_text(spec.read_text().replace("trial \\in Trials", "trial = <<2,0,0>>"))
            with self.assertRaisesRegex(replay.Invalid, "did not complete exactly"):
                replay.run_tlc(work, [windows[0]])

    def test_a_completed_window_cannot_substitute_an_origin_or_delay_a_click(self):
        self.mixed()
        _, windows = replay.read_report(self.output.read_bytes())
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            replay.setup(work)
            path = work / "MapLogTrace.tla"
            spec = path.read_text()
            for index, original, mutation in [
                (0, "EnterName(IF map.run = 2 THEN trial[1] ELSE trial[2])", "EnterName(2)"),
                (3, "Rows[pos].n = trial[3]", "Rows[pos].n > trial[3]"),
            ]:
                with self.subTest(index=index):
                    self.assertEqual(spec.count(original), 1)
                    path.write_text(spec.replace(original, mutation))
                    with self.assertRaisesRegex(replay.Invalid, "AssumptionsApplied violated"):
                        replay.run_tlc(work, [windows[index]])

    def test_sanctum_uses_the_opening_level_before_a_candidate(self):
        def room(seed, level):
            return generate("SanctumRoom", seed, level)

        report = self.analyze(log(
            room(1, 80), room(1, 81), room(2, 80), LOGIN,
            generate("MapA", 3), LOGIN, generate("MapB", 4), enter("가짜"),
        ), game="poe1")
        self.assertEqual([e["run"] for e in report["events"][:3]], [1, 1, 1])
        item, = self.replay()["results"]
        self.assertEqual(item["observed"]["events"], [5, 6, 7, 8])
        self.assertEqual(item["observed"]["first_run"], 2)

    def test_invalid_order_or_metadata_cannot_hide_a_window(self):
        report = self.mixed()
        for path, value in [
            (("version",), True), (("game",), "private"), (("events", 0, "n"), 2),
            (("events", 0, "origin"), 1), (("events", 0, "seed_id"), -1),
            (("events", 0, "area_id"), "private"), (("events", 3, "run"), 3),
            (("events", 22, "level_id"), 7),
            (("order_matches",), []), (("order_matches", 0, "rule"), THIRD),
            (("order_matches", 0, "events"), [1, 2, 3, 5]),
            (("order_matches", 0, "name", "earlier"), 1),
            (("finish_probe", "after"), 19), (("finish_probe", "next_map", "n"), 20),
        ]:
            with self.subTest(path=path):
                modified = json.loads(json.dumps(report))
                field = modified
                for key in path[:-1]:
                    field = field[key]
                field[path[-1]] = value
                self.output.write_text(json.dumps(modified))
                self.replay(ok=False)
        self.output.write_bytes(b'{"private":0, "private":1}')
        self.assertIn(b"duplicate JSON field", self.replay(ok=False))

    def test_no_matching_window_is_not_a_tlc_success(self):
        self.analyze(log(generate("MapA", 10), enter("가짜"), LOGIN,
                         generate("MapB", 11), enter("가짜")))
        result = self.replay()
        self.assertEqual(result["results"], [])
        self.assertEqual(result["tlc_trials"], 0)
        self.replay("--candidate", "1", ok=False)


if __name__ == "__main__":
    unittest.main()
