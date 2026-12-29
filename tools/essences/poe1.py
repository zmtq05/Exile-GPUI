"""Build crates/core/data/essences-poe1.txt from a RePoE PoE1 export.

Usage: python3 tools/essences/poe1.py <repoe data dir> > crates/core/data/essences-poe1.txt

The data dir is repoe-fork.github.io/data inside its git checkout (needs
essences.json and Korean/{essences,mods,item_classes}.json); the header records
the checkout's commit so a later update can diff against the same source. Upstream Exile-UI ships the same
table in English only (data/english/essences.json); this keeps its shape:
one row per group of item classes that share the same text at every tier.
"""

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
CLASS_INDEX = {name: i for i, name in enumerate(CLASS_ORDER)}
# Larger groups first so "무기" wins over its halves.
GROUPS = [
    (TWO_HAND | ONE_HAND, "무기"),
    (TWO_HAND, "양손 무기"),
    (ONE_HAND, "한손 무기"),
    (ARMOUR, "방어구"),
    (JEWELLERY, "장신구"),
]
TAG = re.compile(r"\[([^\[\]|\r\n]+)(?:\|([^\[\]|\r\n]+))?\]")


def clean(text):
    if not isinstance(text, str) or not text.strip():
        raise ValueError("missing mod text")
    text = TAG.sub(lambda m: m[2] or m[1], text)
    text = " / ".join(text.splitlines())
    if not text.strip() or re.search(r"[\[\]|\ud800-\udfff]", text):
        raise ValueError(f"invalid mod text: {text!r}")
    return text


def label(classes, names, earlier):
    """Name a row. `earlier` holds the classes of the rows above it, so a
    group missing only those reads "그 외 ..." like upstream's "other weapon"."""
    rest = set(classes)
    parts = []
    for members, name in GROUPS:
        first = min(CLASS_INDEX[item] for item in members)
        present = members & rest
        if members <= rest:
            parts.append((first, name))
        elif len(present) >= 3 and members - rest <= earlier:
            parts.append((first, f"그 외 {name}"))
        elif len(present) >= 3 and len(members - rest) == 1:
            (missing,) = members - rest
            parts.append((first, f"{name}({names[missing]} 제외)"))
        else:
            continue
        rest -= members
    for c in rest:
        parts.append((CLASS_INDEX[c], names[c]))
    return ", ".join(name for _, name in sorted(parts))


def name_field(value, context):
    if (
        not isinstance(value, str) or not value.strip() or value != value.strip()
        or value.startswith(("@", "#")) or re.search(r"[|\r\n\ud800-\udfff]", value)
    ):
        raise ValueError(f"{context}: invalid name {value!r}")
    return value


def collect_families(english, korean, mods):
    if english.keys() != korean.keys():
        raise ValueError(f"mismatched essence keys: {sorted(english.keys() ^ korean.keys())}")
    families = {}
    texts = {}
    for key, essence in korean.items():
        source = english[key]
        if not isinstance(source, dict) or not isinstance(essence, dict):
            raise ValueError(f"{key}: invalid essence")
        name = name_field(source.get("name"), key)
        kind = essence.get("type")
        if not isinstance(kind, dict) or not isinstance(kind.get("is_corruption_only"), bool):
            raise ValueError(f"{key}: invalid corruption flag")
        corruption_only = kind["is_corruption_only"]
        original = source.get("type", kind)
        if not isinstance(original, dict) or original.get("is_corruption_only") is not corruption_only:
            raise ValueError(f"{key}: mismatched corruption flag")
        if corruption_only:
            continue
        tier, sep, family = name.partition(" Essence of ")
        if not sep and source.get("level", 0) == essence.get("level", 0) == 0:
            continue
        if not sep or tier not in TIERS:
            raise ValueError(f"{key}: unknown tier in {name!r}")
        name_field(family, key)
        index = TIERS.index(tier)
        for localized in (source, essence):
            level = localized.get("level", index + 1)
            if type(level) is not int or level != index + 1:
                raise ValueError(f"{key}: {tier} does not match level {level!r}")
        tiers = families.setdefault(family, {})
        if index in tiers:
            raise ValueError(f"{family}: duplicate {tier} tier")
        refs = essence.get("mods")
        if not isinstance(refs, dict):
            raise ValueError(f"{key}: expected mods object")
        if "mods" in source and source["mods"] != refs:
            raise ValueError(f"{key}: mismatched equipment mod references")
        effects = {}
        for item, ref in refs.items():
            if item not in CLASS_INDEX:
                raise ValueError(f"{family}: unknown item class {item}")
            if ref is None:
                continue
            if not isinstance(ref, str) or not isinstance(mods.get(ref), dict):
                raise ValueError(f"{key} {item}: invalid mod reference {ref!r}")
            if ref not in texts:
                try:
                    texts[ref] = clean(mods[ref].get("text"))
                except ValueError as error:
                    raise ValueError(f"{key} {item} {ref}: {error}") from error
            effects[item] = texts[ref]
        if not effects:
            raise ValueError(f"{family}: empty {tier} tier")
        tiers[index] = effects

    if not families:
        raise ValueError("no tiered essences")
    if len({family.lower() for family in families}) != len(families):
        raise ValueError("duplicate essence family ignoring case")
    return families


def build_lines(english, korean, mods, classes):
    families = collect_families(english, korean, mods)
    names = {}
    for item in CLASS_ORDER:
        row = classes.get(item)
        names[item] = name_field(row.get("name") if isinstance(row, dict) else None, item)
    lines = []
    for family in sorted(families):
        tiers = families[family]
        rows = {}
        for c in CLASS_ORDER:
            values = tuple(tiers[t].get(c, "") if t in tiers else "" for t in range(len(TIERS)))
            if any(values):
                rows.setdefault(values, []).append(c)
        lines.append(f"@{family}")
        earlier = set()
        for values, members in rows.items():
            lines.append("|".join([label(members, names, earlier), *values]))
            earlier.update(members)
    return lines


def keep_mod_text(row):
    # Drop weights, tags and stats as each mod is decoded. The outer object maps IDs to records.
    if isinstance(row.get("domain"), str):
        return {"text": row.get("text")}
    return row


def load_table(path, *, object_hook=None):
    try:
        table = json.loads(path.read_bytes().decode("utf-8-sig"), object_hook=object_hook)
    except (OSError, ValueError, RecursionError) as error:
        raise ValueError(f"{path}: {error}") from error
    if not isinstance(table, dict):
        raise ValueError(f"{path}: expected JSON object")
    return table


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: poe1.py <RePoE data directory>")
    data = Path(sys.argv[1])
    try:
        lines = build_lines(
            load_table(data / "essences.json"), load_table(data / "Korean/essences.json"),
            load_table(data / "Korean/mods.json", object_hook=keep_mod_text),
            load_table(data / "Korean/item_classes.json"),
        )
        commit = subprocess.run(
            ["git", "-C", str(data), "log", "-1", "--format=%h (%cs)"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
    print("# PoE1 에센스 장비별 효과. tools/essences/poe1.py로 생성, 직접 고치지 않는다.")
    print("# 출처: RePoE 한국어 추출본(게임 데이터 Grinding Gear Games 소유).")
    print(f"# RePoE 커밋: {commit}")
    print("# @영어 계열 이름, 그 아래 '장비|1등급|...|7등급' (빈 칸은 그 등급에 없음).")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
