"""poe.ninja의 리그와 시세 원문을 게임별 JSON으로 모은다."""

import argparse
import json
from pathlib import Path
import time
from typing import Callable
from urllib.parse import urlencode
from urllib.request import Request, urlopen


MIRROR_SIZE_LIMIT = 16 * 1024 * 1024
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


def check_number(value) -> None:
    if type(value) not in (int, float) or not -float("inf") < value < float("inf"):
        raise ValueError("잘못된 시세 값")


def check_overview(body: str) -> None:
    data = json.loads(body, parse_int=float)
    core = data["core"]
    if not isinstance(core["primary"], str) or not isinstance(core.get("rates", {}), dict):
        raise ValueError("잘못된 기준 화폐")
    for rate in core.get("rates", {}).values():
        check_number(rate)
    items = data.get("items", [])
    if not isinstance(items, list):
        raise ValueError("잘못된 아이템 목록")
    for item in items:
        if not isinstance(item["id"], str) or not isinstance(item["name"], str):
            raise ValueError("잘못된 아이템")
    if not isinstance(data["lines"], list) or not data["lines"]:
        raise ValueError("빈 시세 목록")
    for line in data["lines"]:
        if not isinstance(line["id"], str) or not line["id"]:
            raise ValueError("잘못된 시세 식별자")
        check_number(line["primaryValue"])
        sparkline = line.get("sparkline")
        if sparkline is not None:
            if not isinstance(sparkline, dict) or not isinstance(sparkline.get("data", []), list):
                raise ValueError("잘못된 추세")
            for value in sparkline.get("data", []):
                if value is not None:
                    check_number(value)


def valid_timestamp(value) -> bool:
    return type(value) is int and 0 <= value < 2**64


def check_size(game: str, size: int) -> None:
    if size >= MIRROR_SIZE_LIMIT:
        raise ValueError(f"{game}: 미러 파일은 16 MiB 미만이어야 합니다 ({size}바이트)")


def check_groups(game: str, leagues: dict) -> None:
    if not leagues or not all(isinstance(entries, dict) and entries for entries in leagues.values()):
        raise ValueError(f"{game}: 빈 시세 묶음")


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
        index_fetched_at = int(time.time())
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"{game} index-state: {error}")
        index = previous.get("index_state")
        try:
            names = league_names(index)
        except (ValueError, KeyError, TypeError):
            return None
        index_fetched_at = previous.get("index_fetched_at", previous["generated_at"])
        if not valid_timestamp(index_fetched_at):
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
        if entries:
            leagues[name] = entries

    check_groups(game, leagues)
    return {
        "format_version": 1,
        "game": game,
        "generated_at": int(time.time()),
        "index_fetched_at": index_fetched_at,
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
            payload = json.dumps(mirror, ensure_ascii=False).encode("utf-8")
            check_size(game, len(payload))
            (args.out_dir / filename).write_bytes(payload)


if __name__ == "__main__":
    main()
