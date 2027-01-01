import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest
import zipfile

from ci_fixtures import copy_datapack_rules


class DatapackDownloadTest(unittest.TestCase):
    def test_verify_before_extraction(self):
        root = Path(__file__).resolve().parents[2]
        workflow = (root / ".github/workflows/datapack.yml").read_text(encoding="utf-8")
        step = workflow.split("id: published\n", 1)[1].split("      - name:", 1)[0]
        script = textwrap.dedent(step.split("run: |\n", 1)[1])
        images = root / "crates/app/assets/screen-checks"

        def pack(first, second):
            data = io.BytesIO()
            with zipfile.ZipFile(data, "w") as archive:
                archive.writestr(zipfile.ZipInfo("datapack/layouts/1_1_1 1.jpg"), first)
                archive.writestr(zipfile.ZipInfo("datapack/layouts/1_1_1 2.jpg"), second)
            return data.getvalue()

        first = (images / "passive-tree.jpg").read_bytes()
        second = (images / "runeshaping.jpg").read_bytes()
        good = pack(first, second)
        swapped = pack(second, first)
        self.assertEqual(len(good), len(swapped))
        self.assertNotEqual(good, swapped)
        entry = dict(game="poe1", format_version=2, patch="3.1", file="pack.zip",
                     sha256=hashlib.sha256(good).hexdigest().upper())
        for data, size, valid in [(swapped, len(good), False), (good, len(good) + 1, False),
                                  (good, len(good), True)]:
            with self.subTest(size=size, valid=valid), tempfile.TemporaryDirectory() as temp:
                work = Path(temp)
                copy_datapack_rules(work)
                (work / "pack.zip").write_bytes(data)
                packs = [
                    entry | dict(format_version=1, patch="3.0", size=1),
                    entry | dict(size=size),
                    entry | dict(game="poe2", format_version=3, file="other.zip", size=1),
                ]
                (work / "manifest.json").write_text(json.dumps({"manifest_version": 1, "packs": packs}))
                output = work / "output"
                result = subprocess.run(
                    ["bash", "-c", 'gh() { mkdir -p published && cp "$7" published/; }\n' + script],
                    cwd=work, capture_output=True, text=True,
                    env=os.environ | {"GAME": "poe1", "REPO": "fixture", "GITHUB_OUTPUT": str(output)},
                )
                self.assertEqual(result.returncode == 0, valid, result.stderr)
                if valid:
                    self.assertEqual(output.read_text().splitlines(), ["dir=old/datapack", "patch=3.1"])
                    self.assertEqual((work / "old/datapack/layouts/1_1_1 1.jpg").read_bytes(), first)
                else:
                    self.assertFalse((work / "old").exists())
                    self.assertFalse(output.exists())
