"""poe.ninja의 리그와 시세 원문을 게임별 JSON으로 모은다."""

import argparse
import json
from pathlib import Path
import time
from typing import Callable
from urllib.parse import urlencode
from urllib.request import Request, urlopen


FETCH_TYPES = {
    "poe1": (
        "AllflameEmber", "Astrolabe", "Currency", "DeliriumOrb", "EnshroudingCrystal",
        "Essence", "Fossil", "Fragment", "Oil", "Resonator",
    ),
    "poe2": (
        "Abyss", "Breach", "Currency", "Delirium", "Essences", "Expedition", "Fragments",
        "Idols", "Ritual", "Runes", "SoulCores", "UncutGems", "Verisium",
    ),
}


def league_names(body: str) -> list[str]:
    leagues = json.loads(body)["economyLeagues"]
    if not isinstance(leagues, list) or not leagues:
        raise ValueError("빈 리그 목록")
    for league in leagues:
        if not isinstance(league["name"], str) or not isinstance(league["displayName"], str):
            raise ValueError("잘못된 리그 정보")
    return [league["name"] for league in leagues]


def check_overview(body: str) -> None:
    data = json.loads(body)
    if not isinstance(data["core"]["primary"], str) or not isinstance(data["lines"], list):
        raise ValueError("잘못된 시세 정보")
    if not data["lines"]:
        raise ValueError("빈 시세 목록")


def valid_timestamp(value) -> bool:
    return type(value) is int and 0 <= value < 2**64


def build_game(game: str, fetcher: Callable[[str], str], *, previous=None, max_leagues=4):
    if (
        not isinstance(previous, dict)
        or previous.get("game") != game
        or previous.get("format_version") != 1
        or not valid_timestamp(previous.get("generated_at"))
        or not isinstance(previous.get("leagues"), dict)
    ):
        previous = {}

    base = f"https://poe.ninja/{game}/api"
    try:
        index = fetcher(f"{base}/data/index-state")
        names = league_names(index)
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"{game} index-state: {error}")
        index = previous.get("index_state")
        try:
            names = league_names(index)
        except (ValueError, KeyError, TypeError):
            return None

    leagues = {}
    for name in names[:max_leagues]:
        old = previous.get("leagues", {}).get(name, {})
        entries = {}
        for kind in FETCH_TYPES[game]:
            query = urlencode({"league": name, "type": kind})
            try:
                body = fetcher(f"{base}/economy/exchange/current/overview?{query}")
                check_overview(body)
                entries[kind] = {"fetched_at": int(time.time()), "body": body}
            except (OSError, ValueError, KeyError, TypeError) as error:
                print(f"{game} {name} {kind}: {error}")
                entry = old.get(kind) if isinstance(old, dict) else None
                if not isinstance(entry, dict) or not valid_timestamp(entry.get("fetched_at")):
                    continue
                try:
                    check_overview(entry["body"])
                except (ValueError, KeyError, TypeError):
                    continue
                entries[kind] = entry
        leagues[name] = entries

    return {
        "format_version": 1,
        "game": game,
        "generated_at": int(time.time()),
        "index_state": index,
        "leagues": leagues,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", choices=["all", *FETCH_TYPES], default="all")
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--max-leagues", type=int, default=4)
    parser.add_argument("--timeout", type=float, default=15)
    args = parser.parse_args()
    if args.max_leagues < 1 or args.timeout <= 0:
        parser.error("--max-leagues와 --timeout은 양수여야 합니다")

    def fetch(url):
        request = Request(url, headers={"User-Agent": "Exile-GPUI/market-mirror"})
        with urlopen(request, timeout=args.timeout) as response:
            return response.read().decode("utf-8")

    args.out_dir.mkdir(parents=True, exist_ok=True)
    for game in FETCH_TYPES if args.game == "all" else [args.game]:
        filename = f"{game}.json"
        previous = None
        if args.previous:
            try:
                previous = json.loads((args.previous / filename).read_text(encoding="utf-8"))
            except (OSError, ValueError) as error:
                print(f"{filename}: {error}")
        mirror = build_game(game, fetch, previous=previous, max_leagues=args.max_leagues)
        if mirror is not None:
            (args.out_dir / filename).write_text(json.dumps(mirror, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
