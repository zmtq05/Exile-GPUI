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
HEADER_STATS = re.compile(
    r"아틀라스 획득물|아이템 희귀도|무리 규모|Atlas Drops|Rarity of Items|Pack size", re.IGNORECASE
)
TAG = re.compile(r"\[([^\]|]*)\|([^\]]*)\]|\[([^\]|]*)\]")
RANGE = re.compile(r"\((-?\d+(?:\.\d+)?)-(-?\d+(?:\.\d+)?)\)")


def clean(text):
    text = TAG.sub(lambda m: m.group(2) if m.group(2) is not None else m.group(3), text)
    return RANGE.sub(lambda m: m.group(1), text)


def lines(path):
    seen = []
    for mod in json.loads(path.read_text(encoding="utf-8")).values():
        if mod.get("domain") != "area" or mod.get("generation_type") not in ("prefix", "suffix", "corrupted"):
            continue
        if not any(w["tag"].strip() in MAP_TAGS and w["weight"] > 0 for w in mod["spawn_weights"]):
            continue
        for line in clean(mod.get("text") or "").split("\n"):
            line = line.strip()
            if line and not HEADER_STATS.search(line) and line not in seen:
                seen.append(line)
    return sorted(seen)


def main():
    data = Path(sys.argv[1])
    commit = subprocess.run(
        ["git", "-C", str(data), "rev-parse", "--short", "HEAD"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    print("# PoE1 일반 지도 모드 줄. 출처: RePoE 추출본(게임 데이터 Grinding Gear Games 소유).")
    print(f"# RePoE 커밋: {commit}. 만든 도구: tools/map-mods/poe1_lines.py")
    for line in lines(data / "Korean" / "mods.json") + lines(data / "mods.json"):
        print(line)


if __name__ == "__main__":
    main()
