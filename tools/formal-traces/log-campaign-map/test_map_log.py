from functools import cache
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import replay_map_log as replay


ROOT = Path(__file__).resolve().parents[3]
HEADER = "2026/09/22 12:23:34 987654 0000abcd [INFO Client 1] "
LOGIN = "Connected to fixture.login.private.invalid:34567"
TOWN = "G_Endgame_Town"


def generate(area, seed=None, level=80):
    suffix = "" if seed is None else f" with seed {seed}"
    return f'Generating level {level} area "{area}"{suffix}'


def enter(name):
    return f": {name}에 진입했습니다."


def log(*messages):
    return "".join(HEADER + msg + "\r\n" for msg in messages).encode()


def names_file(areas):
    data = {k: {} for k in ("Quest", "NPCs", "BaseItemTypes", "ItemClasses",
                             "Characters", "Ascendancy", "MonsterVarieties", "ClientStrings")}
    data["WorldAreas"] = {
        key: {"ko": name, "en": "Fixture", "act": 1, "is_town": town}
        for key, name, town in areas
    }
    return json.dumps(data, ensure_ascii=False).encode()


@cache
def datapack_binary():
    command = ["cargo", "build", "--locked", "-p", "datapack-build",
               "--bin", "datapack-build", "--message-format=json-render-diagnostics"]
    if os.environ.get("EXILE_TRACE_CHECK") != "1":
        command.append("--offline")
    build = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True)
    binary, = [
        artifact["executable"] for line in build.stdout.splitlines()
        if (artifact := json.loads(line)).get("executable")
        and artifact["target"]["name"] == "datapack-build"
    ]
    return binary


class ReplayPinTest(unittest.TestCase):
    def test_malformed_pin_reports_the_pin_file(self):
        report = Path(__file__).with_name("synthetic-v1.json")
        with (
            patch("sys.argv", ["replay_map_log.py", str(report)]),
            patch.object(Path, "read_text", return_value="digest-only"),
            self.assertRaisesRegex(SystemExit, r"invalid tla2tools\.pin"),
        ):
            replay.main()


