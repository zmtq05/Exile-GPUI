"""Build crates/core/data/essences-poe1.txt from a RePoE PoE1 export.

Usage: python3 tools/essences/poe1.py <repoe data dir> > crates/core/data/essences-poe1.txt

The data dir is repoe-fork.github.io/data inside its git checkout (needs
essences.json and Korean/{essences,mods,item_classes}.json); the header records
the checkout's commit so a later update can diff against the same source. Upstream Exile-UI ships the same
table in English only (data/english/essences.json); this keeps its shape:
one row per group of item classes that share the same text at every tier.
"""

import collections
import json
import re
import subprocess
import sys
from pathlib import Path

TIERS = ["Whispering", "Muttering", "Weeping", "Wailing", "Screaming", "Shrieking", "Deafening"]

# Display order follows upstream: weapons, armour, quiver, belt, jewellery.
CLASS_ORDER = [
    "Bow", "Staff", "Two Hand Axe", "Two Hand Mace", "Two Hand Sword",
    "Claw", "Dagger", "One Hand Axe", "One Hand Mace", "One Hand Sword",
    "Thrusting One Hand Sword", "Sceptre", "Wand",
    "Body Armour", "Helmet", "Gloves", "Boots", "Shield",
    "Quiver", "Belt", "Amulet", "Ring",
]
TWO_HAND = set(CLASS_ORDER[0:5])
ONE_HAND = set(CLASS_ORDER[5:13])
ARMOUR = set(CLASS_ORDER[13:18])
JEWELLERY = {"Amulet", "Ring"}
# Larger groups first so "무기" wins over its halves.
GROUPS = [
    (TWO_HAND | ONE_HAND, "무기"),
    (TWO_HAND, "양손 무기"),
    (ONE_HAND, "한손 무기"),
    (ARMOUR, "방어구"),
    (JEWELLERY, "장신구"),
]
TAG = re.compile(r"\[([^\]|]*)\|([^\]]*)\]|\[([^\]|]*)\]")


def clean(text):
    text = TAG.sub(lambda m: m.group(2) if m.group(2) is not None else m.group(3), text)
    text = text.replace("\n", " / ")
    if "|" in text:
        raise SystemExit(f"unexpected '|' in {text!r}")
    return text


def label(classes, names, earlier):
    """Name a row. `earlier` holds the classes of the rows above it, so a
    group missing only those reads "그 외 ..." like upstream's "other weapon"."""
    rest = set(classes)
    parts = []
    for members, name in GROUPS:
        first = CLASS_ORDER.index(min(members, key=CLASS_ORDER.index))
        if members <= rest:
            parts.append((first, name))
            rest -= members
        elif len(members & rest) >= 3 and members - rest <= earlier:
            parts.append((first, f"그 외 {name}"))
            rest -= members
        elif len(members & rest) >= 3 and len(members - rest) == 1:
            (missing,) = members - rest
            parts.append((first, f"{name}({names[missing]} 제외)"))
            rest -= members
    for c in rest:
        parts.append((CLASS_ORDER.index(c), names[c]))
    return ", ".join(name for _, name in sorted(parts))


def main():
    data = Path(sys.argv[1])
    english = json.loads((data / "essences.json").read_text(encoding="utf-8"))
    korean = json.loads((data / "Korean/essences.json").read_text(encoding="utf-8"))
    mods = json.loads((data / "Korean/mods.json").read_text(encoding="utf-8"))
    classes = json.loads((data / "Korean/item_classes.json").read_text(encoding="utf-8"))
    names = {c: classes[c]["name"] for c in CLASS_ORDER}

    families = collections.OrderedDict()
    for key, essence in korean.items():
        name = english[key]["name"]
        tier, sep, family = name.partition(" Essence of ")
        if essence["type"]["is_corruption_only"] or not sep or tier not in TIERS:
            continue
        families.setdefault(family, {})[TIERS.index(tier)] = essence["mods"]

    print("# PoE1 에센스 장비별 효과. tools/essences/poe1.py로 생성, 직접 고치지 않는다.")
    commit = subprocess.run(
        ["git", "-C", str(data), "log", "-1", "--format=%h (%cs)"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()
    print("# 출처: RePoE 한국어 추출본(게임 데이터 Grinding Gear Games 소유).")
    print(f"# RePoE 커밋: {commit}")
    print("# @영어 계열 이름, 그 아래 '장비|1등급|...|7등급' (빈 칸은 그 등급에 없음).")
    for family in sorted(families):
        tiers = families[family]
        unknown = set().union(*(set(m) for m in tiers.values())) - set(CLASS_ORDER)
        if unknown:
            raise SystemExit(f"{family}: unknown item classes {sorted(unknown)}")
        rows = collections.OrderedDict()
        for c in CLASS_ORDER:
            texts = tuple(
                clean(mods[tiers[t][c]]["text"]) if t in tiers and tiers[t].get(c) else ""
                for t in range(len(TIERS))
            )
            if any(texts):
                rows.setdefault(texts, []).append(c)
        print(f"@{family}")
        earlier = set()
        for texts, members in rows.items():
            print("|".join([label(members, names, earlier), *texts]))
            earlier |= set(members)


if __name__ == "__main__":
    main()
