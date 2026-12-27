import base64
import json
import os
import re
import sys
from dataclasses import dataclass
from datetime import datetime, timedelta, timezone
from pathlib import Path
from typing import Any
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import HTTPRedirectHandler, Request, build_opener


REPOSITORY = "zmtq05/Exile-GPUI"
REPOSITORY_ID = 1485015483
LEGACY_REVIEWER_ID = 72651387
DEFAULT_BRANCH = "main"
OUTBOX_BRANCH = "review-outbox"
PAYLOAD_PATH = "review-request.json"
PICKUP_PATH = Path(".github/workflows/codex-review-outbox.yml")
PICKUP_NAME = "Codex review outbox"
PICKUP_RUN_PATHS = (
    PICKUP_PATH.as_posix(),
    f"{PICKUP_PATH.as_posix()}@{OUTBOX_BRANCH}",
    f"{PICKUP_PATH.as_posix()}@refs/heads/{OUTBOX_BRANCH}",
)
REPO_API = f"/repos/{REPOSITORY}"
MAX_REQUEST_BYTES = 65536
MAX_BODY_BYTES = 16384
MAX_INLINE_BYTES = 4096
MAX_COMMENTS = 20
MAX_RUN_AGE = timedelta(minutes=30)
SHA = re.compile(r"[0-9a-f]{40}")
REQUEST_ID = re.compile(r"[0-9a-f]{32}")
BOT_LOGIN = re.compile(r"[a-z0-9][a-z0-9-]{0,62}\[bot\]")
ID = re.compile(r"[1-9][0-9]{0,19}")
JsonObject = dict[str, Any]


class Rejected(Exception):
    pass


def require(condition, message):
    if not condition:
        raise Rejected(message)


def matches(value, **fields):
    return isinstance(value, dict) and all(value.get(key) == expected for key, expected in fields.items())


def repo_matches(value):
    return matches(value, id=REPOSITORY_ID, full_name=REPOSITORY)


def positive_int(value):
    return type(value) is int and value > 0


