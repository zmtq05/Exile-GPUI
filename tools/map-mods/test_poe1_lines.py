import io
import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

import poe1_lines as maps


def mod(text, **fields):
    return {
        "domain": "area",
        "generation_type": "prefix",
        "spawn_weights": [{"tag": "low_tier_map", "weight": 1}],
        "text": text,
        **fields,
    }


class MapLinesTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.data = Path(temp.name)
        self.path = self.data / "mods.json"
        self.korean = self.data / "Korean" / "mods.json"
        self.korean.parent.mkdir()

    def extract(self, *mods, encoding="utf-8"):
        table = {f"Map{i}": row for i, row in enumerate(mods)}
        self.path.write_text(json.dumps(table, ensure_ascii=False), encoding=encoding)
        return maps.lines(self.path)

    def test_domain_generation_and_weights(self):
        self.assertEqual(self.extract(
            {"domain": "item"},
            mod("implicit", generation_type="unique"),
            mod("zero", spawn_weights=[{"tag": "top_tier_map", "weight": 0}]),
            mod("other", spawn_weights=[{"tag": "map", "weight": 10}]),
            mod("suffix", generation_type="suffix", spawn_weights=[
                {"tag": "mid_tier_map", "weight": 0}, {"tag": " maven_map ", "weight": 2},
            ]),
            mod("vaal", generation_type="corrupted", spawn_weights=[{"tag": "default", "weight": 1}]),
            mod(None),
        ), ["suffix", "vaal"])

    def test_only_top_level_records_determine_the_mod_domain(self):
        entry = {"domain": "item", "tag": "default", "weight": 1}
        self.assertEqual(self.extract(mod("selected", spawn_weights=[entry])), ["selected"])
        for invalid in [None, False, "", " item ", " "]:
            with self.subTest(domain=invalid), self.assertRaisesRegex(ValueError, r"Map0.*domain"):
                self.extract(mod("broken", domain=invalid))

    def test_removes_only_full_reward_lines(self):
        lines = self.extract(mod(
            " 10% increased Atlas Drops in this Area\n(7-9)% increased Pack Size\n"
            "11% increased Rarity of Items found in this Area\n"
            "이 지역에서 발견하는 아틀라스 획득물 10% 증가\n"
            "이 지역에서 발견하는 아이템 희귀도 11% 증가\n무리 규모 4% 증가\n"
            "Monsters deal more damage per 10% Pack Size\n무리 규모 5% 증가 시 피해 증가"
        ))
        self.assertEqual(lines, ["Monsters deal more damage per 10% Pack Size", "무리 규모 5% 증가 시 피해 증가"])

    def test_link_text_ranges_and_newlines_are_normalized_before_deduplication(self):
        self.assertEqual(self.extract(
            mod("[Fire|화염] (-3.5--1.25)%\r[Ice] (+1.5-+2.5)%\r\n \n"),
            mod("  화염 -3.5% \nIce +1.5%"),
            mod("  Resistance (0-10)% (local) "),
            encoding="utf-8-sig",
        ), ["Ice +1.5%", "Resistance 0% (local)", "화염 -3.5%"])

    def test_invalid_records_have_file_and_id(self):
        missing_text = mod(None)
        del missing_text["text"]
        for row in (None, {}, mod("ok", generation_type=None), missing_text, mod(3), mod("[Fire|]"), mod("[broken")):
            with self.subTest(row=row), self.assertRaisesRegex(ValueError, r"mods\.json.*Map0"):
                self.extract(row)

    def test_malformed_fields_cannot_silently_omit_a_line(self):
        for row in [
            mod("hidden", domain=" area "), mod("hidden", generation_type="prefix "),
            mod("  "), mod("first line\n  #hidden"), mod("text\udfff"),
        ]:
            self.path.write_text(json.dumps({"Map0": row}), encoding="utf-8")
            with self.subTest(row=row), self.assertRaisesRegex(ValueError, r"mods\.json.*Map0"):
                maps.lines(self.path)

    def test_validate_weights_even_after_a_match(self):
        valid = {"tag": "default", "weight": 1}
        for broken in (None, [None], [{}], [{"tag": 0, "weight": 1}], [{"tag": " ", "weight": 2}],
                       [valid, {"tag": "default", "weight": True}], [{"tag": "default", "weight": "2"}]):
            with self.subTest(weights=broken), self.assertRaisesRegex(ValueError, r"Map0.*spawn_weights"):
                self.extract(mod("bad", spawn_weights=broken))

    def test_duplicate_rows_nested_keys_and_non_json_numbers_cannot_hide_in_an_export(self):
        row = json.dumps(mod("original"))
        for broken in [
            '{"Map0":' + row + ',"Map0":' + json.dumps(mod("replacement")) + '}',
            '{"Map0":' + row.replace('"text":', '"text":"lost","text":') + '}',
            '{"Map0":' + row.replace('"weight":', '"weight":0,"weight":') + '}',
            '{"Map0":' + row + ',"ignored":{"domain":"item","weight":NaN}}',
        ]:
            self.path.write_text(broken, encoding="utf-8")
            with self.subTest(data=broken), self.assertRaisesRegex(ValueError, r"mods\.json"):
                maps.lines(self.path)

    def test_missing_partial_invalid_and_non_object_files_include_path(self):
        for raw in (None, b'{"x":', b"\xff", b"null", b"[]"):
            if raw is not None:
                self.path.write_bytes(raw)
            with self.subTest(raw=raw), self.assertRaisesRegex(ValueError, r"mods\.json"):
                maps.lines(self.path)

    def test_main_writes_only_a_complete_distinct_bilingual_result(self):
        self.korean.write_text(json.dumps({"Map0": mod("공통\n효과")}), encoding="utf-8")
        self.path.write_bytes(b"{")
        output = io.StringIO()
        with patch.object(sys, "argv", ["poe1_lines.py", str(self.data)]), \
                patch("subprocess.run") as git, redirect_stdout(output):
            git.return_value.stdout = "123abcd\n"
            with self.assertRaisesRegex(SystemExit, r"mods\.json"):
                maps.main()
            self.assertEqual(output.getvalue(), "")
            self.extract(mod("공통\nEffect"))
            maps.main()
        lines = output.getvalue().splitlines()
        self.assertIn("123abcd", lines[1])
        self.assertEqual(lines[2:], ["공통", "효과", "Effect"])

    def test_mismatched_mod_ids_types_or_text_presence_abort_before_headers(self):
        self.extract(mod("Effect"), mod("More"))
        for change in [
            {}, {"Other": mod("추가")}, {"Map1": mod("추가", generation_type="suffix")},
            {"Map1": mod(None)}, {"Map1": mod("무리 규모 4% 증가")},
        ]:
            self.korean.write_text(json.dumps({"Map0": mod("효과")} | change), encoding="utf-8")
            output = io.StringIO()
            with (
                self.subTest(change=change), patch.object(sys, "argv", ["poe1_lines.py", str(self.data)]),
                patch("subprocess.run") as git, redirect_stdout(output),
            ):
                with self.assertRaisesRegex(SystemExit, "Map1"):
                    maps.main()
                git.assert_not_called()
                self.assertEqual(output.getvalue(), "")

    def test_matching_ids_allow_distinct_localized_line_counts_and_shared_nulls(self):
        self.extract(mod("A\nB"), mod(None))
        self.korean.write_text(json.dumps({"Map1": mod(None), "Map0": mod("가")}), encoding="utf-8")
        output = io.StringIO()
        with patch.object(sys, "argv", ["poe1_lines.py", str(self.data)]), \
                patch("subprocess.run"), redirect_stdout(output):
            maps.main()
        self.assertEqual(output.getvalue().splitlines()[2:], ["가", "A", "B"])

    def test_empty_language_is_not_published(self):
        for empty in (self.korean, self.path):
            self.extract(mod("Effect"))
            self.korean.write_text(json.dumps({"Map0": mod("효과")}), encoding="utf-8")
            empty.write_text("{}", encoding="utf-8")
            with (
                self.subTest(empty=empty), patch.object(sys, "argv", ["poe1_lines.py", str(self.data)]),
                patch("subprocess.run") as git,
            ):
                with self.assertRaises(SystemExit) as error:
                    maps.main()
                self.assertIn(f"{empty}: no map mod lines", str(error.exception))
                git.assert_not_called()

    def test_late_unselected_mod_errors_prevent_publishing_both_languages(self):
        self.korean.write_text(json.dumps({"Map0": mod("효과")}), encoding="utf-8")
        prefix = json.dumps({"Map0": mod("Effect")}, indent=2).encode().removesuffix(b"\n}") + b","
        output = self.data / "lines.txt"
        output.write_bytes(b"previous")
        for tail in [
            br'"\u004dap0":{"domain":"item"}}',
            b'"ignored":{"domain":"item","data":{"x":1,"x":2}}}',
            b'"ignored":{"domain":"item","text":"unfinished',
        ]:
            self.path.write_bytes(prefix + tail)
            with (
                self.subTest(tail=tail), patch("repoe_tables.CHUNK_BYTES", len(prefix)),
                patch.object(sys, "argv", ["poe1_lines.py", str(self.data), "--output", str(output)]),
                patch.object(maps, "effect_lines", wraps=maps.effect_lines) as effects,
                patch("subprocess.run") as git,
            ):
                with self.assertRaises(SystemExit) as error:
                    maps.main()
                self.assertEqual([call.args[0]["text"] for call in effects.call_args_list], ["효과", "Effect"])
                self.assertIn(str(self.path), str(error.exception))
                git.assert_not_called()
                self.assertEqual(output.read_bytes(), b"previous")

    def test_output_replaces_the_requested_file_only_after_both_languages_validate(self):
        self.extract(mod("Effect"))
        self.korean.write_text(json.dumps({"Map0": mod("효과")}), encoding="utf-8")
        path = self.data / "result.txt"
        with (
            patch.object(sys, "argv", ["poe1_lines.py", "--output", str(path), str(self.data)]),
            patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, stdout="abc1234\n")),
            redirect_stdout(io.StringIO()) as stdout,
        ):
            maps.main()
            good = path.read_bytes()
            self.assertTrue(good.endswith("효과\nEffect\n".encode()))
            self.korean.write_bytes(b"{")
            with self.assertRaisesRegex(SystemExit, "mods.json"):
                maps.main()
            self.assertEqual(path.read_bytes(), good)
            self.assertEqual(stdout.getvalue(), "")

    def test_output_cannot_replace_an_input(self):
        for path in (self.korean, self.data / "Korean" / ".." / "mods.json"):
            with (
                patch.object(sys, "argv", ["poe1_lines.py", "--output", str(path), str(self.data)]),
                redirect_stderr(io.StringIO()) as stderr, self.assertRaises(SystemExit),
            ):
                maps.main()
            self.assertIn("input", stderr.getvalue())

    def test_untracked_or_edited_file_does_not_get_a_clean_commit_header(self):
        self.extract(mod("Effect"))
        self.korean.write_text(json.dumps({"Map0": mod("효과")}), encoding="utf-8")

        def reply(cmd, **kwargs):
            if "ls-files" in cmd or "diff" in cmd:
                self.assertEqual(set(cmd[cmd.index("--") + 1:]), {"mods.json", "Korean/mods.json"})
            if fail in cmd:
                raise subprocess.CalledProcessError(status, cmd)
            return subprocess.CompletedProcess(cmd, 0, stdout="abc1234\n")

        for fail, status in [("ls-files", 1), ("diff", 1), ("ls-files", 128), ("log", 128), ("diff", 128)]:
            output = io.StringIO()
            with (
                self.subTest(fail=fail, status=status), patch.object(sys, "argv", ["poe1_lines.py", str(self.data)]),
                patch("subprocess.run", side_effect=reply), redirect_stdout(output),
            ):
                if fail == "diff" and status == 1:
                    maps.main()
                    self.assertIn("abc1234 (로컬 수정)", output.getvalue().splitlines()[1])
                else:
                    message = "not tracked" if status == 1 else str(status)
                    with self.assertRaisesRegex(SystemExit, message):
                        maps.main()
                    self.assertEqual(output.getvalue(), "")

    def test_usage(self):
        with (
            patch.object(sys, "argv", ["poe1_lines.py"]), redirect_stderr(io.StringIO()) as stderr,
            self.assertRaises(SystemExit) as exit_status,
        ):
            maps.main()
        self.assertEqual(exit_status.exception.code, 2)
        self.assertIn("usage", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
