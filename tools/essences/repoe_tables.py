"""Read ID-keyed JSON tables shared by the RePoE extractors."""

import json
import subprocess


CHUNK_BYTES = 256 * 1024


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
