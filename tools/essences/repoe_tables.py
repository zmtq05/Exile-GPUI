import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import NamedTemporaryFile


# Larger batches keep enough nested stats and weights alive to trigger frequent GC.
CHUNK_BYTES = 32 * 1024
TAG = re.compile(r"\[([^\[\]|\r\n]+)(?:\|([^\[\]|\r\n]+))?\]")


def strip_mod_tags(text):
    return TAG.sub(lambda m: m[2] or m[1], text)


def invalid_mod_text(text):
    return not text.strip() or re.search(r"[\[\]|\ud800-\udfff]", text) is not None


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


def key_indent(data):
    start = data.find(b"{") + 1
    quote = data.find(b'"', start)
    indent = data[start:quote] if 0 < start < quote else b""
    return indent if b"\n" in indent or b"\r" in indent else b""


def separator(data, indent):
    if indent:
        close = data.rfind(indent + b"},")
        if close >= 0:
            return close + len(indent) + 1
        return data.rfind(b"," + indent + b'"')
    return max(data.rfind(b'},"'), data.rfind(b'}, "')) + 1


def batches(source, decoder):
    indent = None
    prefix = b""
    size = CHUNK_BYTES
    while True:
        block = source.read(size)
        data = prefix + block
        if len(block) < size:
            yield decoder.decode(data.decode("utf-8-sig"))
            return
        if indent is None:
            indent = key_indent(data)
        comma = separator(data, indent)
        if comma > 0:
            try:
                batch = decoder.decode((data[:comma] + b"}").decode("utf-8-sig"))
            except json.JSONDecodeError:
                pass
            else:
                yield batch
                prefix = b"{" + data[comma + 1:]
                size = CHUNK_BYTES
                continue
        indent = None
        prefix = data
        size *= 2


def checked_object(pairs):
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("duplicate JSON field")
    return fields


def iter_rows(path):
    decoder = json.JSONDecoder(object_pairs_hook=checked_object, parse_constant=invalid_number)
    # A string-keyed dict uses less space than a set for these 40k IDs on CPython.
    seen = {}
    try:
        with path.open("rb") as source:
            for batch in batches(source, decoder):
                if not isinstance(batch, dict):
                    raise ValueError("expected JSON object")
                if seen and not batch:
                    raise ValueError("trailing comma")
                if not seen.keys().isdisjoint(batch):
                    raise ValueError(f"duplicate JSON ID {min(seen.keys() & batch.keys())!r}")
                for key in batch:
                    seen[key] = None
                yield from batch.items()
    except (OSError, ValueError, RecursionError) as error:
        raise ValueError(f"{path}: {error}") from error


def load_table(path):
    return dict(iter_rows(path))
