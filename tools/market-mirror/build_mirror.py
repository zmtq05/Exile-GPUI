"""poe.ninja의 리그와 시세 원문을 게임별 JSON으로 모은다."""

from collections.abc import Callable
import json
import math
import os
from pathlib import Path
import re
import time
from urllib.parse import urlencode


MIRROR_SIZE_LIMIT = 16 * 1024 * 1024
SURROGATE = re.compile(r"[\ud800-\udfff]")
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


def unique_fields(pairs):
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise ValueError("중복 JSON 필드")
    return fields


def invalid_number(token):
    raise ValueError(f"잘못된 JSON 숫자: {token}")


# 응답의 숫자는 정수 표기도 float로 읽는다. 이전 파일의 시각과 버전은 정수로 따로 읽는다.
RESPONSE_DECODER = json.JSONDecoder(
    parse_int=float, parse_constant=invalid_number, object_pairs_hook=unique_fields,
)


def response_object(body: str) -> dict:
    if not isinstance(body, str) or (not body.isascii() and SURROGATE.search(body)):
        raise ValueError("응답 본문은 UTF-8 문자열이어야 합니다")
    try:
        data = RESPONSE_DECODER.decode(body)
    except RecursionError as error:
        raise ValueError("JSON 중첩이 너무 깊습니다") from error
    if not isinstance(data, dict):
        raise ValueError("JSON 객체가 필요합니다")
    return data


def has_text(value) -> bool:
    return isinstance(value, str) and bool(value.strip()) and (value.isascii() or not SURROGATE.search(value))


def league_names(body: str) -> list[str]:
    leagues = response_object(body).get("economyLeagues")
    if not isinstance(leagues, list) or not leagues:
        raise ValueError("빈 리그 목록")
    for league in leagues:
        if not isinstance(league, dict) or not has_text(league.get("name")) or not has_text(league.get("displayName")):
            raise ValueError("잘못된 리그 정보")
    return list(dict.fromkeys(league["name"] for league in leagues))


def check_number(value) -> None:
    if type(value) is not float or not math.isfinite(value) or value < 0:
        raise ValueError("잘못된 시세 값")


def check_overview(body: str, game: str | None = None) -> None:
    data = response_object(body)
    core = data.get("core")
    if not isinstance(core, dict) or not has_text(core.get("primary")) or not isinstance(core.get("rates", {}), dict):
        raise ValueError("잘못된 기준 화폐")
    rates = core.get("rates", {})
    for unit, rate in rates.items():
        if not has_text(unit):
            raise ValueError("잘못된 환율 단위")
        check_number(rate)
    # parse_overview는 PoE1에서 엑잘을 표시하지 않는다. 가장 작은 환율로도
    # 오버플로하면 변환 가능한 표시 단위가 하나도 없다.
    units = ("chaos", "divine") if game == "poe1" else ("chaos", "divine", "exalted")
    factor = 1
    if core["primary"] not in units:
        factor = min((rates[u] for u in units if rates.get(u, 0) > 0), default=0)
        if not factor:
            raise ValueError("표시할 수 있는 환율 단위가 없습니다")
    items = data.get("items", [])
    if not isinstance(items, list):
        raise ValueError("잘못된 아이템 목록")
    item_ids = set()
    for item in items:
        if (
            not isinstance(item, dict) or not has_text(item.get("id"))
            or not has_text(item.get("name")) or item["id"] in item_ids
        ):
            raise ValueError("잘못된 아이템")
        item_ids.add(item["id"])
    lines = data.get("lines")
    if not isinstance(lines, list) or not lines:
        raise ValueError("빈 시세 목록")
    line_ids = set()
    for line in lines:
        if not isinstance(line, dict) or not has_text(line.get("id")) or line["id"] in line_ids:
            raise ValueError("잘못된 시세 식별자")
        line_ids.add(line["id"])
        check_number(line.get("primaryValue"))
        if not math.isfinite(line["primaryValue"] * factor):
            raise ValueError("환산 가능한 시세 값이 없습니다")
        sparkline = line.get("sparkline")
        if sparkline is None:
            continue
        if not isinstance(sparkline, dict):
            raise ValueError("잘못된 추세")
        trend = sparkline.get("data")
        if trend is None:
            continue
        if not isinstance(trend, list):
            raise ValueError("잘못된 추세")
        for value in trend:
            if value is not None and (type(value) is not float or not math.isfinite(value)):
                raise ValueError("잘못된 시세 값")


def valid_timestamp(value) -> bool:
    return type(value) is int and 0 <= value < 2**64


def utf8_size(text: str) -> int:
    return len(text) if text.isascii() else len(text.encode("utf-8"))


def check_size(game: str, size: int) -> None:
    if size >= MIRROR_SIZE_LIMIT:
        raise ValueError(f"{game}: 미러 파일은 16 MiB 미만이어야 합니다 ({size}바이트)")


def check_entry(game: str, entry: dict) -> None:
    if not isinstance(entry, dict) or not valid_timestamp(entry.get("fetched_at")):
        raise ValueError(f"{game}: 잘못된 시세 수집 시각")
    check_overview(entry.get("body"), game)