def has_format(value, pattern):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class GitHub:
    def __init__(self, token):
        require(bool(token), "Missing GitHub token.")
        self.token = token
        self.opener = build_opener(NoRedirect())

    def request(self, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        request = Request(
            "https://api.github.com" + path,
            data=data,
            headers={
                "Accept": "application/vnd.github+json",
                "Authorization": f"Bearer {self.token}",
                "Content-Type": "application/json",
                "User-Agent": "exile-gpui-review-publisher",
                "X-GitHub-Api-Version": "2026-03-10",
            },
        )
        limit = 4 * 1024 * 1024
        try:
            with self.opener.open(request, timeout=15) as response:
                raw = response.read(limit + 1)
            require(len(raw) <= limit, "GitHub API response exceeds the read limit.")
            return json.loads(raw)
        except HTTPError as error:
            error.close()
            raise Rejected(f"GitHub API returned HTTP {error.code}.") from None
        except (OSError, ValueError, RecursionError):
            raise Rejected("Could not read the GitHub API response.") from None

    def blob(self, sha, limit):
        value = self.request(f"{REPO_API}/git/blobs/{sha}")
        require(
            matches(value, sha=sha, encoding="base64")
            and positive_int(value.get("size"))
            and value["size"] <= limit
            and isinstance(value.get("content"), str),
            "Unexpected outbox blob.",
        )
        try:
            decoded = base64.b64decode(value["content"].replace("\n", ""), validate=True)
        except ValueError:
            raise Rejected("Invalid outbox blob encoding.") from None
        require(len(decoded) == value["size"], "Outbox blob size does not match.")
        return decoded


@dataclass(frozen=True)
class Pickup:
    id: int
    sha: str
    workflow_id: int
    attempt: int
    created_at: datetime


def pickup_from_run(run, producer_id, now):
    require(
        matches(
            run,
            name=PICKUP_NAME,
            head_branch=OUTBOX_BRANCH,
            event="push",
            status="completed",
            conclusion="success",
        )
        and run.get("path") in PICKUP_RUN_PATHS
        and repo_matches(run.get("repository"))
        and repo_matches(run.get("head_repository"))
        and matches(run.get("actor"), id=producer_id)
        and matches(run.get("triggering_actor"), id=producer_id)
        and has_format(run.get("head_sha"), SHA)
        and all(positive_int(run.get(key)) for key in ("id", "workflow_id", "run_attempt")),
        "Pickup run provenance does not match.",
    )
    try:
        created_at = datetime.strptime(run["created_at"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except (KeyError, TypeError, ValueError):
        raise Rejected("Invalid pickup run timestamp.") from None
    require(timedelta(0) <= now - created_at <= MAX_RUN_AGE, "Pickup run is outside the time limit.")
    return Pickup(run["id"], run["head_sha"], run["workflow_id"], run["run_attempt"], created_at)


def verified_pickup(reader, event, producer_id, now):
    require(
        positive_int(producer_id)
        and matches(event, action="completed")
        and repo_matches(event.get("repository"))
        and event["repository"].get("default_branch") == DEFAULT_BRANCH,
        "Publisher event does not match this repository.",
    )
    pickup = pickup_from_run(event.get("workflow_run"), producer_id, now)
    workflow_identity = {
        "id": pickup.workflow_id,
        "name": PICKUP_NAME,
        "path": PICKUP_PATH.as_posix(),
    }
    require(matches(event.get("workflow"), **workflow_identity), "Pickup event names a different workflow.")
    workflow = reader.request(f"{REPO_API}/actions/workflows/{PICKUP_PATH.name}")
    require(matches(workflow, state="active", **workflow_identity), "Registered pickup workflow does not match.")
    live_run = reader.request(f"{REPO_API}/actions/runs/{pickup.id}")
    require(pickup_from_run(live_run, producer_id, now) == pickup, "Pickup run changed.")
    return pickup


def outbox_request(reader, pickup, pickup_source):
    tree = reader.request(f"{REPO_API}/git/trees/{pickup.sha}?recursive=1")
    require(
        isinstance(tree, dict) and tree.get("truncated") is False and isinstance(tree.get("tree"), list),
        "Could not read the complete outbox tree.",
    )
    files = {}
    for path in (PICKUP_PATH.as_posix(), PAYLOAD_PATH):
        entries = [entry for entry in tree["tree"] if matches(entry, path=path)]
        require(
            len(entries) == 1
            and matches(entries[0], type="blob", mode="100644")
            and has_format(entries[0].get("sha"), SHA),
            "Outbox pickup and payload must be regular files.",
        )
        files[path] = entries[0]["sha"]
    require(
        reader.blob(files[PICKUP_PATH.as_posix()], MAX_REQUEST_BYTES) == pickup_source,
        "Outbox pickup differs from the default-branch workflow.",
    )
    return parse_request(reader.blob(files[PAYLOAD_PATH], MAX_REQUEST_BYTES))


@dataclass(frozen=True)
class StackBase:
    ref: str
    sha: str


@dataclass(frozen=True)
class ReviewRequest:
    mode: str
    request_id: str
    number: int
    head_sha: str
    body: str
    comments: tuple[JsonObject, ...]
    stack_base: StackBase | None = None

    @property
    def marker(self):
        if self.stack_base is not None:
            base = self.stack_base
            return f"<!-- dot-pr-review-stack-complete:{self.head_sha}:{base.sha}:{quote(base.ref, safe='')} -->"
        return f"<!-- dot-pr-review-complete:{self.head_sha} -->"

    @property
    def pull(self):
        return f"{REPO_API}/pulls/{self.number}"

    def review(self):
        return {
            "event": "COMMENT",
            "commit_id": self.head_sha,
            "body": f"{self.body.rstrip()}\n\n{self.marker}",
            "comments": self.comments,
        }


def unique_object(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "Review JSON contains duplicate keys.")
    return obj


def valid_text(value, limit):
    return (
        isinstance(value, str)
        and bool(value.strip())
        and len(value.encode()) <= limit
        and "<!--" not in value
        and all(c in "\t\n" or (ord(c) >= 32 and not 127 <= ord(c) <= 159) for c in value)
    )


def valid_path(value):
    return (
        valid_text(value, 1024)
        and not any(c in value for c in "\t\n\\")
        and all(part not in ("", ".", "..") for part in value.split("/"))
    )


def valid_stack_ref(value):
    return (
        valid_path(value)
        and value not in (DEFAULT_BRANCH, OUTBOX_BRANCH, "@")
        and not value.startswith("-")
        and not value.endswith(".")
        and ".." not in value
        and "@{" not in value
        and not any(c.isspace() or c in "~^:?*[" for c in value)
        and all(not part.startswith(".") and not part.endswith(".lock") for part in value.split("/"))
    )


def parse_request(raw):
    require(0 < len(raw) <= MAX_REQUEST_BYTES, "Review payload exceeds the size limit.")
    try:
        payload = json.loads(raw.decode(), object_pairs_hook=unique_object)
        version = payload.get("version") if isinstance(payload, dict) else None
        fields = {"version", "mode", "request_id", "pr_number", "head_sha", "body", "comments"}
        if version == 2:
            fields |= {"base_ref", "base_sha"}
        require(
            isinstance(payload, dict)
            and type(version) is int
            and version in (1, 2)
            and payload.keys() == fields
            and (version == 1 or (
                valid_stack_ref(payload["base_ref"])
                and has_format(payload["base_sha"], SHA)
            ))
            and payload["mode"] in ("validate", "verify-app", "publish")
            and has_format(payload["request_id"], REQUEST_ID)
            and positive_int(payload["pr_number"])
            and payload["pr_number"] < 2**31
            and has_format(payload["head_sha"], SHA)
            and valid_text(payload["body"], MAX_BODY_BYTES)
            and isinstance(payload["comments"], list)
            and len(payload["comments"]) <= MAX_COMMENTS,
            "Invalid review payload schema.",
        )
        for comment in payload["comments"]:
            require(
                isinstance(comment, dict)
                and comment.keys() == {"path", "line", "side", "body"}
                and valid_path(comment["path"])
                and positive_int(comment["line"])
                and comment["line"] < 2**31
                and comment["side"] == "RIGHT"
                and valid_text(comment["body"], MAX_INLINE_BYTES),
                "Invalid inline review comment.",
            )
    except (ValueError, RecursionError):
        raise Rejected("Invalid review JSON.") from None
    return ReviewRequest(
        payload["mode"],
        payload["request_id"],
        payload["pr_number"],
        payload["head_sha"],
        payload["body"],
        tuple(payload["comments"]),
        StackBase(payload["base_ref"], payload["base_sha"]) if version == 2 else None,
    )


def require_current_pr(reader, request):
    pr = reader.request(request.pull)
    stack = request.stack_base
    base_ref = DEFAULT_BRANCH if stack is None else stack.ref
    require(
        matches(pr, number=request.number, state="open")
        and pr.get("draft") is False
        and matches(pr.get("head"), sha=request.head_sha)
        and matches(pr.get("base"), ref=base_ref)
        and repo_matches(pr["base"].get("repo")),
        "PR is not open and ready at the requested HEAD.",
    )
    if stack is not None:
        require(
            repo_matches(pr["head"].get("repo"))
            and matches(pr["base"], sha=stack.sha),
            "Stacked PR is not in this repository at the requested base.",
        )
        live_ref = reader.request(f"{REPO_API}/git/ref/heads/{quote(stack.ref, safe='/')}")
        require(
            matches(live_ref, ref=f"refs/heads/{stack.ref}")
            and matches(live_ref.get("object"), type="commit", sha=stack.sha),
            "Stacked PR base ref moved.",
        )


def has_completion_marker(review, request):
    return (
        matches(review, state="COMMENTED", commit_id=request.head_sha)
        and isinstance(review.get("body"), str)
        and request.marker in review["body"].splitlines()
    )


def already_reviewed(reader, request, bot_login):
    page = 1
    while True:
        reviews = reader.request(f"{request.pull}/reviews?per_page=100&page={page}")
        require(isinstance(reviews, list) and len(reviews) <= 100, "Unexpected review list.")
        for review in reviews:
            if has_completion_marker(review, request) and (
                matches(review.get("user"), id=LEGACY_REVIEWER_ID, type="User")
                or (bot_login and matches(review.get("user"), login=bot_login, type="Bot"))
            ):
                return True
        if len(reviews) < 100:
            return False
        page += 1


@dataclass(frozen=True)
class Receipt:
    decision: str
    pickup: Pickup
    request: ReviewRequest
    review_id: int | None = None


@dataclass(frozen=True)
class AppSession:
    client: GitHub
    operation: str
    login: str
    installation_id: int
    minted_slug: str
    minted_installation_id: str

    def require_identity(self, mode):
        require(
            self.operation == mode and mode in ("verify-app", "publish"),
            "App operation does not match the review request.",
        )
        require(
            has_format(self.login, BOT_LOGIN)
            and f"{self.minted_slug}[bot]" == self.login
            and positive_int(self.installation_id)
            and self.minted_installation_id == str(self.installation_id),
            "Minted App does not match the configured bot and installation.",
        )

    def verify_repository(self):
        listing = self.client.request("/installation/repositories")
        require(
            matches(listing, total_count=1)
            and isinstance(listing.get("repositories"), list)
            and len(listing["repositories"]) == 1
            and repo_matches(listing["repositories"][0]),
            "App token does not have exactly the expected repository scope.",
        )


def handle_request(*, reader, event, producer_id, pickup_source, now, enabled=False, app=None):
    pickup = verified_pickup(reader, event, producer_id, now)
    request = outbox_request(reader, pickup, pickup_source)
    require_current_pr(reader, request)
    if app is not None:
        app.require_identity(request.mode)
    if request.mode == "validate":
        return Receipt("validated", pickup, request)
    if request.mode == "verify-app":
        if app is None:
            return Receipt("verify-ready", pickup, request)
        app.verify_repository()
        return Receipt("app-verified", pickup, request)
    if not enabled:
        return Receipt("disabled", pickup, request)
    if already_reviewed(reader, request, None if app is None else app.login):
        return Receipt("duplicate", pickup, request)
    if app is None:
        return Receipt("ready", pickup, request)

    # GitHub pins a review to commit_id but does not offer an atomic HEAD comparison.
    require_current_pr(reader, request)
    review = app.client.request(f"{request.pull}/reviews", request.review())
    require(
        has_completion_marker(review, request)
        and matches(review.get("user"), login=app.login, type="Bot")
        and positive_int(review.get("id")),
        "Unexpected review receipt. Check the PR before retrying.",
    )
    return Receipt("posted", pickup, request, review["id"])


def config_id(name):
    value = os.environ.get(name, "")
    require(has_format(value, ID), f"{name} must be a positive numeric ID.")
    return int(value)


def app_config():
    config_id("EXILE_REVIEW_APP_ID")
    installation_id = config_id("EXILE_REVIEW_APP_INSTALLATION_ID")
    login = os.environ.get("EXILE_REVIEW_APP_BOT_LOGIN", "")
    require(has_format(login, BOT_LOGIN), "EXILE_REVIEW_APP_BOT_LOGIN must be the App bot login.")
    return login, installation_id


def main():
    try:
        require(len(sys.argv) == 2 and sys.argv[1] in ("validate", "check-app", "app"), "Invalid publisher command.")
        require(
            os.environ.get("GITHUB_EVENT_NAME") == "workflow_run"
            and os.environ.get("GITHUB_REPOSITORY") == REPOSITORY
            and os.environ.get("GITHUB_REPOSITORY_ID") == str(REPOSITORY_ID)
            and os.environ.get("GITHUB_REF") == f"refs/heads/{DEFAULT_BRANCH}",
            "Publisher must run on the default branch of this repository.",
        )
        command = sys.argv[1]
        enabled = os.environ.get("EXILE_REVIEW_PUBLISH_ENABLED") == "true"
        app = None
        if command != "validate":
            operation = os.environ.get("EXILE_REVIEW_OPERATION")
            require(operation in ("verify-app", "publish"), "Invalid App operation.")
            require(operation != "publish" or enabled, "Review publishing is disabled.")
            login, installation_id = app_config()
            if command == "check-app":
                return 0
            app = AppSession(
                GitHub(os.environ.get("EXILE_REVIEW_APP_TOKEN")),
                operation,
                login,
                installation_id,
                os.environ.get("EXILE_REVIEW_MINTED_APP_SLUG", ""),
                os.environ.get("EXILE_REVIEW_MINTED_INSTALLATION_ID", ""),
            )
        receipt = handle_request(
            reader=GitHub(os.environ.get("GH_TOKEN")),
            event=json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes()),
            producer_id=config_id("EXILE_REVIEW_PRODUCER_ID"),
            pickup_source=PICKUP_PATH.read_bytes(),
            now=datetime.now(timezone.utc),
            enabled=enabled,
            app=app,
        )
        print(
            f"{receipt.decision} pickup={receipt.pickup.id} outbox={receipt.pickup.sha} "
            f"request={receipt.request.request_id} pr={receipt.request.number} "
            f"head={receipt.request.head_sha} review={receipt.review_id or '-'}"
        )
        if receipt.decision == "app-verified":
            print(f"App installation={app.installation_id} login={app.login} repo={REPOSITORY}")
        if command == "validate":
            operation = {"ready": "publish", "verify-ready": "verify-app"}.get(receipt.decision, "")
            with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
                output.write(f"operation={operation}\n")
    except Rejected as error:
        print(error, file=sys.stderr)
        return 1
    except (OSError, KeyError, ValueError, RecursionError):
        print("Could not read the publisher configuration or event.", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
