from contextlib import redirect_stderr
from email.message import Message
from http.client import IncompleteRead
from io import BytesIO, StringIO
import json
from pathlib import Path
import re
from runpy import run_path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlsplit

from build_mirror import (
    FETCH_TYPES, MIRROR_SIZE_LIMIT, build_game, check_groups, check_overview, main, read_limited, valid_timestamp,
)


INDEX = '{"economyLeagues":[{"name":"A & B","displayName":"Active"}]}'
BODY = '{"core":{"primary":"chaos"},"lines":[{"id":"orb","primaryValue":2}]}'


def fetch(url):
    return INDEX if url.endswith("/index-state") else BODY


class Response(BytesIO):
    status = 200

    def __init__(self, url):
        super().__init__(fetch(url).encode())
        self.headers = Message()


def open_response(request, timeout):
    return Response(request.full_url)


class MirrorTests(unittest.TestCase):
    def test_workflow_can_import_and_validate_without_the_http_client(self):
        with patch.dict("sys.modules", {"http.client": None, "urllib.request": None}):
            workflow = run_path(str(Path(__file__).with_name("build_mirror.py")))
            workflow["check_size"]("poe1", len(BODY))
            entries = {"Currency": {"fetched_at": 42, "body": BODY}}
            workflow["check_groups"]("poe1", {"Standard": entries})
            entries["Currency"]["body"] = "{}"
            with self.assertRaises(ValueError):
                workflow["check_groups"]("poe1", {"Standard": entries})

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
            BODY.replace('"lines":', '"items":{},"lines":'),
            BODY.replace(":2", ':2,"sparkline":[]'),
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

    def test_numeric_tokens_are_strict_after_failed_decodes(self):
        template = BODY.replace('"primary":', '"rates":{"divine":%(rate)s},"primary":')
        template = template.replace(":2", ':%(price)s,"sparkline":{"data":[null,-1,%(trend)s]}')
        values = {"rate": "2", "price": "1.25", "trend": "-3e2"}
        good = template % values
        for field in values:
            invalid = ["true", "false", '"1"', "[]", "NaN", "Infinity", "-1e999", "1e999"]
            if field != "trend":
                invalid.extend(["-1", "null"])
            for token in invalid:
                with self.subTest(field=field, token=token), self.assertRaises(ValueError):
                    check_overview(template % (values | {field: token}))
                check_overview(good)
        for bad in [good[:-1], good.replace('"data":', r'"d\u0061ta":[],"data":'), "\ufeff" + good]:
            with self.subTest(body=bad), self.assertRaises(ValueError):
                check_overview(bad)
            check_overview(good)

    def test_decoder_recursion_is_a_validation_error_and_the_next_call_recovers(self):
        # C and pure Python scanners can hit different nesting limits.
        with patch("build_mirror.RESPONSE_DECODER.raw_decode", side_effect=RecursionError):
            with self.assertRaisesRegex(ValueError, "중첩"):
                check_overview(BODY)
        check_overview(BODY)

    def test_quote_needs_a_unit_usable_by_that_game(self):
        for game, primary, rates, usable in [
            ("poe1", "exalted", {}, False), ("poe2", "exalted", {}, True),
            ("poe1", "exalted", {"chaos": 4}, True), ("poe2", "other", {"exalted": 0.1}, True),
            ("poe1", "other", {"divine": 0, "exalted": 1}, False),
            ("poe2", "other", {"chaos": 1e308}, False),
            ("poe2", "other", {"chaos": 1e308, "divine": 1}, True),
        ]:
            body = json.dumps(json.loads(BODY) | {"core": {"primary": primary, "rates": rates}})
            with self.subTest(game=game, primary=primary, rates=rates):
                prior = build_game(game, fetch)
                prices = build_game(game, lambda url: body if url.endswith("type=Currency") else fetch(url),
                                    previous=prior)
                self.assertEqual(prices["leagues"]["A & B"]["Currency"]["body"], body if usable else BODY)

    def test_invalid_utf8_in_unread_fields_only_discards_the_affected_entry(self):
        prior = build_game("poe1", fetch)
        prior["leagues"]["A & B"]["Oil"]["body"] = BODY[:-1] + ',"extra":"\ud800"}'
        prior = json.loads(json.dumps(prior))
        result = build_game("poe1", lambda u: "{}" if u.endswith("type=Oil") else fetch(u), previous=prior)
        self.assertNotIn("Oil", result["leagues"]["A & B"])
        self.assertEqual(result["leagues"]["A & B"]["Currency"]["body"], BODY)
        bad_index = INDEX[:-1] + ',"extra":"\udfff"}'
        recovered = build_game("poe1", lambda u: bad_index if u.endswith("/index-state") else BODY, previous=prior)
        self.assertEqual(recovered["index_state"], INDEX)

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

    def test_preserved_snapshots_are_checked_down_to_each_body_and_timestamp(self):
        entry = {"body": BODY, "fetched_at": 1}
        check_groups("poe1", {"A & B": {"Oil": entry}})
        for kind, invalid in [
            (" ", entry), ("Oil", None), ("Oil", {}), ("Oil", entry | {"fetched_at": True}),
            ("Oil", entry | {"body": "{}"}), ("Oil", entry | {"body": BODY.replace("chaos", "exalted")}),
        ]:
            with self.subTest(kind=kind, invalid=invalid), self.assertRaises(ValueError):
                check_groups("poe1", {"A & B": {"Currency": entry, kind: invalid}})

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
            self.assertEqual(json.loads(path.read_bytes())["index_state"], mirror["index_state"])
            mirror["index_state"] += " "
            with self.assertRaisesRegex(ValueError, "16 MiB"):
                main()
            self.assertEqual(path.stat().st_size, limit - 1)
            self.assertEqual(list(Path(temp).iterdir()), [path])

    def test_cli_rejects_nonfinite_timeout_before_io(self):
        for value in ["nan", "inf", "0", "-2"]:
            with (
                self.subTest(value=value), TemporaryDirectory() as temp,
                patch("sys.argv", ["mirror", "--timeout", value, "--out-dir", temp]),
                patch("urllib.request.urlopen", side_effect=AssertionError("unexpected download")),
                redirect_stderr(StringIO()), self.assertRaises(SystemExit) as error,
            ):
                main()
            self.assertEqual(error.exception.code, 2)

    def test_sync_or_replace_failure_preserves_published_file_and_leaves_no_temps(self):
        for method in ["os.fsync", "pathlib.Path.replace"]:
            with (
                self.subTest(method=method), TemporaryDirectory() as temp,
                patch("sys.argv", ["mirror", "--game", "poe1", "--out-dir", temp]),
                patch("build_mirror.build_game", return_value=build_game("poe1", fetch)),
                patch(method, side_effect=OSError("write interrupted")),
            ):
                path = Path(temp) / "poe1.json"
                path.write_bytes(b"previous")
                with self.assertRaisesRegex(OSError, "interrupted"):
                    main()
                self.assertEqual(path.read_bytes(), b"previous")
                self.assertEqual(list(Path(temp).iterdir()), [path])

    def test_incomplete_http_reads_recover_only_the_failed_entry(self):
        prior = build_game("poe1", fetch)

        def partial(url):
            if url.endswith("type=Oil"):
                raise IncompleteRead(b"partial", 10)
            if url.endswith("/index-state"):
                return INDEX
            return BODY.replace(":2", ":3")

        result = build_game("poe1", partial, previous=prior)
        self.assertEqual(result["leagues"]["A & B"]["Oil"], prior["leagues"]["A & B"]["Oil"])
        self.assertIn(":3", result["leagues"]["A & B"]["Currency"]["body"])

    def test_cli_rejects_conflicting_or_malformed_lengths_before_reading(self):
        size = str(len(BODY))
        invalid = {
            "Oil": [size, str(len(BODY) + 1)],
            "Essence": ["+" + size],
            "Resonator": ["0_" + size],
            "Fossil": [size + ", -1"],
        }

        def open_url(request, timeout):
            kind = parse_qs(urlsplit(request.full_url).query).get("type", [None])[0]
            stream = open_response(request, timeout)
            if kind in invalid:
                stream.read = lambda _: self.fail(f"read before checking length for {kind}")
            for field in invalid.get(kind, [" " + size + "\t", size] if kind else []):
                stream.headers["content-length"] = field
            return stream

        with (
            TemporaryDirectory() as temp, patch("urllib.request.urlopen", side_effect=open_url),
            patch("sys.argv", ["mirror", "--game", "poe1", "--out-dir", temp]),
        ):
            main()
            result = json.loads((Path(temp) / "poe1.json").read_bytes())
            self.assertEqual(set(result["leagues"]["A & B"]), set(FETCH_TYPES["poe1"]) - invalid.keys())

    def test_cli_caps_downloads_and_rejects_partial_http_with_valid_json_prefix(self):
        bounds = []

        class TrackedResponse(Response):
            def read(self, size=-1):
                bounds.append(size)
                return super().read(size)

        def open_url(request, timeout):
            self.assertEqual(timeout, 4.5)
            url = request.full_url
            response = TrackedResponse(url)
            if url.endswith("type=Oil"):
                response.status = 206
            if url.endswith("type=Essence"):
                response.headers = {"Content-Length": str(len(BODY) + 1)}
            if url.endswith("type=Fossil"):
                response.headers = {"Content-Length": str(MIRROR_SIZE_LIMIT)}
            return response

        with (
            TemporaryDirectory() as temp, patch("urllib.request.urlopen", side_effect=open_url),
            patch("sys.argv", ["mirror", "--game", "poe1", "--timeout", "4.5", "--out-dir", temp]),
        ):
            main()
            result = json.loads((Path(temp) / "poe1.json").read_bytes())
            self.assertTrue(bounds)
            self.assertTrue(all(0 < size <= MIRROR_SIZE_LIMIT for size in bounds))
            self.assertEqual(set(result["leagues"]["A & B"]), set(FETCH_TYPES["poe1"]) - {"Oil", "Essence", "Fossil"})

    def test_oversized_unannounced_input_is_not_read_to_eof(self):
        with patch("build_mirror.MIRROR_SIZE_LIMIT", 32):
            stream = BytesIO(b"x" * 1000)
            with self.assertRaises(ValueError):
                read_limited(stream, "response")
            self.assertEqual(stream.tell(), 32)
            self.assertEqual(read_limited(BytesIO(b"a" * 31), "response", 31), "a" * 31)

    def test_aggregate_input_budget_stops_requests_before_serialization(self):
        requests = []

        def count(url):
            requests.append(url)
            return fetch(url)

        with patch("build_mirror.MIRROR_SIZE_LIMIT", len(INDEX) + 2 * len(BODY)):
            with self.assertRaisesRegex(ValueError, "미러 파일"):
                build_game("poe1", count)
        self.assertEqual(len(requests), 3)

    def test_raw_budget_counts_korean_and_supplementary_text_in_utf8_bytes(self):
        index = INDEX.replace("Active", "이번 리그")
        body = BODY.replace("orb", "오브🪙")
        limit = len((index + body).encode("utf-8"))
        for data in (body, BODY):
            with self.subTest(data=data), patch("build_mirror.MIRROR_SIZE_LIMIT", limit):
                calls = []

                def read(url):
                    calls.append(url)
                    return index if url.endswith("/index-state") else data

                with self.assertRaisesRegex(ValueError, "미러 파일"):
                    build_game("poe1", read)
                self.assertEqual(len(calls), 2 if data == body else 3)

    def test_offline_rebuild_with_unchanged_time_preserves_serialized_bytes(self):
        with (
            TemporaryDirectory() as temp, patch("time.time", return_value=123),
            patch("sys.argv", ["mirror", "--game", "poe2", "--previous", temp, "--out-dir", temp]),
            patch("urllib.request.urlopen", side_effect=open_response) as read,
        ):
            path = Path(temp) / "poe2.json"
            main()
            before = path.read_bytes()
            read.side_effect = OSError("offline")
            main()
            self.assertEqual(path.read_bytes(), before)

    def test_corrupt_previous_file_does_not_prevent_a_fresh_snapshot(self):
        for invalid in [b"{", b"\xff", b"[" * 2000 + b"]" * 2000]:
            with (
                self.subTest(prefix=invalid[:8]), TemporaryDirectory() as temp,
                patch("urllib.request.urlopen", side_effect=open_response),
                patch("sys.argv", ["mirror", "--game", "poe1", "--out-dir", temp, "--previous", temp]),
            ):
                path = Path(temp) / "poe1.json"
                path.write_bytes(invalid)
                main()
                self.assertEqual(json.loads(path.read_bytes())["index_state"], INDEX)

    def test_cli_refreshes_one_game_from_previous_files(self):
        with TemporaryDirectory() as temp, patch("urllib.request.urlopen", side_effect=open_response) as open_url:
            previous = Path(temp) / "prev"
            output = Path(temp) / "dist"
            with patch("sys.argv", ["mirror", "--out-dir", str(previous)]), patch("time.time", return_value=100):
                main()
            self.assertEqual({p.name for p in previous.iterdir()}, {"poe1.json", "poe2.json"})

            error_response = HTTPError("https://poe.ninja/", 503, "offline", {}, BytesIO())

            def partial(request, timeout):
                if request.full_url.endswith("type=Oil"):
                    raise error_response
                return open_response(request, timeout)

            open_url.side_effect = partial
            args = ["mirror", "--game", "poe1", "--previous", str(previous), "--out-dir", str(output)]
            with patch("sys.argv", args), patch("time.time", return_value=200):
                main()
            self.assertTrue(error_response.closed)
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
