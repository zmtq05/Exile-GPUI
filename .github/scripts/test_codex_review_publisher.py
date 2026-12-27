import base64
import copy
import io
import json
import unittest
from datetime import datetime, timezone
from unittest.mock import patch
from urllib.error import HTTPError

import codex_review_publisher as publisher


REPO_PATH = "/repos/zmtq05/Exile-GPUI"
PICKUP_PATH = ".github/workflows/codex-review-outbox.yml"
RUNS = f"{REPO_PATH}/actions/runs/12345"
WORKFLOW = f"{REPO_PATH}/actions/workflows/codex-review-outbox.yml"
OUTBOX_SHA = "a" * 40
WORKFLOW_BLOB = "b" * 40
REQUEST_BLOB = "c" * 40
TREE = f"{REPO_PATH}/git/trees/{OUTBOX_SHA}?recursive=1"
PULL = f"{REPO_PATH}/pulls/27"
HEAD = "d" * 40
BASE_SHA = "f" * 40
BASE_REF = "ux/parent"
LIVE_BASE = f"{REPO_PATH}/git/ref/heads/{BASE_REF}"
STACK_MARKER = f"<!-- dot-pr-review-stack-complete:{HEAD}:{BASE_SHA}:ux%2Fparent -->"
OWNER_ID = 72651387
BOT = "review-test-app[bot]"
MARKER = f"<!-- dot-pr-review-complete:{HEAD} -->"
NOW = datetime(2026, 12, 20, 12, 0, tzinfo=timezone.utc)
PICKUP_BYTES = b"name: Codex review outbox\n"
REPO = {"id": 1485015483, "full_name": "zmtq05/Exile-GPUI", "default_branch": "main"}


class FakeGitHub:
    def __init__(self):
        self.responses = {}
        self.calls = []

    def respond(self, path, *values, method="GET"):
        self.responses[(method, path)] = list(values)

    def open(self, request, timeout):
        self.assert_host(request)
        path = request.full_url.removeprefix("https://api.github.com")
        method = request.get_method()
        content = json.loads(request.data) if request.data is not None else None
        self.calls.append((method, path, request.get_header("Authorization"), content))
        responses = self.responses.get((method, path))
        if not responses:
            raise AssertionError(f"Unexpected {method} {path}")
        value = responses.pop(0)
        if isinstance(value, int):
            raise HTTPError(request.full_url, value, "fake failure", {}, io.BytesIO())
        return io.BytesIO(json.dumps(value).encode())

    def assert_host(self, request):
        if request.host != "api.github.com":
            raise AssertionError(request.host)


def repo_blob(sha, data):
    return {
        "sha": sha,
        "size": len(data),
        "encoding": "base64",
        "content": base64.encodebytes(data).decode(),
    }


