"""Compare cargo-about and cargo-deny license allowlists without changing either."""

from pathlib import Path
import sys
import tomllib


def license_set(path: str, *keys: str) -> set[str]:
    field = f"{path}: {'.'.join(keys)}"
    try:
        with Path(path).open("rb") as config:
            values = tomllib.load(config)
    except (OSError, UnicodeError, tomllib.TOMLDecodeError):
        raise ValueError(f"{path}: could not read valid TOML") from None

    for key in keys:
        values = values.get(key) if isinstance(values, dict) else None
    if not isinstance(values, list) or not values or not all(
        isinstance(value, str) and value.strip() for value in values
    ):
        raise ValueError(f"{field} must be a non-empty array of non-blank strings")
    unique = set(values)
    if len(unique) != len(values):
        raise ValueError(f"{field} contains duplicate entries")
    return unique


def main() -> int:
    try:
        about = license_set("about.toml", "accepted")
        deny = license_set("deny.toml", "licenses", "allow")
        if about != deny:
            raise ValueError(
                "about.toml: accepted and deny.toml: licenses.allow differ "
                f"({len(about - deny)} about-only, {len(deny - about)} deny-only)"
            )
    except ValueError as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
