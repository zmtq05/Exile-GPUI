from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import poe1


def fixture():
    english = {
        "late": {"name": "Deafening Essence of Zeal", "level": 7},
        "first": {"name": "Whispering Essence of Anger", "level": 1},
        "special": {"name": "Essence of Horror"},
        "only": {"name": "Wailing Essence of Corruption"},
    }
    korean = {
        key: {"type": {"is_corruption_only": key == "only"}} for key in english
    }
    korean["late"]["mods"] = {"Ring": "armour", "Amulet": "armour"}
    korean["first"]["mods"] = {"Bow": "dmg", "Staff": "same", "Ring": None}
    mods = {"armour": {"text": "방어도"}, "dmg": {"text": "[Fire|화염] 피해"}, "same": {"text": "화염 피해"}}
    classes = {c: {"name": c} for c in poe1.CLASS_ORDER}
    return english, korean, mods, classes


class EssenceTests(unittest.TestCase):
    def test_only_referenced_texts_are_retained_but_unused_mods_are_still_validated(self):
        _, korean, mods, _ = fixture()
        mods["extra"] = {"domain": "item", "text": "unused"}
        mods["armour"]["stats"] = [{"min": 1, "max": 2}]
        with TemporaryDirectory() as temp:
            path = Path(temp) / "mods.json"
            path.write_text(json.dumps(mods, indent=2))
            result = poe1.referenced_mods(path, korean)
            self.assertEqual(result, fixture()[2])
            wanted = {"only": {"mods": {"Ring": "armour"}}}
            prefix = b'{\n  "armour": {"text":"ok"},\n  "extra": {\n  },'
            with patch("repoe_tables.CHUNK_BYTES", len(prefix)):
                for tail in [
                    b'"unused":{"x":1,"x":2}}',
                    b'"unused":{"x":Infinity}}',
                    b'"unused":{}, "unused":{}}',
                    br'"\u0065xtra":{}}',
                    b'"unused":{"text":"partial',
                ]:
                    path.write_bytes(prefix + tail)
                    with self.subTest(tail=tail), self.assertRaisesRegex(ValueError, r"mods\.json"):
                        poe1.referenced_mods(path, wanted)

    def test_duplicate_fields_and_invalid_numeric_constants_do_not_overwrite_mods(self):
        with TemporaryDirectory() as temp:
            path = Path(temp) / "mods.json"
            for data in [
                '{"m":{"text":"old","text":"new"}}',
                r'{"m":{"text":"first"},"\u006d":{"text":"second"}}',
                '{"m":{"text":"valid","weight":NaN}}',
                '{"m":{"text":"valid","weight":-Infinity}}',
            ]:
                path.write_text(data, encoding="utf-8")
                with self.subTest(data=data), self.assertRaisesRegex(ValueError, r"mods\.json"):
                    poe1.load_table(path)

    def test_removes_markup_and_flattens_all_line_endings(self):
        self.assertEqual(poe1.clean("[A] [Cold|냉기]\r\nB\rC\nD"), "A 냉기 / B / C / D")
        self.assertEqual(poe1.clean("피해 (1-2)~(3-4)"), "피해 (1-2)~(3-4)")
        for invalid in [None, "", "  ", "A|B", "[a|b|c]", "[tag", "[tag|]", "\ud800"]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                poe1.clean(invalid)

    def test_largest_equipment_group_wins_and_labels_keep_display_order(self):
        names = {c: c for c in poe1.CLASS_ORDER}
        self.assertEqual(poe1.label(reversed(poe1.CLASS_ORDER), names, set()), "무기, 방어구, Quiver, Belt, 장신구")
        self.assertEqual(poe1.label(poe1.ARMOUR - {"Helmet"}, names, set()), "방어구(Helmet 제외)")
        self.assertEqual(poe1.label(poe1.ARMOUR - {"Helmet"}, names, {"Helmet"}), "그 외 방어구")
        self.assertEqual(poe1.label(["Ring", "Wand", "Bow"], names, set()), "Bow, Wand, Ring")

    def test_sorted_families_and_sparse_tiers_group_by_all_seven_clean_texts(self):
        self.assertEqual(poe1.build_lines(*fixture()), [
            "@Anger", "Bow, Staff|화염 피해||||||", "@Zeal", "장신구|||||||방어도",
        ])
        en, ko, mods, classes = fixture()
        en["extra"] = {"name": "Weeping Essence of Anger"}
        ko["extra"] = {"type": {"is_corruption_only": False}, "mods": {"Staff": "armour"}}
        lines = poe1.build_lines(en, ko, mods, classes)
        self.assertEqual(lines[:3], ["@Anger", "Bow|화염 피해||||||", "Staff|화염 피해||방어도||||"])

    def test_missing_language_rows_or_disagreeing_tier_are_errors(self):
        for index in [0, 1]:
            inputs = fixture()
            del inputs[index]["first"]
            with self.assertRaisesRegex(ValueError, "first"):
                poe1.build_lines(*inputs)
        en, ko, mods, classes = fixture()
        en["first"]["level"] = 7
        with self.assertRaisesRegex(ValueError, "first"):
            poe1.build_lines(en, ko, mods, classes)

    def test_a_duplicate_family_tier_is_not_silently_overwritten(self):
        en, ko, mods, classes = fixture()
        en["repeat"] = en["first"]
        ko["repeat"] = ko["first"]
        with self.assertRaisesRegex(ValueError, "Anger"):
            poe1.build_lines(en, ko, mods, classes)
        en["repeat"] = {"name": "Weeping Essence of anger"}
        with self.assertRaisesRegex(ValueError, "duplicate"):
            poe1.build_lines(en, ko, mods, classes)

    def test_mismatched_corruption_or_class_references_cannot_hide_effects(self):
        for field, value in [
            ("type", {"is_corruption_only": True}),
            ("type", {"is_corruption_only": 0}),
            ("type", None),
            ("mods", {"Bow": "dmg", "Staff": "same", "Ring": "armour"}),
            ("mods", {"Bow": "dmg", "Staff": "dmg", "Ring": None}),
        ]:
            en, ko, mods, classes = fixture()
            en["first"][field] = value
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "first"):
                poe1.build_lines(en, ko, mods, classes)
        en, ko, mods, classes = fixture()
        en["first"].update(ko["first"])
        self.assertEqual(poe1.build_lines(en, ko, mods, classes), poe1.build_lines(*fixture()))

    def test_a_broken_tier_name_cannot_be_mistaken_for_a_special_essence(self):
        for name in ["Whisperng Essence of Anger", "Whispering Essnce of Anger"]:
            en, ko, mods, classes = fixture()
            en["first"]["name"] = name
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "first"):
                poe1.build_lines(en, ko, mods, classes)
        en, ko, mods, classes = fixture()
        en["special"] = {"name": "Remnant of Corruption", "level": 0}
        self.assertEqual(poe1.build_lines(en, ko, mods, classes), poe1.build_lines(*fixture()))

    def test_wrong_flag_type_and_empty_exports_cannot_silently_drop_families(self):
        en, ko, mods, classes = fixture()
        ko["first"]["type"]["is_corruption_only"] = "false"
        with self.assertRaisesRegex(ValueError, "first"):
            poe1.build_lines(en, ko, mods, classes)
        with self.assertRaisesRegex(ValueError, "no tiered"):
            poe1.build_lines({}, {}, {}, classes)

    def test_filtering_mods_does_not_hide_malformed_essences_or_references(self):
        with TemporaryDirectory() as temp:
            path = Path(temp) / "mods.json"
            for table, key, message in [
                ("english", "first", "first: invalid essence"),
                ("korean", "first", "first: invalid essence"),
                ("mods", "dmg", "first Bow.*dmg"),
            ]:
                en, ko, mods, classes = fixture()
                rows = {"english": en, "korean": ko, "mods": mods}
                rows[table][key] = []
                path.write_text(json.dumps(mods), encoding="utf-8")
                selected = poe1.referenced_mods(path, ko)
                with self.subTest(table=table), self.assertRaisesRegex(ValueError, message):
                    poe1.build_lines(en, ko, selected, classes)

    def test_rejects_unknown_classes_and_missing_or_malformed_mod_references(self):
        for invalid, field in [({"Unknown": "dmg"}, "Unknown"), ({"Bow": "absent"}, "absent"),
                               ({"Bow": 3}, "Bow"), ([], "first"), ({"Bow": None}, "Anger")]:
            en, ko, mods, classes = fixture()
            ko["first"]["mods"] = invalid
            with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, field):
                poe1.build_lines(en, ko, mods, classes)

    def test_invalid_labels_and_families_cannot_add_columns_or_sections(self):
        for invalid in ["x|y", "x\ny", "x\ry", "", "@heading", "#comment", "x\udfff"]:
            en, ko, mods, classes = fixture()
            classes["Bow"]["name"] = invalid
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                poe1.build_lines(en, ko, mods, classes)
            en, ko, mods, classes = fixture()
            en["late"]["name"] = "Deafening Essence of " + invalid
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                poe1.build_lines(en, ko, mods, classes)

    def test_cli_validates_before_emitting_any_header_and_accepts_utf8_bom(self):
        with TemporaryDirectory() as temp:
            path = Path(temp)
            (path / "Korean").mkdir()
            en, ko, mods, classes = fixture()
            mods["domain"] = mods.pop("dmg")
            ko["first"]["mods"]["Bow"] = "domain"
            for row in mods.values():
                row.update(domain="item", spawn_weights=[{"tag": "default", "weight": 0}])
            for name, data in [("essences", en), ("Korean/essences", ko),
                               ("Korean/mods", mods), ("Korean/item_classes", classes)]:
                (path / (name + ".json")).write_text(json.dumps(data), encoding="utf-8-sig")
            git = subprocess.CompletedProcess([], 0, stdout="abcdef0 (2026-01-01)\n")
            with patch("sys.argv", ["poe1.py", temp]), patch("poe1.subprocess.run", return_value=git):
                output = StringIO()
                with redirect_stdout(output):
                    poe1.main()
                self.assertIn("# RePoE 커밋: abcdef0 (2026-01-01)\n", output.getvalue())
                self.assertEqual(output.getvalue().splitlines()[4:], poe1.build_lines(en, ko, mods, classes))
                dest = path / "결과 표.txt"
                with patch("sys.argv", ["poe1.py", temp, "--output", str(dest)]), redirect_stdout(StringIO()) as stdout:
                    poe1.main()
                    self.assertEqual(stdout.getvalue(), "")
                    self.assertEqual(dest.read_bytes(), output.getvalue().encode())
                    with patch("os.fsync", side_effect=OSError("full")), self.assertRaisesRegex(SystemExit, "full"):
                        poe1.main()
                    self.assertEqual(dest.read_bytes(), output.getvalue().encode())

                def untracked(cmd, **kwargs):
                    if "ls-files" in cmd:
                        self.assertEqual(set(cmd[cmd.index("--") + 1:]), {
                            "essences.json", "Korean/essences.json", "Korean/mods.json", "Korean/item_classes.json",
                        })
                        raise subprocess.CalledProcessError(1, cmd)
                    return git

                output = StringIO()
                with patch("subprocess.run", side_effect=untracked), redirect_stdout(output), self.assertRaisesRegex(
                    SystemExit, "not tracked",
                ):
                    poe1.main()
                self.assertEqual(output.getvalue(), "")
                mods["domain"]["text"] = "피해\ud800"
                for corrupt in ["{", "null", "{}", json.dumps(mods)]:
                    (path / "Korean/mods.json").write_text(corrupt, encoding="utf-8")
                    output = StringIO()
                    with redirect_stdout(output), self.assertRaises(SystemExit):
                        poe1.main()
                    self.assertEqual(output.getvalue(), "")
