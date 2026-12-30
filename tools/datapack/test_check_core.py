import hashlib
import io
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import check_core


class ApprovedPackTest(unittest.TestCase):
    def test_check_size_and_digest_before_extraction(self):
        with io.BytesIO() as buffer:
            with ZipFile(buffer, "w") as archive:
                archive.writestr("datapack/meta.json", "{}")
            data = buffer.getvalue()
        digest = hashlib.sha256(data).hexdigest()
        for size, sha in ((len(data) + 1, digest), (len(data), "0" * 64), (len(data), digest)):
            with self.subTest(size=size, sha=sha), TemporaryDirectory() as tmp:
                work = Path(tmp)
                archive = work / check_core.ASSET
                archive.write_bytes(data)
                with patch.multiple(check_core, SIZE=size, SHA256=sha):
                    if size != len(data) or sha != digest:
                        with self.assertRaisesRegex(SystemExit, "mismatch"):
                            check_core.unpack(archive)
                        self.assertFalse((work / "datapack").exists())
                    else:
                        pack = check_core.unpack(archive)
                        self.assertEqual((pack / "meta.json").read_bytes(), b"{}")

    def test_local_pack_skips_download_and_propagates_cargo_failure(self):
        with TemporaryDirectory() as tmp, patch.dict(os.environ, EXILE_APPROVED_PACK_DIR=tmp):
            (Path(tmp) / "meta.json").touch()
            for args in ([], ["--pack-only"], ["--ignored"]):
                with (
                    self.subTest(args=args),
                    patch("check_core.download_pack") as download,
                    patch("subprocess.run", return_value=subprocess.CompletedProcess([], 101, "")) as cargo,
                ):
                    self.assertEqual(check_core.main(args), 101)
                    download.assert_not_called()
                    selection = ["--test", "core", "--", "--exact", check_core.PACK_TEST] if args else []
                    command = ["cargo", "test", "--locked", "-p", "exile-core", *selection]
                    self.assertEqual(cargo.call_args.args[0], command)
                    env = cargo.call_args.kwargs["env"]
                    self.assertEqual(env["EXILE_APPROVED_PACK_DIR"], str(Path(tmp).resolve()))

    def test_pack_only_requires_one_passing_test(self):
        with (
            TemporaryDirectory() as tmp,
            patch.dict(os.environ, EXILE_APPROVED_PACK_DIR=tmp),
            patch("subprocess.run") as cargo,
            patch("sys.stdout", new_callable=io.StringIO),
        ):
            (Path(tmp) / "meta.json").touch()
            for count in [0, 11]:
                cargo.return_value = subprocess.CompletedProcess([], 0, f"test result: ok. {count} passed; 0 failed")
                with self.subTest(count=count), self.assertRaisesRegex(SystemExit, "did not run"):
                    check_core.main(["--pack-only"])
            cargo.return_value = subprocess.CompletedProcess([], 0, "test result: ok. 1 passed; 0 failed")
            self.assertEqual(check_core.main(["--pack-only"]), 0)
