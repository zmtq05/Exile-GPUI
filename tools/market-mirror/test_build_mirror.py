from io import BytesIO
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlsplit

from build_mirror import (
    FETCH_TYPES, build_game, check_groups, check_overview, main, valid_timestamp,
)


INDEX = '{"economyLeagues":[{"name":"A & B","displayName":"Active"}]}'
BODY = '{"core":{"primary":"chaos"},"lines":[{"id":"orb","primaryValue":2}]}'


def fetch(url):
    return INDEX if url.endswith("/index-state") else BODY


class MirrorTests(unittest.TestCase):
    def test_duplicate_leagues_do_not_use_up_quota_or_repeat_requests(self):
        names = ["A & B", "A & B", "리그 + /?#", "Standard"]
        index = json.dumps({"economyLeagues": [
            {"name": name, "displayName": name} for name in names
        ]})
        calls = []

        def record(url):
            if url.endswith("/index-state"):
                return index
            calls.append(parse_qs(urlsplit(url).query)["league"][0])
            return BODY

        result = build_game("poe1", record, max_leagues=2)
        self.assertEqual(result["index_state"], index)
        self.assertEqual(list(result["leagues"]), ["A & B", "리그 + /?#"])
        self.assertEqual(calls, ["A & B"] * len(FETCH_TYPES["poe1"]) + ["리그 + /?#"] * len(FETCH_TYPES["poe1"]))

    def test_bad_index_fields_cannot_replace_a_cached_index(self):
        prior = build_game("poe1", fetch)
        for index in [
            "null", "[]", "{}", "not JSON", INDEX.encode(), INDEX.replace("Active", " "),
            INDEX.replace("A & B", ""), INDEX.replace("A & B", r"\ud800"),
            '{"economyLeagues":[null]}', '{"economyLeagues":[{"name":"Missing"}]}',
        ]:
            with self.subTest(index=index):
                result = build_game("poe1", lambda url: index if url.endswith("/index-state") else BODY, previous=prior)
                self.assertEqual(result["index_state"], INDEX)
                self.assertEqual(result["index_fetched_at"], prior["index_fetched_at"])

    def test_invalid_json_nulls_and_duplicate_data_are_rejected(self):
        for body in [
            "null", "[]", "{}", BODY.encode(), BODY.replace("chaos", " "),
            BODY.replace("orb", " "), BODY.replace("orb", r"\ud800"),
            BODY.replace(":2", ":-1"), BODY.replace(":2", ":1e9999"),
            BODY.replace(":2", ':1,"primaryValue":2'), BODY.replace(":2", ':2,"bad":NaN'),
            BODY.replace(']}', ',{"id":"orb","primaryValue":1}]}'),
            BODY.replace('"primary":', '"rates":{"divine":-1},"primary":'),
            BODY.replace('"lines":', '"items":[{"id":"x","name":""}],"lines":'),
            BODY.replace('"lines":', '"items":[{"id":"x","name":"A"},{"id":"x","name":"B"}],"lines":'),
            BODY.replace('"lines":', '"items":[null],"lines":'),
            BODY.replace('"lines":', '"lines":null,"other":'),
            BODY.replace('"primary":', '"rates":{"":1},"primary":'),
            BODY.replace(":2", ':2,"sparkline":{"data":false}'),
            "[" * 1100 + "]" * 1100,
        ]:
            with self.subTest(body=str(body)[:100]), self.assertRaises(ValueError):
                check_overview(body)

    def test_malformed_prior_index_timestamp_cannot_refresh_the_age(self):
        prior = build_game("poe1", fetch)
        for bad in [True, -1, 2**64, None]:
            with self.subTest(bad=bad):
                self.assertIsNone(build_game("poe1", lambda url: "null", previous=prior | {"index_fetched_at": bad}))

    def test_zero_quotes_and_optional_signed_trends_are_valid(self):
        for sparkline in [None, {}, {"data": None}, {"data": [None, -9.5, 0, 7]}]:
            body = json.loads(BODY)
            body["lines"] = [{"id": "exalted", "primaryValue": 0, "sparkline": sparkline}]
            check_overview(json.dumps(body))

    def test_timestamp_and_format_are_unsigned_integers(self):
        for bad in [-1, 2**64, True, 1.0, "1", None]:
            self.assertFalse(valid_timestamp(bad))
        for good in [0, 2**64 - 1]:
            self.assertTrue(valid_timestamp(good))
        prior = build_game("poe2", fetch)
        for invalid in [True, 1.0, "1", 2]:
            with self.subTest(invalid=invalid):
                result = build_game("poe2", lambda url: "{}", previous=prior | {"format_version": invalid})
                self.assertIsNone(result)

    def test_failed_price_never_reuses_non_string_body_or_unknown_fields(self):
        prior = build_game("poe1", fetch)
        entries = prior["leagues"]["A & B"]
        entries["Oil"]["body"] = BODY.encode()
        entries["Fossil"]["extra"] = "ignored"
        result = build_game("poe1", lambda url: INDEX if url.endswith("/index-state") else "{}", previous=prior)
        kept = result["leagues"]["A & B"]
        self.assertNotIn("Oil", kept)
        self.assertEqual(kept["Fossil"], {"body": BODY, "fetched_at": entries["Fossil"]["fetched_at"]})
        json.dumps(result, ensure_ascii=False, allow_nan=False).encode()

    def test_bad_groups_and_options_fail_before_downloading(self):
        for groups in [None, [{}], {}, {"league": []}, {"": {"Oil": {}}}, {"league": {}}]:
            with self.subTest(groups=groups), self.assertRaises(ValueError):
                check_groups("poe1", groups)
        for game, limit in [("bad", 1), ("poe1", 0), ("poe2", -1), ("poe1", True)]:
            with self.subTest(game=game, limit=limit), self.assertRaises(ValueError):
                build_game(game, lambda url: self.fail(url), max_leagues=limit)

    def test_rejects_game_without_any_prices(self):
        def unavailable(url):
            return INDEX if url.endswith("/index-state") else "{}"

        with self.assertRaisesRegex(ValueError, "시세"):
            build_game("poe1", unavailable)

    def test_keeps_nonempty_leagues_when_another_has_no_prices(self):
        def partial(url):
            if url.endswith("/index-state"):
                return INDEX.replace(']}', ',{"name":"Empty","displayName":"Empty"}]}')
            return "{}" if "league=Empty" in url else BODY

        mirror = build_game("poe1", partial)
        self.assertEqual(list(mirror["leagues"]), ["A & B"])

    def test_cli_limits_serialized_utf8_bytes_before_writing(self):
        mirror = build_game("poe1", fetch)
        mirror["index_state"] = INDEX.replace("Active", "시즌")
        limit = 16 * 1024 * 1024
        size = len(json.dumps(mirror, ensure_ascii=False).encode("utf-8"))
        mirror["index_state"] += " " * (limit - size - 1)
        with (
            TemporaryDirectory() as temp,
            patch("build_mirror.build_game", return_value=mirror),
            patch("sys.argv", ["mirror", "--game", "poe1", "--out-dir", temp]),
        ):
            path = Path(temp) / "poe1.json"
            main()
            self.assertEqual(path.stat().st_size, limit - 1)
            mirror["index_state"] += " "
            with self.assertRaisesRegex(ValueError, "16 MiB"):
                main()
            self.assertEqual(path.stat().st_size, limit - 1)

    def test_cli_refreshes_one_game_from_previous_files(self):
        def offline(request, timeout):
            return BytesIO(fetch(request.full_url).encode())

        with TemporaryDirectory() as temp, patch("build_mirror.urlopen", side_effect=offline) as open_url:
            previous = Path(temp) / "prev"
            output = Path(temp) / "dist"
            with patch("sys.argv", ["mirror", "--out-dir", str(previous)]), patch("time.time", return_value=100):
                main()
            self.assertEqual({p.name for p in previous.iterdir()}, {"poe1.json", "poe2.json"})

            def partial(request, timeout):
                if request.full_url.endswith("type=Oil"):
                    raise HTTPError(request.full_url, 503, "offline", {}, None)
                return offline(request, timeout)

            open_url.side_effect = partial
            args = ["mirror", "--game", "poe1", "--previous", str(previous), "--out-dir", str(output)]
            with patch("sys.argv", args), patch("time.time", return_value=200):
                main()
            self.assertEqual(list(output.iterdir()), [output / "poe1.json"])
            mirror = json.loads((output / "poe1.json").read_text(encoding="utf-8"))
            entries = mirror["leagues"]["A & B"]
            self.assertEqual(entries["Oil"]["fetched_at"], 100)
            self.assertEqual(entries["Currency"]["fetched_at"], 200)

    def test_fresh_games(self):
        for game in ("poe1", "poe2"):
            requests = []

            def record(url):
                requests.append(url)
                return fetch(url)

            with self.subTest(game=game), patch("time.time", return_value=123):
                mirror = json.loads(json.dumps(build_game(game, record)))
                self.assertEqual(mirror, {
                    "format_version": 1,
                    "game": game,
                    "generated_at": 123,
                    "index_fetched_at": 123,
                    "index_state": INDEX,
                    "leagues": {"A & B": {
                        kind: {"fetched_at": 123, "body": BODY} for kind in FETCH_TYPES[game]
                    }},
                })
                self.assertEqual(requests[0], f"https://poe.ninja/{game}/api/data/index-state")
                queries = [parse_qs(urlsplit(url).query) for url in requests[1:]]
                self.assertCountEqual(queries, [
                    {"league": ["A & B"], "type": [kind]} for kind in FETCH_TYPES[game]
                ])

    def test_failed_kind_keeps_original_timestamp(self):
        with patch("time.time", return_value=100):
            prior = build_game("poe1", fetch)

        def partial(url):
            if url.endswith("type=Oil"):
                return "not JSON"
            return fetch(url)

        with patch("time.time", return_value=200):
            result = build_game("poe1", partial, previous=prior)
        entries = result["leagues"]["A & B"]
        self.assertEqual(entries["Oil"], {"body": BODY, "fetched_at": 100})
        self.assertEqual(entries["Currency"]["fetched_at"], 200)

    def test_failed_index_still_refreshes_prices(self):
        with patch("time.time", return_value=100):
            prior = build_game("poe2", fetch)
        del prior["index_fetched_at"]  # 이전 형식

        def offline_index(url):
            if url.endswith("/index-state"):
                raise TimeoutError
            return BODY.replace(":2", ":3")

        for now in (200, 90_000):
            with patch("time.time", return_value=now):
                result = build_game("poe2", offline_index, previous=prior)
            self.assertEqual(result["index_fetched_at"], 100)
            self.assertEqual(result["generated_at"], now)
            prior = result
        self.assertEqual(result["index_state"], INDEX)
        self.assertEqual(result["leagues"]["A & B"]["Runes"]["body"], BODY.replace(":2", ":3"))
        self.assertIsNone(build_game("poe1", offline_index, previous=prior))

    def test_invalid_overview_preserves_prior(self):
        prior = build_game("poe1", fetch)
        for bad in [
            {"lines": [{"id": "orb"}]},
            {"lines": [{"id": 4, "primaryValue": 1}]},
            {"lines": [{"id": "orb", "primaryValue": True}]},
            {"lines": [{"id": "orb", "primaryValue": "3"}]},
            {"lines": [{"id": "orb", "primaryValue": float("nan")}]},
            {"lines": [{"id": "orb", "primaryValue": 1, "sparkline": {"data": ["x"]}}]},
            {"items": [{"id": "orb"}]},
            {"core": {"primary": "chaos", "rates": {"divine": None}}},
        ]:
            with self.subTest(bad=bad):
                def partial(url):
                    return json.dumps(json.loads(BODY) | bad) if url.endswith("type=Oil") else fetch(url)

                result = build_game("poe1", partial, previous=prior)
                self.assertEqual(result["leagues"]["A & B"]["Oil"], prior["leagues"]["A & B"]["Oil"])

    def test_corrupt_prior_entry_does_not_spoil_other_kinds(self):
        prior = build_game("poe1", fetch)
        prior["leagues"]["A & B"]["Oil"]["fetched_at"] = -1

        def offline_prices(url):
            if url.endswith("/index-state"):
                return INDEX
            raise OSError("offline")

        result = build_game("poe1", offline_prices, previous=prior)
        entries = result["leagues"]["A & B"]
        self.assertNotIn("Oil", entries)
        self.assertEqual(entries["Currency"], prior["leagues"]["A & B"]["Currency"])

    def test_matches_rust_fetch_types(self):
        tab = Path(__file__).resolve().parents[2] / "crates/core/src/stash_ninja/tab.rs"
        source = tab.read_text(encoding="utf-8").split("pub fn fetch_types(", 1)[1]
        arms = re.findall(r"Game::(Poe[12]) => match self \{([^}]+)\}", source)
        self.assertEqual(FETCH_TYPES, {
            game.lower(): tuple(sorted(set(re.findall(r'"([^"]+)"', arm))))
            for game, arm in arms
        })
