import hashlib
import io
import os
from pathlib import Path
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
            for args, flag in [([], "--include-ignored"), (["--ignored"], "--ignored")]:
                with (
                    self.subTest(flag=flag),
                    patch("check_core.download_pack") as download,
                    patch("subprocess.call", return_value=101) as cargo,
                ):
                    self.assertEqual(check_core.main(args), 101)
                    download.assert_not_called()
                    self.assertEqual(cargo.call_args.args[0][-2:], ["--", flag])
                    env = cargo.call_args.kwargs["env"]
                    self.assertEqual(env["EXILE_APPROVED_PACK_DIR"], str(Path(tmp).resolve()))
