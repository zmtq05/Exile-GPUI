"""Exercise the local CLI with synthetic bytes in a fresh directory."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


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


class MapLogTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        build = subprocess.run(
            ["cargo", "build", "--locked", "--offline", "-p", "datapack-build",
             "--bin", "datapack-build", "--message-format=json-render-diagnostics"],
            cwd=ROOT, stdout=subprocess.PIPE, check=True,
        )
        cls.binary, = [
            artifact["executable"] for line in build.stdout.splitlines()
            if (artifact := json.loads(line)).get("executable")
            and artifact["target"]["name"] == "datapack-build"
        ]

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
        # Changing every private value without changing equality preserves the report.
        self.assertEqual(report, self.analyze(log(
            generate("MapB", 100), enter("다른 이름"), LOGIN,
            generate("MapB", 100), enter("다른 이름"),
        )))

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
        valid = log(LOGIN)
        # The carriage return counts against MAX_PARTIAL. LF does not.
        full = b"x" * (65536 - len(valid) + 1) + valid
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


if __name__ == "__main__":
    unittest.main()