class CliTestCase(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.binary = datapack_binary()

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.input = self.root / "private-source"
        self.output = self.root / "private-report"
        self.names = self.root / "private-names"

    def invoke(self, *options, game="poe2", output=None, ok=True):
        process = subprocess.run(
            [self.binary, "--game", game, "analyze-map-log", self.input,
             output or self.output, *options],
            cwd=self.root, capture_output=True,
            env=dict(os.environ, RUST_LOG="trace"), timeout=15,
        )
        console = process.stdout + process.stderr
        self.assertEqual(process.returncode, 0 if ok else 1, console)
        self.assertNotIn(b"private", console)
        self.assertNotIn(os.fsencode(self.root), console)
        return console

    def analyze(self, data, *options, game="poe2"):
        self.input.write_bytes(data)
        self.output.unlink(missing_ok=True)
        console = self.invoke(*options, game=game)
        report = self.output.read_bytes()
        self.assertEqual(self.input.read_bytes(), data)
        if os.name == "posix":
            self.assertEqual(self.output.stat().st_mode & 0o077, 0)
        self.assertLessEqual(set(self.root.iterdir()), {self.input, self.output, self.names})
        for marker in ("private", "가짜", "2026/", "987654", "0000abcd", "Client ",
                       "87654", "18446744073709551615", "4294967295", "34567", "fixture.login"):
            self.assertNotIn(marker.encode(), report + console)
        return json.loads(report)


class MapLogTest(CliTestCase):
    def test_only_three_kinds_survive_and_values_are_opaque(self):
        label = '가짜"\\private\t닉네임'
        area = "Mapprivate/가짜"
        data = log(
            "#private: " + generate(area, 123),
            "@private: " + enter(label),
            "private: private dialogue",
            ": 가짜(위치) 님이 55레벨이 되었습니다.",
            ": 가짜 님이 사망했습니다.",
            "Web root: https://private.invalid/patch/1.2.3/",
            "Connected to private.invalid:34567",
            generate(area, 2**64 - 1, 2**32 - 1), enter(label), LOGIN,
            generate(area, 2**64 - 1, 2**32 - 1), enter(label),
        )
        data = data.replace(b"Client 1", b"Client " + b"87654")
        report = self.analyze(data)
        first = dict(kind="generated", zone="map", area_id=1, level_id=1,
                     seed_id=1, expected_name_id=None, fresh=True)
        self.assertEqual(report["events"], [
            dict(n=1, run=1, **first),
            dict(n=2, run=1, kind="entered", name_id=1, renamed=True),
            dict(n=3, run=1, kind="login"),
            dict(first, n=4, run=1, fresh=False),
            dict(n=5, run=1, kind="entered", name_id=1, renamed=False),
        ])
        self.assertEqual(report, self.analyze(log(
            generate("MapB", 100), enter("다른 이름"), LOGIN,
            generate("MapB", 100), enter("다른 이름"),
        )))

    def test_all_three_rules_and_probe_are_invariant_under_relabeling(self):
        reports = []
        for marker, number in (("가짜/first", 981734012), ("다른표지\\other", 684185574)):
            def area(key):
                return "Map" + marker + key

            def label(key):
                return marker + " " + key

            self.names.write_bytes(names_file([
                (area(k), label(k), k == "T") for k in "ABCTU"
            ]))
            a, b, c, town = (generate(area(k), number + i, number)
                             for i, k in enumerate("ABCT"))
            u = generate(area("U"), None, number)
            na, nb, nc, nt, nu = (enter(label(k)) for k in "ABCTU")
            login = f"Connected to {number}.login.private.invalid"
            data = log(a, town, nt, b, na, nb, login,
                       a, login, b, na, nb, login,
                       a, b, na, c, nb, nc, login,
                       u, nu, login, u)
            data = data.replace(HEADER.encode(), f"{marker} [INFO Client {number}] ".encode())
            self.input.write_bytes(data)
            self.output.unlink(missing_ok=True)
            console = self.invoke("--names", self.names, "--finish-after", "22")
            report = self.output.read_bytes()
            for secret in (marker, str(number), "private", "Client "):
                self.assertNotIn(secret.encode(), report + console)
            result = json.loads(report)
            self.assertEqual([m["rule"] for m in result["order_matches"]], [
                "NameOriginAfterTown", "NameOriginAfterTown",
                "NameOriginAfterThirdGeneration", "FinishedUnseededInstanceNeverReopens",
            ])
            self.assertEqual(result["finish_probe"]["next_map"], {"n": 24, "run": 9})
            reports.append((report, console))
        self.assertEqual(reports[0], reports[1])

    def test_ids_preserve_separate_equalities_and_parser_seed_failure(self):
        seeds = [0, "00", 2**64 - 2, 2**64 - 1, "0 extra", None,
                 "unavailable", "42x", 2**64, 2**64 - 2]
        events = self.analyze(log(*(
            generate("MapA" if i != 4 else "MapB", seed, 81 if i == 1 else 80)
            for i, seed in enumerate(seeds)
        )))["events"]
        self.assertEqual([e["seed_id"] for e in events],
                         [1, 1, 2, 3, 1, None, None, None, None, 2])
        self.assertEqual([e["area_id"] for e in events], [1] * 4 + [2] + [1] * 5)
        self.assertEqual([e["level_id"] for e in events], [1, 2] + [1] * 8)
        self.assertEqual([e["run"] for e in events], [1, 1, 2, 3, 4, 5, 5, 5, 5, 6])

    def test_names_are_local_and_towns_follow_the_game(self):
        self.names.write_bytes(names_file([
            ("Mapprivate", "가짜 절벽", False), ("privateTown", "가짜 마을", True),
        ]))
        data = log(generate("Mapprivate", 7), enter(" 가짜 절벽 "),
                   generate("privateTown", 7), generate(TOWN, 8))
        result = self.analyze(data, "--names", self.names, game="poe1")
        self.assertTrue(result["names_loaded"])
        self.assertEqual(result["game"], "poe1")
        a, notice, town, other = result["events"]
        self.assertEqual(a["expected_name_id"], notice["name_id"])
        self.assertFalse(notice["renamed"])
        self.assertEqual([town["zone"], other["zone"]], ["town", "other"])
        result = self.analyze(data)
        self.assertFalse(result["names_loaded"])
        self.assertEqual(result["events"][-1]["zone"], "town")

    def test_line_boundaries_and_recovery(self):
        start = log(enter("가짜"))
        split = start.index("가".encode()) + 1
        prefix = b"x" * (65536 - split - 1) + b"\n"
        data = (prefix + start + b"x" * 65537 + log(LOGIN)
                + log(LOGIN).replace(b"\r\n", b"\n") + start + log(generate("MapA", 7))[:-1])
        report = self.analyze(data)
        self.assertEqual([e["kind"] for e in report["events"]], ["entered", "login", "entered"])
        self.assertEqual(report["events"][0]["name_id"], report["events"][2]["name_id"])
        self.assertEqual(report["oversized_lines"], 1)
        self.assertTrue(report["trailing_partial"])
        self.assertEqual(self.analyze(data + b"\n")["events"][-1]["kind"], "generated")
        self.assertEqual(self.analyze(b"")["events"], [])

    def test_file_order_wins_even_with_reversed_timestamps_and_bad_utf8(self):
        first = log(generate("MapA", 142))
        middle = log(LOGIN).replace(b"2026/", b"2025/")
        last = log(enter("가짜")).replace(b"2026/", b"\xff2024/")
        events = self.analyze(first + middle + last)["events"]
        self.assertEqual([e["kind"] for e in events], ["generated", "login", "entered"])
        self.assertFalse(events[-1]["renamed"])

    def test_exact_tail_limit_then_bad_line_then_good_line(self):
        before_lf = log(LOGIN).removesuffix(b"\n")
        full = before_lf.rjust(65536, b"x") + b"\n"
        report = self.analyze(full + b"x" + full + log(enter("가짜")))
        self.assertEqual([e["kind"] for e in report["events"]], ["login", "entered"])
        self.assertEqual(report["oversized_lines"], 1)
        self.assertFalse(report["trailing_partial"])

    def test_range_counts_blank_and_oversized_physical_lines(self):
        data = (log(generate("MapA", 92)) + b"\n" + b"x" * 70000 + b"\n"
                + log(LOGIN, generate("MapB", 93), enter("가짜")))
        report = self.analyze(data, "--from-line", "4", "--to-line", "5")
        self.assertEqual([e["kind"] for e in report["events"]], ["login", "generated"])
        self.assertEqual(report["events"][1]["seed_id"], 1)
        self.assertIsNone(report["events"][0]["run"])
        self.assertFalse(report["trailing_partial"])
        self.assertEqual(report["oversized_lines"], 0)

    def test_errors_hide_paths_and_do_not_overwrite(self):
        self.invoke(ok=False)
        data = log(generate("Mapprivate", 9))
        self.input.write_bytes(data)
        self.invoke(output=self.input, ok=False)
        self.assertEqual(self.input.read_bytes(), data)
        self.invoke("--from-line", "0", ok=False)
        self.invoke("--from-line", "3", "--to-line", "2", ok=False)
        self.invoke("--names", self.names, ok=False)
        self.names.write_bytes(b'{"private-data":1}')
        self.invoke("--names", self.names, ok=False)
        self.assertFalse(self.output.exists())
        self.output.write_bytes(b"existing")
        self.invoke(ok=False)
        self.assertEqual(self.output.read_bytes(), b"existing")

    @unittest.skipUnless(os.name == "posix", "requires unprivileged symlinks")
    def test_existing_symlink_is_not_followed_for_output(self):
        self.input.write_bytes(log(LOGIN))
        self.output.symlink_to(self.input)
        self.invoke(ok=False)
        self.assertTrue(self.output.is_symlink())
        self.assertEqual(self.input.read_bytes(), log(LOGIN))

    def analyze_names(self, pattern):
        self.names.write_bytes(names_file([
            ("MapA", "가짜 절벽", False), ("MapB", "가짜 점술", False),
            ("MapC", "가짜 해변", False), (TOWN, "가짜 마을", True),
        ]))
        lines = {
            "A": generate("MapA", 11), "B": generate("MapB", 22),
            "C": generate("MapC", 33), "T": generate(TOWN, 1),
            "L": LOGIN, "a": enter("가짜 절벽"), "b": enter("가짜 점술"),
            "c": enter("가짜 해변"), "t": enter("가짜 마을"),
            "R": generate("MapA", 11), "H": generate("HideoutFixture", 1),
        }
        return self.analyze(log(*(lines[k] for k in pattern)), "--names", self.names)

    def test_departures_and_name_before_the_next_generation(self):
        for departure in "TL":
            with self.subTest(departure=departure):
                report = self.analyze_names("A" + departure + "Bab")
                self.assertEqual(report["order_matches"], [{
                    "rule": "NameOriginAfterTown", "events": [1, 2, 3, 4],
                    "name": {"earlier": True, "current": False},
                }])
                self.assertTrue(report["events"][3]["renamed"])
                self.assertFalse(report["events"][4]["renamed"])
        for control in ("AaTtBb", "AaLBb", "ATaBb", "ALaBb", "ATRa", "ALRa", "AHBa"):
            with self.subTest(control=control):
                self.assertEqual(self.analyze_names(control)["order_matches"], [])

    def test_a_town_notice_is_skipped_only_if_the_pack_distinguishes_it(self):
        match, = self.analyze_names("ATtBa")["order_matches"]
        self.assertEqual(match["events"], [1, 2, 4, 5])
        data = log(generate("MapA", 1), generate(TOWN, 2), enter("가짜"),
                   generate("MapB", 3), enter("가짜"))
        self.assertEqual(self.analyze(data)["order_matches"], [])
        self.names.write_bytes(names_file([("MapA", "가짜", False), (TOWN, "가짜", True)]))
        self.assertEqual(self.analyze(data, "--names", self.names)["order_matches"], [])

    def test_repeated_departures_keep_the_first_boundary(self):
        for pattern in ("ALLBa", "ALTTtBa", "ATtLBa"):
            with self.subTest(pattern=pattern):
                match, = self.analyze_names(pattern)["order_matches"]
                self.assertEqual(match["events"], [1, 2, len(pattern) - 1, len(pattern)])
        for pattern in ("ALaLBb", "ATtaLBb", "ATttBa", "ATHLBa"):
            with self.subTest(pattern=pattern):
                self.assertEqual(self.analyze_names(pattern)["order_matches"], [])

    def test_order_alone_never_assigns_origin(self):
        data = log(generate("MapA", 4), LOGIN, generate("MapB", 9), enter("가짜"))
        match, = self.analyze(data)["order_matches"]
        self.assertEqual(match["name"], {"earlier": None, "current": None})
        self.names.write_bytes(names_file([("MapA", "가짜", False), ("MapB", "가짜", False)]))
        match, = self.analyze(data, "--names", self.names)["order_matches"]
        self.assertEqual(match["name"], {"earlier": True, "current": True})
        match, = self.analyze_names("ALBb")["order_matches"]
        self.assertEqual(match["name"], {"earlier": False, "current": True})

    def test_dropping_lines_does_not_create_displaced_label_evidence(self):
        checked = 0
        shapes = []
        on_time = {"earlier": False, "current": True}
        for source in ("AaTtBb", "AaLBb", "AaBbCc"):
            for mask in range(1 << len(source)):
                pattern = "".join(c for i, c in enumerate(source) if mask & (1 << i))
                for match in self.analyze_names(pattern)["order_matches"]:
                    shapes.append(pattern)
                    if pattern == "ABbCc":
                        self.assertEqual(match["rule"], "NameOriginAfterThirdGeneration")
                        self.assertEqual(match["first_name"], on_time)
                        self.assertEqual(match["second_name"], on_time)
                    else:
                        self.assertEqual(match["rule"], "NameOriginAfterTown", pattern)
                        self.assertEqual(match["name"], on_time, pattern)
                checked += 1
        self.assertEqual(checked, 160)
        self.assertCountEqual(shapes, ["ATBb", "ATtBb", "ALBb", "ABbCc"])

    def test_only_one_of_five_first_notice_merges_has_the_third_order(self):
        report = self.analyze_names("ABaCbc")
        displaced = {"earlier": True, "current": False}
        self.assertEqual(report["order_matches"], [{
            "rule": "NameOriginAfterThirdGeneration", "events": [1, 2, 3, 4, 5],
            "first_name": displaced, "second_name": displaced,
        }])
        self.assertEqual([e["renamed"] for e in report["events"] if e["kind"] == "entered"],
                         [False, True, False])
        for control in ("AaBbCc", "ABabCc", "AaBCbc", "ABCabc", "ARaCbc", "ABaBbc"):
            with self.subTest(control=control):
                self.assertEqual(self.analyze_names(control)["order_matches"], [])

    def test_unseeded_key_and_finish_are_independent_observations(self):
        u = generate("MapA")
        for malformed in (None, "unavailable", "42x", 2**64):
            with self.subTest(seed=malformed):
                data = log(u, enter("가짜"), LOGIN, generate("MapA", malformed))
                original = self.analyze(data)
                self.assertIsNone(original["finish_probe"])
                self.assertEqual(original["order_matches"], [{
                    "rule": "FinishedUnseededInstanceNeverReopens", "events": [1, 4],
                }])
                simulated = self.analyze(data, "--finish-after", "2")
                self.assertEqual(simulated["finish_probe"], {
                    "after": 2, "finished_run": 1, "next_map": {"n": 4, "run": 2},
                })
                self.assertEqual([e["run"] for e in original["events"]], [1, 1, 1, 1])
                self.assertEqual(simulated["events"], original["events"])
                self.assertEqual(simulated["order_matches"], original["order_matches"])
        for second in (generate("MapA", 0), generate("MapA", level=79),
                       generate("MapB"), generate(TOWN)):
            self.assertEqual(self.analyze(log(u, second))["order_matches"], [])
        self.assertEqual(self.analyze(log(u, generate("MapB"), u))["order_matches"], [])
        last = self.analyze(log(u, u), "--finish-after", "2")
        self.assertIsNone(last["finish_probe"]["next_map"])

    def test_seeded_probe_uses_area_and_seed_including_zero(self):
        first = generate("MapA", 0)
        for second, expected in [(generate("MapA", 0, 81), None),
                                 (generate("MapB", 0), 2), (generate("MapA", 1), 2)]:
            with self.subTest(second=second):
                result = self.analyze(log(first, second), "--finish-after", "1")
                self.assertEqual(result["order_matches"], [])
                self.assertEqual(result["finish_probe"]["next_map"], {"n": 2, "run": expected})

    def test_demo_revisit_and_new_instance_collapse_only_when_seeds_disappear(self):
        demo = (ROOT / "tools/replay/poe2-maps.txt").read_bytes()
        seeded = self.analyze(demo, "--finish-after", "4")
        self.assertEqual(seeded["order_matches"], [])
        self.assertEqual(seeded["finish_probe"]["next_map"], {"n": 7, "run": None})
        maps = [e for e in seeded["events"] if e.get("zone") == "map"]
        self.assertEqual([e["seed_id"] for e in maps], [2, 2, 3])
        self.assertEqual([e["run"] for e in maps], [1, 1, 2])
        masked = b"".join(line.partition(b" with seed ")[0] + b"\n" for line in demo.splitlines())
        unseeded = self.analyze(masked, "--finish-after", "4")
        self.assertEqual([m["events"] for m in unseeded["order_matches"]], [[3, 7], [7, 11]])
        self.assertEqual(unseeded["finish_probe"]["next_map"], {"n": 7, "run": 2})
        self.assertEqual([e["run"] for e in unseeded["events"] if e.get("zone") == "map"],
                         [1, 1, 1])

    def test_filtered_numbers_select_a_later_run_not_the_physical_line(self):
        data = log("#private: chat", generate("MapX", 10), generate("MapY", 20),
                   "private: message", generate("MapA"), enter("가짜"), generate("MapA"))
        result = self.analyze(data, "--from-line", "3", "--finish-after", "3")
        self.assertEqual(result["finish_probe"], {
            "after": 3, "finished_run": 2, "next_map": {"n": 4, "run": 3},
        })
        self.assertEqual([e["run"] for e in result["events"]], [1, 2, 2, 2])
        self.assertEqual(result["order_matches"][0]["events"], [2, 4])

    def test_probe_rejects_missing_event_or_inactive_run_without_creating_a_report(self):
        self.input.write_bytes(log(LOGIN, generate("MapA", 12)))
        for invalid in ("0", "1", "3"):
            self.invoke("--finish-after", invalid, ok=False)
            self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
