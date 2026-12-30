"""Build anonymous reports from synthetic bytes, then replay without the source files."""

import json
import os
from pathlib import Path
import subprocess
import sys
import unittest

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
        env = dict(os.environ, TLA2TOOLS=str(Path(os.environ["TLA2TOOLS"]).resolve()))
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
        result = self.replay(shell=True)
        self.assertEqual(json.loads(self.output.read_bytes()), report)
        self.assertEqual(result["order_match_count"], 4)
        self.assertEqual([r["rule"] for r in result["results"]], [EXIT, EXIT, THIRD, UNSEEDED])
        town, login, third, pair = result["results"]
        self.assertEqual(town["observed"]["events"], [1, 2, 4, 5])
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

    def test_no_probe_and_repeated_unseeded_anchor(self):
        u = generate("MapU")
        self.analyze(log(u, u, LOGIN, u))
        result = self.replay("--candidate", "2", "--finish-after", "3")
        item, = result["results"]
        self.assertEqual(item["candidate"], 2)
        self.assertEqual(item["observed"]["events"], [2, 4])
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
        self.assertIn(b"TLC deadlock", self.replay(ok=False))
        report["events"][4]["renamed"] = True
        report["finish_probe"]["next_map"]["run"] = 8
        self.output.write_text(json.dumps(report))
        self.assertIn(b"TLC deadlock", self.replay(ok=False))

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
