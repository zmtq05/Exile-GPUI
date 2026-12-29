from io import BytesIO
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlsplit

from build_mirror import FETCH_TYPES, build_game, main


INDEX = '{"economyLeagues":[{"name":"A & B","displayName":"Active"}]}'
BODY = '{"core":{"primary":"chaos"},"lines":[{"id":"orb","primaryValue":2}]}'


def fetch(url):
    return INDEX if url.endswith("/index-state") else BODY


class MirrorTests(unittest.TestCase):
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