def check_groups(game: str, leagues: dict) -> None:
    """배포 단계에서 갱신 없이 복사한 이전 파일도 같은 기준으로 검사한다."""
    if not isinstance(leagues, dict) or not leagues or not all(
        has_text(name) and isinstance(entries, dict) and entries for name, entries in leagues.items()
    ):
        raise ValueError(f"{game}: 빈 시세 묶음")
    for entries in leagues.values():
        for kind, entry in entries.items():
            if not has_text(kind):
                raise ValueError(f"{game}: 잘못된 시세 종류")
            check_entry(game, entry)


def build_game(game: str, fetcher: Callable[[str], str], *, previous=None, max_leagues=4):
    # 결과만 확인하는 워크플로에서는 HTTP 모듈을 불러오지 않는다.
    from http.client import HTTPException

    if game not in FETCH_TYPES or type(max_leagues) is not int or max_leagues < 1:
        raise ValueError("게임 종류 또는 최대 리그 수가 잘못됐습니다")
    if (
        not isinstance(previous, dict)
        or previous.get("game") != game
        or type(previous.get("format_version")) is not int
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
    except (OSError, HTTPException, ValueError, KeyError, TypeError) as error:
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
    # 응답 원문만으로도 한도를 넘으면 나머지 종류를 받기 전에 멈춘다.
    raw_bytes = utf8_size(index)
    check_size(game, raw_bytes)
    for name in names[:max_leagues]:
        old = previous.get("leagues", {}).get(name, {})
        entries = {}
        for kind in FETCH_TYPES[game]:
            query = urlencode({"league": name, "type": kind})
            try:
                body = fetcher(f"{base}/economy/exchange/current/overview?{query}")
                check_overview(body, game)
                entries[kind] = {"fetched_at": int(time.time()), "body": body}
            except (OSError, HTTPException, ValueError, KeyError, TypeError) as error:
                print(f"{game} {name} {kind}: {error}")
                entry = old.get(kind) if isinstance(old, dict) else None
                try:
                    check_entry(game, entry)
                except ValueError:
                    continue
                entries[kind] = {"fetched_at": entry["fetched_at"], "body": entry["body"]}
            raw_bytes += utf8_size(entries[kind]["body"])
            check_size(game, raw_bytes)
        if entries:
            leagues[name] = entries

    if not leagues:
        raise ValueError(f"{game}: 빈 시세 묶음")
    return {
        "format_version": 1,
        "game": game,
        "generated_at": int(time.time()),
        "index_fetched_at": index_fetched_at,
        "index_state": index,
        "leagues": leagues,
    }


def content_length(headers) -> int | None:
    lengths = set()
    for key, value in headers.items():
        if key.lower() != "content-length":
            continue
        for field in value.split(","):
            digits = field.strip(" \t")
            if not digits.isascii() or not digits.isdecimal():
                raise ValueError("잘못된 Content-Length")
            lengths.add(int(digits))
    if len(lengths) > 1:
        raise ValueError("서로 다른 Content-Length")
    return next(iter(lengths), None)


def read_limited(source, label: str, expected: int | None = None) -> str:
    if expected is not None:
        check_size(label, expected)
    data = source.read(MIRROR_SIZE_LIMIT)
    check_size(label, len(data))
    if expected is not None and len(data) != expected:
        raise ValueError(f"{label}: 응답 길이가 Content-Length와 다릅니다")
    return data.decode("utf-8")


def write_mirror(path: Path, mirror: dict) -> None:
    from tempfile import NamedTemporaryFile

    encoder = json.JSONEncoder(ensure_ascii=False, allow_nan=False)
    output = NamedTemporaryFile(dir=path.parent, prefix=f".{path.name}.", delete=False)
    temp = Path(output.name)
    try:
        with output:
            game = path.stem
            size = 0
            for part in encoder.iterencode(mirror):
                chunk = part.encode("utf-8")
                size += len(chunk)
                check_size(game, size)
                output.write(chunk)
            output.flush()
            os.fsync(output.fileno())
        temp.replace(path)
    finally:
        temp.unlink(missing_ok=True)


def main():
    import argparse
    from urllib.request import Request, urlopen

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", choices=["all", *FETCH_TYPES], default="all")
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--max-leagues", type=int, default=4)
    parser.add_argument("--timeout", type=float, default=15)
    args = parser.parse_args()
    if args.max_leagues < 1 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("--max-leagues와 --timeout은 양수여야 합니다")

    def fetch(url):
        request = Request(url, headers={"User-Agent": "Exile-GPUI/market-mirror"})
        with urlopen(request, timeout=args.timeout) as response:
            status = getattr(response, "status", 200)
            if status != 200:
                raise ValueError(f"HTTP {status}")
            length = content_length(getattr(response, "headers", {}))
            return read_limited(response, "poe.ninja", length)

    args.out_dir.mkdir(parents=True, exist_ok=True)
    for game in FETCH_TYPES if args.game == "all" else [args.game]:
        filename = f"{game}.json"
        previous = None
        if args.previous:
            try:
                with (args.previous / filename).open("rb") as source:
                    previous = json.loads(
                        read_limited(source, game), object_pairs_hook=unique_fields, parse_constant=invalid_number,
                    )
            except (OSError, ValueError, RecursionError) as error:
                print(f"{filename}: {error}")
        mirror = build_game(game, fetch, previous=previous, max_leagues=args.max_leagues)
        if mirror is not None:
            write_mirror(args.out_dir / filename, mirror)


if __name__ == "__main__":
    main()