class PublisherTests(unittest.TestCase):
    def setUp(self):
        opener = patch.object(publisher, "build_opener", side_effect=lambda *_: self.http)
        opener.start()
        self.addCleanup(opener.stop)
        self.reset_fixtures()

    def reset_fixtures(self):
        self.http = FakeGitHub()
        self.reader = publisher.GitHub("fake-reader")
        self.writer = publisher.GitHub("fake-app")
        self.workflow = {
            "id": 7654,
            "name": "Codex review outbox",
            "path": PICKUP_PATH,
            "state": "active",
        }
        self.run = {
            "id": 12345,
            "name": "Codex review outbox",
            "path": PICKUP_PATH,
            "workflow_id": 7654,
            "head_branch": "review-outbox",
            "head_sha": OUTBOX_SHA,
            "event": "push",
            "status": "completed",
            "conclusion": "success",
            "actor": {"id": OWNER_ID},
            "triggering_actor": {"id": OWNER_ID},
            "run_attempt": 1,
            "created_at": "2026-12-20T11:57:00Z",
            "repository": REPO,
            "head_repository": REPO,
        }
        self.event = {
            "action": "completed",
            "repository": REPO,
            "workflow": self.workflow,
            "workflow_run": self.run,
        }
        self.payload = {
            "version": 1,
            "mode": "publish",
            "request_id": "e" * 32,
            "pr_number": 27,
            "head_sha": HEAD,
            "body": '요약: $(not-a-command)\n```test\n{{ inert }}\n```',
            "comments": [{"path": "crates/ui.rs", "line": 29, "side": "RIGHT", "body": "본문"}],
        }
        self.pr = {
            "number": 27,
            "state": "open",
            "draft": False,
            "head": {"sha": HEAD, "repo": {"full_name": "contributor/fork"}},
            "base": {"ref": "main", "repo": REPO},
        }
        self.http.respond(WORKFLOW, copy.deepcopy(self.workflow))
        self.http.respond(RUNS, copy.deepcopy(self.run))
        self.tree = {
            "truncated": False,
            "tree": [
                {"path": PICKUP_PATH, "sha": WORKFLOW_BLOB, "mode": "100644", "type": "blob"},
                {"path": "review-request.json", "sha": REQUEST_BLOB, "mode": "100644", "type": "blob"},
            ],
        }
        self.http.respond(TREE, self.tree)
        self.http.respond(f"{REPO_PATH}/git/blobs/{WORKFLOW_BLOB}", repo_blob(WORKFLOW_BLOB, PICKUP_BYTES))
        self.serve_payload()
        self.http.respond(PULL, self.pr, self.pr)
        self.http.respond(f"{PULL}/reviews?per_page=100&page=1", [])
        self.http.respond(f"{PULL}/reviews", self.review(), method="POST")

    def serve_payload(self, raw=None):
        if raw is None:
            raw = json.dumps(self.payload, ensure_ascii=False).encode()
        self.http.respond(f"{REPO_PATH}/git/blobs/{REQUEST_BLOB}", repo_blob(REQUEST_BLOB, raw))

    def review(self, *, user=None, state="COMMENTED", head=HEAD, body=MARKER):
        return {
            "id": 42,
            "user": user if user is not None else {"login": BOT, "id": 92, "type": "Bot"},
            "body": body,
            "state": state,
            "commit_id": head,
        }

    def handle(self, **kwargs):
        options = dict(
            reader=self.reader,
            event=self.event,
            producer_id=OWNER_ID,
            pickup_source=PICKUP_BYTES,
            now=NOW,
            enabled=True,
        )
        return publisher.handle_request(**(options | kwargs))

    def publish(self, operation="publish", slug="review-test-app", installation_id="7111", **kwargs):
        app = publisher.AppSession(self.writer, operation, BOT, 7111, slug, installation_id)
        return self.handle(app=app, **kwargs)

    def posts(self):
        return [call for call in self.http.calls if call[0] == "POST"]

    def stack(self):
        self.payload.update(version=2, base_ref=BASE_REF, base_sha=BASE_SHA)
        self.pr["head"]["repo"] = REPO
        self.pr["base"] = {"ref": BASE_REF, "sha": BASE_SHA, "repo": REPO}
        self.live_base = {
            "ref": f"refs/heads/{BASE_REF}",
            "object": {"type": "commit", "sha": BASE_SHA},
        }
        self.serve_payload()
        self.http.respond(LIVE_BASE, self.live_base, self.live_base)
        self.http.respond(f"{PULL}/reviews", self.review(body=STACK_MARKER), method="POST")

    def test_stack_requires_exact_live_base_and_posts_distinct_marker(self):
        self.stack()
        result = self.publish()
        self.assertEqual((result.decision, result.review_id), ("posted", 42))
        self.assertEqual(self.posts(), [
            ("POST", f"{PULL}/reviews", "Bearer fake-app", {
                "commit_id": HEAD,
                "body": self.payload["body"] + "\n\n" + STACK_MARKER,
                "event": "COMMENT",
                "comments": self.payload["comments"],
            }),
        ])
        checks = [call[:3] for call in self.http.calls if call[1] in (PULL, LIVE_BASE)]
        self.assertEqual(checks, [
            ("GET", PULL, "Bearer fake-reader"),
            ("GET", LIVE_BASE, "Bearer fake-reader"),
            ("GET", PULL, "Bearer fake-reader"),
            ("GET", LIVE_BASE, "Bearer fake-reader"),
        ])
        self.assertEqual(self.http.calls[-2][:3], ("GET", LIVE_BASE, "Bearer fake-reader"))

    def test_stack_rejects_stale_or_foreign_pr_at_both_checks(self):
        for update in (
            {"draft": True},
            {"state": "closed"},
            {"head": {"sha": HEAD, "repo": REPO | {"id": 99}}},
            {"head": {"sha": "0" * 40, "repo": REPO}},
            {"base": {"ref": "main", "sha": BASE_SHA, "repo": REPO}},
            {"base": {"ref": BASE_REF, "sha": "0" * 40, "repo": REPO}},
            {"base": {"ref": BASE_REF, "sha": BASE_SHA, "repo": REPO | {"id": 99}}},
            {"base": {"ref": "ux/other", "sha": BASE_SHA, "repo": REPO}},
        ):
            for final in (False, True):
                with self.subTest(update=update, final=final):
                    self.reset_fixtures()
                    self.stack()
                    invalid = self.pr | update
                    self.http.respond(PULL, *([self.pr, invalid] if final else [invalid]))
                    with self.assertRaises(publisher.Rejected):
                        self.publish()
                    self.assertEqual(self.posts(), [])

    def test_stack_rejects_stale_deleted_or_wrong_live_ref_at_both_checks(self):
        for invalid in (
            {"ref": f"refs/heads/{BASE_REF}", "object": {"type": "commit", "sha": "0" * 40}},
            {"ref": "refs/heads/ux/other", "object": {"type": "commit", "sha": BASE_SHA}},
            {"ref": f"refs/heads/{BASE_REF}", "object": {"type": "tag", "sha": BASE_SHA}},
            404,
        ):
            for final in (False, True):
                with self.subTest(invalid=invalid, final=final):
                    self.reset_fixtures()
                    self.stack()
                    self.http.respond(LIVE_BASE, *([self.live_base, invalid] if final else [invalid]))
                    with self.assertRaises(publisher.Rejected):
                        self.publish()
                    self.assertEqual(self.posts(), [])

    def test_stack_completion_is_scoped_and_does_not_block_same_head_main_review(self):
        self.stack()
        self.http.respond(f"{PULL}/reviews?per_page=100&page=1", [
            self.review(body=MARKER),
            self.review(body=STACK_MARKER.replace(BASE_SHA, "0" * 40)),
            self.review(body=STACK_MARKER.replace("ux%2Fparent", "ux%2Fother")),
        ])
        self.assertEqual(self.publish().decision, "posted")

        self.reset_fixtures()
        self.stack()
        self.http.respond(f"{PULL}/reviews?per_page=100&page=1", [self.review(body=STACK_MARKER)])
        self.assertEqual(self.publish().decision, "duplicate")
        self.assertEqual(self.posts(), [])

        self.reset_fixtures()
        self.http.respond(f"{PULL}/reviews?per_page=100&page=1", [self.review(body=STACK_MARKER)])
        self.assertEqual(self.publish().decision, "posted")
        self.assertEqual(self.posts()[0][3]["body"], self.payload["body"] + "\n\n" + MARKER)

    def test_stack_schema_rejects_reserved_or_invalid_refs_and_mixed_versions(self):
        for update in (
            {"base_ref": "main"},
            {"base_ref": "review-outbox"},
            {"base_ref": "../ux/parent"},
            {"base_ref": "ux//parent"},
            {"base_ref": "ux/parent?query"},
            {"base_ref": "ux/.hidden"},
            {"base_sha": BASE_SHA.upper()},
            {"base_sha": None},
            {"version": 1},
            {"unexpected": True},
        ):
            with self.subTest(update=update):
                self.reset_fixtures()
                self.stack()
                self.payload.update(update)
                self.serve_payload()
                with self.assertRaises(publisher.Rejected):
                    self.publish()
                self.assertFalse(any(path.startswith(PULL) for _, path, _, _ in self.http.calls))
                self.assertEqual(self.posts(), [])

        self.reset_fixtures()
        self.stack()
        del self.payload["base_sha"]
        self.serve_payload()
        with self.assertRaises(publisher.Rejected):
            self.publish()
        self.assertEqual(self.posts(), [])

    def test_stack_ref_is_escaped_in_lookup_and_marker(self):
        self.stack()
        ref = "ux/feature#1%25"
        encoded = "ux%2Ffeature%231%2525"
        marker = f"<!-- dot-pr-review-stack-complete:{HEAD}:{BASE_SHA}:{encoded} -->"
        self.payload["base_ref"] = ref
        self.pr["base"]["ref"] = ref
        self.serve_payload()
        self.live_base["ref"] = f"refs/heads/{ref}"
        self.http.respond(f"{REPO_PATH}/git/ref/heads/ux/feature%231%2525", self.live_base, self.live_base)
        self.http.respond(f"{PULL}/reviews", self.review(body=marker), method="POST")
        self.assertEqual(self.publish().decision, "posted")
        self.assertEqual(self.posts()[0][3]["body"], self.payload["body"] + "\n\n" + marker)

    def test_stack_validate_and_verify_app_do_not_post(self):
        for mode, decision in (("validate", "validated"), ("verify-app", "verify-ready")):
            with self.subTest(mode=mode):
                self.reset_fixtures()
                self.stack()
                self.payload["mode"] = mode
                self.serve_payload()
                self.assertEqual(self.handle(enabled=False).decision, decision)
                self.assertEqual(self.posts(), [])

    def test_validated_and_disabled_requests_do_not_write(self):
        for mode, enabled, decision in (
            ("validate", True, "validated"),
            ("publish", False, "disabled"),
            ("publish", True, "ready"),
        ):
            with self.subTest(mode=mode, enabled=enabled):
                self.reset_fixtures()
                self.payload["mode"] = mode
                self.serve_payload()
                run = self.publish if decision == "disabled" else self.handle
                result = run(enabled=enabled)
                self.assertEqual(result.decision, decision)
                self.assertEqual(self.posts(), [])

    def test_verify_app_scope_with_live_publishing_disabled(self):
        self.payload["mode"] = "verify-app"
        self.serve_payload()
        self.assertEqual(self.handle(enabled=False).decision, "verify-ready")
        self.assertFalse(any(call[2] == "Bearer fake-app" for call in self.http.calls))

        self.reset_fixtures()
        self.payload["mode"] = "verify-app"
        self.serve_payload()
        self.http.respond("/installation/repositories", {"total_count": 1, "repositories": [REPO]})
        result = self.publish(operation="verify-app", enabled=False)
        self.assertEqual((result.decision, result.review_id), ("app-verified", None))
        self.assertEqual(
            [call for call in self.http.calls if call[2] == "Bearer fake-app"],
            [("GET", "/installation/repositories", "Bearer fake-app", None)],
        )
        self.assertEqual(self.posts(), [])

    def test_verify_app_rejects_unexpected_repository_scope_and_cannot_publish(self):
        for repositories in ([], [REPO | {"id": 5}], [REPO, REPO | {"id": 5}]):
            with self.subTest(repositories=repositories):
                self.reset_fixtures()
                self.payload["mode"] = "verify-app"
                self.serve_payload()
                self.http.respond(
                    "/installation/repositories",
                    {"total_count": len(repositories), "repositories": repositories},
                )
                with self.assertRaises(publisher.Rejected):
                    self.publish(operation="verify-app", enabled=False)
                self.assertEqual(self.posts(), [])

        self.reset_fixtures()
        with self.assertRaisesRegex(publisher.Rejected, "operation does not match"):
            self.publish(operation="verify-app", enabled=True)
        self.assertFalse(any(call[2] == "Bearer fake-app" for call in self.http.calls))

    def test_only_comment_on_exact_head_and_keep_payload_as_data(self):
        result = self.publish()
        self.assertEqual((result.decision, result.review_id), ("posted", 42))
        self.assertEqual(self.posts(), [
            ("POST", f"{PULL}/reviews", "Bearer fake-app", {
                "commit_id": HEAD,
                "body": self.payload["body"] + "\n\n" + MARKER,
                "event": "COMMENT",
                "comments": self.payload["comments"],
            }),
        ])
        self.assertEqual(self.http.calls[-2][:3], ("GET", PULL, "Bearer fake-reader"))

    def test_accepts_run_path_with_exact_outbox_ref_suffix(self):
        for ref in ("review-outbox", "refs/heads/review-outbox"):
            with self.subTest(ref=ref):
                self.reset_fixtures()
                self.run["path"] = f"{PICKUP_PATH}@{ref}"
                self.http.respond(RUNS, self.run)
                self.assertEqual(self.handle().decision, "ready")

    def test_rejects_wrong_event_repository_and_pickup_provenance(self):
        for target, key, value in (
            ("event", "action", "requested"),
            ("event", "repository", REPO | {"id": 999}),
            ("run", "repository", REPO | {"id": 999}),
            ("run", "head_repository", REPO | {"full_name": "attacker/fork"}),
            ("run", "head_branch", "main"),
            ("run", "head_sha", "review-outbox"),
            ("run", "event", "workflow_dispatch"),
            ("run", "conclusion", "failure"),
            ("run", "name", "Alternate workflow"),
            ("run", "path", ".github/workflows/other.yml"),
            ("run", "path", f"{PICKUP_PATH}@refs/heads/main"),
            ("run", "workflow_id", 999),
            ("run", "actor", {"id": 999, "login": "zmtq05"}),
            ("run", "triggering_actor", {"id": 999, "login": "zmtq05"}),
            ("run", "created_at", "2026-12-20T10:00:00Z"),
            ("run", "created_at", "2026-12-20T12:01:00Z"),
            ("workflow", "path", ".github/workflows/other.yml"),
        ):
            with self.subTest(target=target, key=key, value=value):
                self.reset_fixtures()
                getattr(self, target)[key] = value
                with self.assertRaises(publisher.Rejected):
                    self.publish()
                self.assertEqual(self.http.calls, [])

    def test_rejects_mismatch_with_live_workflow_run_or_pickup_blob(self):
        for path, value in (
            (WORKFLOW, self.workflow | {"id": 999}),
            (RUNS, self.run | {"run_attempt": 2}),
            (f"{REPO_PATH}/git/blobs/{WORKFLOW_BLOB}", repo_blob(WORKFLOW_BLOB, b"modified pickup")),
        ):
            with self.subTest(path=path):
                self.reset_fixtures()
                self.http.respond(path, value)
                with self.assertRaises(publisher.Rejected):
                    self.publish()
                self.assertEqual(self.posts(), [])

    def test_rejects_invalid_schema_and_reserved_markers(self):
        for key, value in (
            ("event", "APPROVE"),
            ("repo", "attacker/other"),
            ("mode", "overwrite"),
            ("version", True),
            ("request_id", "attempt-1"),
            ("pr_number", True),
            ("head_sha", HEAD.upper()),
            ("body", " "),
            ("body", "contains\x00null"),
            ("body", MARKER),
            ("body", "x" * 16385),
            ("comments", [{"path": "../settings.yml", "line": 1, "side": "RIGHT", "body": "text"}]),
            ("comments", [{"path": "settings.yml", "line": 1, "side": "LEFT", "body": "text"}]),
            ("comments", [{"path": "settings.yml", "line": True, "side": "RIGHT", "body": "text"}]),
            ("comments", [{"path": "settings.yml", "line": 1, "side": "RIGHT", "body": MARKER}]),
        ):
            with self.subTest(key=key, value=str(value)[:30]):
                self.reset_fixtures()
                self.payload[key] = value
                self.serve_payload()
                with self.assertRaises(publisher.Rejected):
                    self.publish()
                self.assertFalse(any(path.startswith(PULL) for _, path, _, _ in self.http.calls))
                self.assertEqual(self.posts(), [])

    def test_rejects_duplicate_json_keys_and_symlink_payload(self):
        raw = json.dumps(self.payload).replace('{"version": 1', '{"version": 9, "version": 1')
        self.serve_payload(raw.encode())
        with self.assertRaises(publisher.Rejected):
            self.publish()
        self.reset_fixtures()
        self.tree["tree"][1]["mode"] = "120000"
        with self.assertRaises(publisher.Rejected):
            self.publish()
        self.assertEqual(self.posts(), [])

    def test_rejects_ineligible_pr_at_preflight_and_final_check(self):
        for update in (
            {"draft": True},
            {"state": "closed"},
            {"head": {"sha": "0" * 40}},
            {"base": {"ref": "review-outbox", "repo": REPO}},
            {"base": {"ref": "main", "repo": REPO | {"id": 99}}},
            {"number": 28},
        ):
            for final in (False, True):
                with self.subTest(update=update, final=final):
                    self.reset_fixtures()
                    invalid_pr = self.pr | update
                    if final:
                        self.http.respond(PULL, self.pr, invalid_pr)
                    else:
                        self.http.respond(PULL, invalid_pr)
                    with self.assertRaises(publisher.Rejected):
                        self.publish()
                    self.assertEqual(self.posts(), [])

    def test_deduplicates_later_page_for_legacy_or_app_identity(self):
        for user in ({"id": OWNER_ID, "type": "User"}, {"login": BOT, "type": "Bot"}):
            with self.subTest(user=user):
                self.reset_fixtures()
                self.http.respond(
                    f"{PULL}/reviews?per_page=100&page=1",
                    [self.review(user={"id": 999, "login": "other", "type": "User"})] * 100,
                )
                self.http.respond(f"{PULL}/reviews?per_page=100&page=2", [self.review(user=user)])
                self.assertEqual(self.publish().decision, "duplicate")
                self.assertEqual(self.posts(), [])

    def test_does_not_deduplicate_nonmatching_review_and_no_retry_on_http_failure(self):
        self.http.respond(f"{PULL}/reviews?per_page=100&page=1", [
            self.review(head="0" * 40),
            self.review(state="APPROVED"),
            self.review(body="quoted " + MARKER),
            self.review(user={"id": 999, "type": "User", "login": BOT}),
        ])
        self.http.respond(f"{PULL}/reviews", 422, method="POST")
        with self.assertRaises(publisher.Rejected):
            self.publish()
        self.assertEqual(len(self.posts()), 1)

    def test_mismatched_minted_app_identity_never_posts(self):
        for identity in ({"slug": "different-app"}, {"installation_id": "123"}):
            with self.subTest(identity=identity):
                self.reset_fixtures()
                with self.assertRaises(publisher.Rejected):
                    self.publish(**identity)
                self.assertEqual(self.posts(), [])


if __name__ == "__main__":
    unittest.main()
