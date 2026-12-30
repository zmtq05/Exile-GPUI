import argparse
import hashlib
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile


ASSET = "datapack-poe1-f3-3.30.0.9.2-51568492.zip"
SIZE = 18_048_823
SHA256 = "51568492d4a76f92acbe6334da43ce23b7a5bc621ad39782998679dd845644d8"


def unpack(archive):
    with archive.open("rb") as source:
        if archive.stat().st_size != SIZE or hashlib.file_digest(source, "sha256").hexdigest() != SHA256:
            raise SystemExit(f"{ASSET} size or SHA-256 mismatch")
        with ZipFile(source) as pack:
            pack.extractall(archive.parent)
    return archive.parent / "datapack"


def download_pack(work):
    archive = work / ASSET
    print(f"Downloading {ASSET}", flush=True)
    subprocess.run([
        "curl", "--proto", "=https", "--fail", "--silent", "--show-error", "--location",
        "--retry", "3", "--connect-timeout", "10", "--max-time", "120",
        "--max-filesize", str(SIZE), "--output", archive,
        f"https://github.com/zmtq05/Exile-GPUI/releases/download/datapack/{ASSET}",
    ], check=True)
    return unpack(archive)


def main(argv=None):
    parser = argparse.ArgumentParser(description="Run exile-core tests with an approved PoE1 data pack.")
    parser.add_argument("--ignored", action="store_true", help="Run only the skipped core integration tests.")
    args = parser.parse_args(argv)
    with TemporaryDirectory() as tmp:
        local = os.environ.get("EXILE_APPROVED_PACK_DIR")
        pack = Path(local).resolve() if local else download_pack(Path(tmp))
        if not (pack / "meta.json").is_file():
            raise SystemExit("Expected meta.json in the approved PoE1 pack directory")
        tests = ["--test", "core", "--", "--ignored"] if args.ignored else ["--", "--include-ignored"]
        return subprocess.call(
            ["cargo", "test", "--locked", "-p", "exile-core", *tests],
            cwd=Path(__file__).resolve().parents[2],
            env=os.environ | {"EXILE_APPROVED_PACK_DIR": str(pack)},
        )


if __name__ == "__main__":
    raise SystemExit(main())
