from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import repoe_tables as tables


class ExportTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "mods.json"

    def test_failed_sync_or_replace_preserves_old_output_and_removes_temp(self):
        dest = self.path.with_name("result.txt")
        dest.write_bytes(b"previous")
        for operation in ["os.fsync", "pathlib.Path.replace"]:
            with self.subTest(operation=operation), patch(operation, side_effect=OSError("failed")):
                with self.assertRaisesRegex(OSError, "failed"):
                    tables.write_output(dest, ["새 파일"])
            self.assertEqual(dest.read_bytes(), b"previous")
            self.assertEqual(list(dest.parent.iterdir()), [dest])

    def test_successful_output_is_complete_before_replacement(self):
        dest = self.path.with_name("result.txt")
        dest.write_bytes(b"previous")
        expected = "이전 🚩\n다음\n".encode()
        replace = Path.replace

        def check(temp, target):
            self.assertEqual(temp.parent, dest.parent)
            self.assertEqual(temp.read_bytes(), expected)
            self.assertEqual(target.read_bytes(), b"previous")
            return replace(temp, target)

        with patch.object(Path, "replace", new=check):
            tables.write_output(dest, ["이전 🚩", "다음"])
        self.assertEqual(dest.read_bytes(), expected)
        self.assertEqual(list(dest.parent.iterdir()), [dest])

    def test_byte_boundaries_preserve_ids_order_utf8_bom_and_nested_values(self):
        data = {
            "domain": {"domain": "item", "text": "번개⚡"},
            'quote"': {"domain": "area", "text": '한글🎯\n  }, "key"', "tags": [{"id": 1}, {"id": 2}]},
            "last": {"a": [None, True, False, -1.25e-7]},
        }
        for indent in [None, 1, 2]:
            text = json.dumps(data, ensure_ascii=False, indent=indent)
            raw = text.replace("\n", "\r\n").encode("utf-8-sig")
            self.path.write_bytes(raw)
            for size in range(1, len(raw) + 2):
                with self.subTest(indent=indent, size=size), patch.object(tables, "CHUNK_BYTES", size):
                    loaded = tables.load_table(self.path)
                    self.assertEqual(list(loaded.items()), list(data.items()))

    def test_formatted_export_splits_into_multiple_complete_objects(self):
        data = {str(i): {"domain": "item", "text": str(i)} for i in range(60)}
        raw = json.dumps(data, indent=2).encode()
        self.path.write_bytes(raw)
        with patch.object(tables, "CHUNK_BYTES", 200):
            parts = list(tables.batches(BytesIO(raw), json.JSONDecoder()))
            self.assertGreater(len(parts), 10)
            actual = {key: row["text"] for key, row in tables.iter_rows(self.path)}
        self.assertEqual(actual, {key: key for key in data})

    def test_batches_follow_the_first_key_indent_and_newline(self):
        row = {
            "domain": "item", "text": "가나다라!!", "tags": [],
            "stats": [{"min": 1, "max": 3}, {"min": 1, "max": 4}],
            "sub": {"a": 1}, "other": True,
        }
        data = {str(i): row for i in range(200)}
        for indent, newline in [(1, "\n"), (2, "\r"), (4, "\n"), (4, "\r\n"), ("\t", "\n")]:
            text = json.dumps(data, ensure_ascii=False, indent=indent)
            raw = text.replace("\n", newline).encode("utf-8-sig")
            with self.subTest(indent=indent, newline=newline), patch.object(tables, "CHUNK_BYTES", 1024):
                parts = list(tables.batches(BytesIO(raw), json.JSONDecoder()))
                self.assertLessEqual(max(map(len, parts)), 6)
                self.assertEqual([item for part in parts for item in part.items()], list(data.items()))
                for tail in [b"", br', "\u0030": {}}', b",}"]:
                    self.path.write_bytes(raw[:-1] + tail)
                    with self.assertRaisesRegex(ValueError, r"mods\.json"):
                        tables.load_table(self.path)

    def test_empty_objects_and_non_object_values_do_not_prevent_splitting(self):
        data = {str(i): [{}, [], None][i % 3] for i in range(200)}
        raw = json.dumps(data, indent="\t").encode()
        with patch.object(tables, "CHUNK_BYTES", 128):
            parts = list(tables.batches(BytesIO(raw), json.JSONDecoder()))
        self.assertGreater(len(parts), 10)
        self.assertEqual([item for part in parts for item in part.items()], list(data.items()))

    def test_splitting_recovers_after_a_change_of_indentation(self):
        first = b'{\n  "initial": {\n    "n": 1\n  },'
        rest = {str(i): {"n": i} for i in range(100)}
        raw = first + json.dumps(rest, indent="\t").encode()[1:]
        with patch.object(tables, "CHUNK_BYTES", len(first)):
            parts = list(tables.batches(BytesIO(raw), json.JSONDecoder()))
        self.assertGreater(len(parts), 10)
        self.assertEqual([item for part in parts for item in part.items()], list(json.loads(raw).items()))

    def test_id_conflict_rejects_the_whole_next_batch_before_yielding_its_rows(self):
        first = b'{\n\t"z": {"long": "first value"},\n\t"a": {\n\t\t"x": 1\n\t},'
        self.path.write_bytes(first + br'"ok": 2, "z": 3, "\u0061": 4}')
        with patch.object(tables, "CHUNK_BYTES", len(first)):
            rows = tables.iter_rows(self.path)
            self.assertEqual(next(rows), ("z", {"long": "first value"}))
            self.assertEqual(next(rows), ("a", {"x": 1}))
            with self.assertRaisesRegex(ValueError, "duplicate JSON ID 'a'"):
                next(rows)

    def test_large_record_does_not_force_the_rest_of_the_export_into_one_batch(self):
        data = {"large": {"text": "불" * 500}}
        data.update({str(i): {"text": str(i)} for i in range(100)})
        for layout in [{"indent": 2}, {}, {"separators": (",", ":")}]:
            raw = json.dumps(data, ensure_ascii=False, **layout).encode()
            with self.subTest(layout=layout), patch.object(tables, "CHUNK_BYTES", 128):
                parts = list(tables.batches(BytesIO(raw), json.JSONDecoder()))
                self.assertGreater(len(parts), 2)
                self.assertEqual([item for part in parts for item in part.items()], list(data.items()))

    def test_nested_delimiter_is_not_a_record_boundary_and_splitting_resumes(self):
        data = {"a": {"inner": {}, "text": "번개"}}
        data.update({str(i): {} for i in range(100)})
        raw = json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()
        with patch.object(tables, "CHUNK_BYTES", raw.index(b"text")):
            parts = list(tables.batches(BytesIO(raw), json.JSONDecoder()))
        self.assertGreater(len(parts), 2)
        self.assertEqual([item for part in parts for item in part.items()], list(data.items()))

    def test_colons_in_strings_and_escaped_duplicate_keys(self):
        self.path.write_text(r'{"a:b" : {"c" : "x:y\" : \u003a"}}')
        self.assertEqual(tables.load_table(self.path), {"a:b": {"c": 'x:y" : :'}})
        for nested in [r'{"x":1,"\u0078":2}', r'{"x":1,"y:z":":","x" : 2}', r'{"x":NaN}']:
            self.path.write_text('{"ignored":' + nested + '}')
            with self.subTest(nested=nested), self.assertRaisesRegex(ValueError, r"mods\.json"):
                tables.load_table(self.path)

    def test_rejects_duplicate_ids_across_batches_and_invalid_tails(self):
        prefix = b'{\n  "one": {\n    "v": 1\n  },'
        with patch.object(tables, "CHUNK_BYTES", len(prefix)):
            for tail in [b"", b"\n}", b'"two":', b'"two": {}}{}', b'"\xff":{}}',
                         b'"one":{}}', br'"\u006fne":{}}', b'"two":{"v":3,"v":4}}']:
                self.path.write_bytes(prefix + tail)
                with self.subTest(tail=tail), self.assertRaisesRegex(ValueError, r"mods\.json"):
                    tables.load_table(self.path)
            self.path.write_bytes(prefix + b'"two":{}}')
            self.assertEqual(tables.load_table(self.path), {"one": {"v": 1}, "two": {}})
