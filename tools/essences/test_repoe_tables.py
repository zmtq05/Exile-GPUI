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
            actual = tables.load_table(self.path, mod_hook=lambda row: row["text"])
        self.assertEqual(actual, {key: key for key in data})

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
