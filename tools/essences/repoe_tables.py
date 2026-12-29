"""Read ID-keyed JSON tables shared by the RePoE extractors."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import NamedTemporaryFile


CHUNK_BYTES = 256 * 1024


def parse_args(files):
    parser = argparse.ArgumentParser()
    parser.add_argument("data", type=Path, help="RePoE data directory in a Git checkout")
    parser.add_argument("--output", type=Path, help="replace this file on success (default: stdout)")
    args = parser.parse_args()
    if args.output is not None:
        target = args.output.resolve()
        if any(target == (args.data / name).resolve() for name in files):
            parser.error("--output cannot overwrite an input file")
    return args


def write_output(target, lines):
    text = "\n".join(lines) + "\n"
    if target is None:
        sys.stdout.write(text)
        return
    output = NamedTemporaryFile(dir=target.parent, prefix=f".{target.name}.", delete=False)
    temp = Path(output.name)
    try:
        with output:
            output.write(text.encode("utf-8"))
            output.flush()
            os.fsync(output.fileno())
        temp.replace(target)
    finally:
        temp.unlink(missing_ok=True)


def source_revision(data, files, *, dated=False):
    """Do not credit an enclosing repository for an unpacked, untracked export."""
    def git(*args):
        return subprocess.run(
            ["git", "-C", str(data), *args], capture_output=True, text=True, check=True,
        ).stdout.strip()

    try:
        git("ls-files", "--error-unmatch", "--", *files)
    except subprocess.CalledProcessError as error:
        if error.returncode != 1:
            raise
        raise ValueError(f"{data}: RePoE input not tracked by Git") from error
    revision = git("log", "-1", "--format=%h (%cs)" if dated else "--format=%h")
    try:
        git("diff", "--quiet", "--no-ext-diff", revision.split(" ", 1)[0], "--", *files)
    except subprocess.CalledProcessError as error:
        if error.returncode != 1:
            raise
        return revision + " (로컬 수정)"
    return revision


def invalid_number(token):
    raise ValueError(f"invalid JSON number {token}")


def batches(source, decoder):
    """Split the usual formatted export, otherwise decode the remaining object intact."""
    prefix = b""
    while True:
        block = source.read(CHUNK_BYTES)
        data = prefix + block
        # The separator is only a hint. The prefix must be a complete JSON
        # object when we replace the comma with a closing brace.
        if len(block) == CHUNK_BYTES:
            head, marker, tail = data.rpartition(b"\n  },")
            if marker:
                try:
                    batch = decoder.decode((head + b"}}").decode("utf-8-sig"))
                except json.JSONDecodeError:
                    # This may be inside a nested object in a differently formatted file.
                    pass
                else:
                    yield batch
                    prefix = b"{" + tail
                    continue
        yield decoder.decode((data + source.read()).decode("utf-8-sig"))
        return


def load_table(path, *, mod_hook=None):
    """Project mod records during decoding, before the next record is allocated."""
    def checked_object(pairs):
        fields = dict(pairs)
        if len(fields) != len(pairs):
            raise ValueError("duplicate JSON field")
        if mod_hook is not None and isinstance(fields.get("domain"), str):
            return mod_hook(fields)
        return fields

    decoder = json.JSONDecoder(object_pairs_hook=checked_object, parse_constant=invalid_number)
    result = {}
    try:
        with path.open("rb") as source:
            for batch in batches(source, decoder):
                if not isinstance(batch, dict):
                    raise ValueError("expected JSON object")
                if result and not batch:
                    raise ValueError("trailing comma")
                duplicates = result.keys() & batch.keys()
                if duplicates:
                    raise ValueError(f"duplicate JSON ID {min(duplicates)!r}")
                result.update(batch)
    except (OSError, ValueError, RecursionError) as error:
        raise ValueError(f"{path}: {error}") from error
    return result
