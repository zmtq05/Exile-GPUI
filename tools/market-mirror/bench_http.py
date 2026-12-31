from contextlib import contextmanager
from io import BytesIO


@contextmanager
def replay_requests(pending, offline):
    def fetch(request, timeout):
        if request.get_header("User-agent") != "Exile-GPUI/market-mirror" or timeout != 15:
            raise AssertionError("unexpected HTTP settings")
        url = request.full_url
        if url not in pending:
            raise AssertionError(f"unexpected or repeated request {url}")
        body = pending.pop(url)
        if offline or body is None:
            raise OSError("missing reply")
        if isinstance(body, str):
            body = body.encode()
        response = BytesIO(body)
        response.status = 200
        response.headers = {"Content-Length": str(len(body))}
        return response

    yield fetch
    if pending:
        raise AssertionError(f"skipped {len(pending)} requests")
