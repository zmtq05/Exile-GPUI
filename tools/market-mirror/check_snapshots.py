import json
import os
from pathlib import Path
from shutil import copyfile

from build_mirror import FETCH_TYPES, check_groups, check_size


def main():
    for game in FETCH_TYPES:
        path = Path("dist") / f"{game}.json"
        previous = Path("prev") / path.name
        if not path.exists() and previous.exists():
            copyfile(previous, path)
        if os.environ["GAME"] in ("all", game) or path.exists():
            check_size(game, path.stat().st_size)
            check_groups(game, json.loads(path.read_bytes())["leagues"])


if __name__ == "__main__":
    main()
