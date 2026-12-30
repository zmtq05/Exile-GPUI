"""Replay anonymous analyze-map-log v1 windows locally with the pinned TLC."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from map_log_windows import EXIT, THIRD, UNSEEDED, SEEDED, Invalid, read_report, require

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
KINDS = {EXIT: "exit", THIRD: "third", UNSEEDED: "unseeded", SEEDED: "seeded"}
MASKS = {EXIT: 1, THIRD: 2, UNSEEDED: 4, SEEDED: 0}
TERMINAL = re.compile(r'^<<"result",\s*' + r'(\d+),\s*' * 7 + r'(\d+)>>$', re.M)


def tla(value):
    """Keys are fixed below. No input field names, paths or free text in TLA+."""
    if value is None:
        return "0"
    if type(value) is bool:
        return str(value).upper()
    if type(value) is int:
        return str(value)
    if type(value) is list:
        return "<<\n" + ",\n".join(map(tla, value)) + "\n>>"
    if type(value) is dict:
        return "[" + ", ".join(f"{k} |-> {tla(v)}" for k, v in value.items()) + "]"
    require(value in ("map", "side", "other", "hideout", "town", "entered", "login",
                      "exit", "third", "unseeded", "seeded"))
    return json.dumps(value)


def encode(window):
    rows = [dict(n=e["n"], kind=e.get("zone", e["kind"]), run=e["run"],
                 fresh=e.get("fresh", False), area=e.get("area_id"), level=e.get("level_id"),
                 seed=e.get("seed_id"), expected=e.get("expected_name_id"),
                 label=e.get("name_id"), renamed=e.get("renamed", False))
            for e in window.span]
    return dict(kind=KINDS[window.match["rule"]], events=rows,
                armedAt=window.pending and window.pending["n"], awaitingRun=window.awaiting_run,
                probeAt=window.probe and window.probe["after"],
                probeRun=window.probe and window.probe["next_map"]["run"],
                extra=window.extra_finish)


def trials(window):
    rule = window.match["rule"]
    if rule == EXIT:
        return [(1, 0, 0), (2, 0, 0)]
    if rule == THIRD:
        return [(a, b, 0) for a in (1, 2) for b in (1, 2, 3) if a != b]
    positions = {0, window.span[0]["n"], window.span[-1]["n"], window.extra_finish}
    if window.probe:
        positions.add(window.probe["after"])
    return [(0, 0, n) for n in sorted(positions)]


def setup(work):
    pin = (ROOT / "tools/check-formal-models.sh").read_text(encoding="utf-8")
    digest = re.search(r"^sha256=([0-9a-f]{64})$", pin, re.M)
    source = Path(os.environ.get("TLA2TOOLS", ROOT / "target/formal-checks/tla2tools.jar"))
    require(source.is_file(), "set TLA2TOOLS to the pinned local jar (offline replay)")
    jar = work / "tla2tools.jar"
    shutil.copyfile(source, jar)
    with jar.open("rb") as f:
        require(digest and hashlib.file_digest(f, "sha256").hexdigest() == digest[1],
                "TLC jar checksum mismatch")
    for source in (ROOT / ".agents/skills/log-campaign-map/spec/LogCampaignMap.tla",
                   HERE / "MapLogTrace.tla", HERE / "MapLogTrace.cfg"):
        shutil.copyfile(source, work / source.name)


def deadlock_location(log, windows):
    # A deadlock state records the number of rows consumed. Return only
    # ordinals from the validated report, never the TLC log or a file path.
    indices = re.findall(r"^/\\ windowNo = (\d+)$", log, re.M)
    positions = re.findall(r"^/\\ pos = (\d+)$", log, re.M)
    if not indices or not positions or not 1 <= int(indices[-1]) <= len(windows):
        return ""
    window = windows[int(indices[-1]) - 1]
    case = f"candidate {window.candidate}" if window.candidate else "seeded control"
    pos = int(positions[-1])
    if pos < len(window.span):
        return f" at {case}, event {window.span[pos]['n']}"
    return f" at {case}, after event {window.span[-1]['n']}"


def run_tlc(work, windows):
    (work / "MapLogWindows.tla").write_text(
        "---- MODULE MapLogWindows ----\nWindows == " + tla(list(map(encode, windows)))
        + "\n====\n", encoding="ascii")
    result = subprocess.run(
        ["java", "-Xmx512m", "-XX:+UseParallelGC", f"-Djava.io.tmpdir={work}",
         "-cp", "tla2tools.jar", "tlc2.TLC", "-workers", "1", "-fp", "0",
         "-config", "MapLogTrace.cfg", "MapLogTrace.tla"],
        cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
    )
    log = result.stdout.decode("utf-8", "replace").replace("\r\n", "\n")
    if result.returncode or "Model checking completed. No error has been found." not in log:
        reason = "model check failed"
        if "Deadlock reached" in log:
            reason = "deadlock" + deadlock_location(log, windows)
        for rule in (*KINDS, "AssumptionsApplied", "LatchRestored"):
            if f"Invariant {rule} is violated" in log:
                reason = f"invariant {rule} violated"
        raise Invalid(f"TLC {reason} (exit {result.returncode})")
    reached = {}
    for marker in TERMINAL.findall(log):
        index, prior, first, second, after, mask, active, origin = map(int, marker)
        key = (index, prior, first, second, after)
        outcome = mask, active, origin
        require(reached.setdefault(key, outcome) == outcome, "ambiguous TLC terminal")
    expected = set()
    for i, window in enumerate(windows, 1):
        starts = {window.awaiting_run or 0}
        if window.compare_isolated:
            starts.add(0)
        expected.update((i, prior, *branch) for prior in starts for branch in trials(window))
    require(reached.keys() == expected, "TLC did not complete exactly the requested hypotheses")
    return reached


def summarize(index, window, reached):
    match = window.match
    rule = match["rule"]
    rows = window.span
    base = rows[0]["run"] - 1
    observed = {k: v for k, v in match.items() if k != "rule"}
    notices = [e for e in rows if e["kind"] == "entered" and e["n"] in match["events"]]
    expected = {e["run"]: e["expected_name_id"] for e in rows if e.get("zone") == "map"}
    if rule == EXIT:
        observed["departure"] = rows[1].get("zone", rows[1]["kind"])
    observed.update(first_run=base + 1, last_run=rows[-1]["run"], length=len(rows),
                    first_fresh=rows[0]["fresh"], notice_events=[e["n"] for e in notices],
                    renamed=[e["renamed"] for e in notices])
    outcomes = []
    for a, b, after in trials(window):
        mask, active, origin = reached[index, window.awaiting_run or 0, a, b, after]
        isolated = reached[index, 0, a, b, after][0] if window.compare_isolated else mask
        require({mask, isolated} <= {0, MASKS[rule]}, "unexpected diagnostic in TLC window")
        origins = [base + r for r in (a, b) if r]
        evidence = [None if expected[r] is None else expected[r] == e["name_id"]
                    for r, e in zip(origins, notices, strict=True)]
        outcome = {
            "assumed": {"origin_runs": origins, "finish_after": after or None},
            "origin_matches_pack": evidence,
            "checked_probe": bool(window.probe and window.probe["after"] == after),
            "violated": mask != 0, "active_run": active or None,
            "model_name_from": base + origin if origin else None,
        }
        if rule in (EXIT, THIRD):
            outcome.update(isolated_violated=isolated != 0, verdict_changed=mask != isolated)
        outcomes.append(outcome)
    restored = {
        "armed_at": window.pending and window.pending["n"],
        "awaiting_before": window.awaiting_run,
        "awaiting_after_first": (window.awaiting_run or rows[0]["run"]) if rows[0]["fresh"] else None,
    }
    return {"candidate": window.candidate, "rule": rule, "observed": observed,
            "prior_notice_pending": window.pending is not None, "restored": restored,
            "hypotheses": outcomes}


def replay(source, candidate=None, finish_after=None):
    data, windows = read_report(source, candidate, finish_after)
    results = []
    if windows:
        with tempfile.TemporaryDirectory(prefix="map-tlc-") as temp:
            work = Path(temp)
            setup(work)
            for offset in range(0, len(windows), 64):
                batch = windows[offset:offset + 64]
                reached = run_tlc(work, batch)
                results.extend(summarize(i, w, reached) for i, w in enumerate(batch, 1))
    return {
        "version": 1, "game": data["game"], "order_match_count": len(data["order_matches"]),
        "oversized_lines": data["oversized_lines"], "trailing_partial": data["trailing_partial"],
        "tlc_trials": sum(len(r["hypotheses"]) for r in results),
        "isolated_trials": sum(len(trials(w)) for w in windows if w.compare_isolated),
        "counterfactual_probe": data["finish_probe"], "results": results,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path, help="anonymous JSON only")
    parser.add_argument("--candidate", type=int, help="1-based order_matches index")
    parser.add_argument("--finish-after", type=int,
                        help="also simulate a click after this event in a selected seedless pair")
    args = parser.parse_args()
    try:
        result = replay(args.report.read_bytes(), args.candidate, args.finish_after)
    except Invalid as error:
        sys.exit(str(error))
    except (ValueError, RecursionError):
        sys.exit("invalid anonymous JSON")
    except OSError:
        sys.exit("cannot read report, prepare TLC, or start Java")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
