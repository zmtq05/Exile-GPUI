"""List the mod lines of regular PoE1 maps from a RePoE export, for the map info test.

Usage: python3 tools/map-mods/poe1_lines.py <repoe data dir> > crates/core/tests/fixtures/poe1-map-mod-lines.txt

The data dir is repoe-fork.github.io/data inside its git checkout (needs mods.json
and Korean/mods.json). Lines that only scale rewards and show in the item header
(atlas drops, item rarity, pack size) are left out, as the game sums them there.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

MAP_TAGS = {
    "low_tier_map", "mid_tier_map", "top_tier_map", "uber_tier_map",
    "maven_map", "primordial_map", "has_uber_map_prefix", "has_uber_map_suffix",
    # 3.30 content mods and Vaal implicits carry no tier tag.
    "default",
}
NUMBER = r"[+-]?\d+(?:\.\d+)?"
HEADER_STATS = re.compile(
    rf"{NUMBER}% increased (?:Atlas Drops in this Area|Rarity of Items found in this Area|Pack size)"
    rf"|(?:이 지역에서 발견하는 (?:아틀라스 획득물|아이템 희귀도)|무리 규모) {NUMBER}% 증가",
    re.IGNORECASE,
)
TAG = re.compile(r"\[([^\[\]|\r\n]+)(?:\|([^\[\]|\r\n]+))?\]")
RANGE = re.compile(rf"\(({NUMBER})-{NUMBER}\)")
OTHER_DOMAIN = object()


def clean(text):
    if not isinstance(text, str):
        raise ValueError("expected text")
    text = TAG.sub(lambda m: m[2] or m[1], text)
    if any(c in text for c in "[]|"):
        raise ValueError("invalid mod tag")
    return RANGE.sub(r"\1", text)


def keep_area_mod(row):
    # Release unrelated mods during decoding, without confusing malformed null records with them.
    domain = row.get("domain")
    return OTHER_DOMAIN if isinstance(domain, str) and domain and domain != "area" else row


def is_map_mod(mod):
    if not isinstance(mod, dict) or mod.get("domain") != "area":
        raise ValueError("invalid mod or missing domain")
    generation = mod.get("generation_type")
    if not isinstance(generation, str) or not generation:
        raise ValueError("missing generation_type")
    if generation not in ("prefix", "suffix", "corrupted"):
        return False
    weights = mod.get("spawn_weights")
    if not isinstance(weights, list):
        raise ValueError("missing spawn_weights")
    eligible = False
    for i, entry in enumerate(weights):
        if (
            not isinstance(entry, dict)
            or not isinstance(entry.get("tag"), str) or not entry["tag"].strip()
            or type(entry.get("weight")) is not int
        ):
            raise ValueError(f"invalid spawn_weights[{i}]")
        if entry["tag"].strip() in MAP_TAGS and entry["weight"] > 0:
            eligible = True
    return eligible


def lines(path):
    try:
        mods = json.loads(path.read_bytes().decode("utf-8-sig"), object_hook=keep_area_mod)
    except (OSError, ValueError, RecursionError) as error:
        raise ValueError(f"{path}: {error}") from error
    if not isinstance(mods, dict):
        raise ValueError(f"{path}: expected JSON object")
    seen = set()
    for key, mod in mods.items():
        if mod is OTHER_DOMAIN:
            continue
        try:
            if not is_map_mod(mod):
                continue
            if "text" not in mod:
                raise ValueError("missing text")
            if mod["text"] is None:
                continue
            text = clean(mod["text"])
        except ValueError as error:
            raise ValueError(f"{path}: {key}: {error}") from error
        for line in text.splitlines():
            line = line.strip()
            if line and not HEADER_STATS.fullmatch(line):
                seen.add(line)
    return sorted(seen)


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: poe1_lines.py <RePoE data directory>")
    data = Path(sys.argv[1])
    output = {}
    try:
        for path in (data / "Korean/mods.json", data / "mods.json"):
            localized = lines(path)
            if not localized:
                raise ValueError(f"{path}: no map mod lines")
            output.update(dict.fromkeys(localized))
        commit = subprocess.run(
            ["git", "-C", str(data), "rev-parse", "--short", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
    print("# PoE1 일반 지도 모드 줄. 출처: RePoE 추출본(게임 데이터 Grinding Gear Games 소유).")
    print(f"# RePoE 커밋: {commit}. 만든 도구: tools/map-mods/poe1_lines.py")
    print("\n".join(output))


if __name__ == "__main__":
    main()
