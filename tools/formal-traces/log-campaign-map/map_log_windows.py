"""Validate analyze-map-log v1 and bind each candidate to a complete event interval."""

from dataclasses import dataclass
import json

EXIT = "NameOriginAfterTown"
THIRD = "NameOriginAfterThirdGeneration"
UNSEEDED = "FinishedUnseededInstanceNeverReopens"
SEEDED = "FinishedSeededMapNeverReopens"
LIMIT = 2**31 - 1


class Invalid(ValueError):
    """Only fixed messages and validated ordinals may reach the console."""


def require(condition, message="invalid anonymous map-log v1 report"):
    if not condition:
        raise Invalid(message)


def fields(value, keys):
    require(type(value) is dict and value.keys() == set(keys.split()))


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate JSON field")
    return result


def number(value, optional=False):
    require((optional and value is None) or (type(value) is int and 1 <= value <= LIMIT))


def is_map(event):
    return event.get("zone") == "map"


def key(event):
    seed = event["seed_id"]
    return (event["area_id"], seed, event["level_id"] if seed is None else None)


def check_events(report):
    active = None
    previous = None
    opening_level = None
    in_map = False
    labels = {}
    awaiting = None
    before = []
    for n, event in enumerate(report["events"], 1):
        require(type(event) is dict)
        kind = event.get("kind")
        if kind == "generated":
            fields(event, "n run kind zone area_id level_id seed_id expected_name_id fresh")
            require(event["zone"] in ("map", "side", "other", "town", "hideout"))
            number(event["area_id"])
            number(event["level_id"])
            number(event["seed_id"], optional=True)
            expected = event["expected_name_id"]
            number(expected, optional=True)
            require(report["names_loaded"] or expected is None)
            require(labels.setdefault(event["area_id"], expected) == expected)
            require(type(event["fresh"]) is bool)
            if is_map(event):
                if event["fresh"]:
                    require(previous is None or key(previous) != key(event))
                    active = (active or 0) + 1
                    opening_level = event["level_id"]
                else:
                    require(previous is not None)
                    # A retained run updates its key, not its opening level.
                    # Opaque area IDs hide whether a PoE1 room is in a sanctum.
                    room = (report["game"] == "poe1" and in_map
                            and previous["area_id"] == event["area_id"]
                            and opening_level == event["level_id"]
                            and previous["seed_id"] is not None and event["seed_id"] is not None)
                    require(key(previous) == key(event) or room)
                previous = event
            else:
                require(not event["fresh"])
            in_map = is_map(event)
        elif kind == "entered":
            fields(event, "n run kind name_id renamed")
            number(event["name_id"], optional=True)
            require(type(event["renamed"]) is bool)
            if event["renamed"]:
                require(awaiting is not None and awaiting["run"] == active
                        and event["name_id"] is not None, f"inconsistent rename at event {n}")
        else:
            fields(event, "n run kind")
            require(kind == "login")
            in_map = False
        number(event["n"])
        number(event["run"], optional=True)
        require(event["n"] == n and event["run"] == active,
                f"inconsistent event or run number at event {n}")
        # MapTracker::on_log keeps the oldest unanswered fresh generation.
        # All other v1 events clear it, even an unchanged or blank notice.
        before.append(awaiting)
        if event.get("fresh"):
            if awaiting is None:
                awaiting = event
        else:
            awaiting = None
    return before


def compare(entered, earlier, current):
    def matches(generation):
        value = generation["expected_name_id"]
        return None if value is None else value == entered["name_id"]
    return {"earlier": matches(earlier), "current": matches(current)}


def departure(events, start, stop):
    """The interval between maps must consist of exits and distinct town notices."""
    if start == stop:
        return False
    earlier = events[start - 1]["expected_name_id"]
    town = None
    for event in events[start:stop]:
        if event["kind"] == "login":
            town = None
        elif event.get("zone") == "town":
            town = event["expected_name_id"]
        elif (town and earlier and earlier != town and event.get("name_id") == town):
            town = None
        else:
            return False
    return True


def candidates(events):
    # Reconstruct the index independently so a missing, duplicated or truncated
    # interval cannot silently turn a report into a successful empty replay.
    a = b = None
    for i, c in enumerate(events):
        if not is_map(c):
            continue
        if b and c["seed_id"] is None and key(b) == key(c):
            yield {"rule": UNSEEDED, "events": [b["n"], c["n"]]}
        if b and b["fresh"] and c["fresh"] and i + 1 < len(events):
            last = events[i + 1]
            if last.get("name_id") is not None:
                if departure(events, b["n"], i):
                    yield {"rule": EXIT, "events": [b["n"], b["n"] + 1, c["n"], last["n"]],
                           "name": compare(last, b, c)}
                if (a and a["fresh"] and a["n"] + 1 == b["n"] == i - 1
                        and events[i - 1].get("name_id") is not None):
                    yield {"rule": THIRD, "events": list(range(a["n"], last["n"] + 1)),
                           "first_name": compare(events[i - 1], a, b),
                           "second_name": compare(last, b, c)}
        a, b = b, c


def probe_pair(events, probe):
    if probe is None:
        return None
    fields(probe, "after finished_run next_map")
    cut = probe["after"]
    number(cut)
    number(probe["finished_run"])
    require(cut <= len(events) and events[cut - 1]["run"] == probe["finished_run"])
    following = next((e for e in events[cut:] if is_map(e)), None)
    result = probe["next_map"]
    if following is None:
        require(result is None)
        return None
    fields(result, "n run")
    number(result["n"])
    number(result["run"], optional=True)
    require(result["n"] == following["n"])
    previous = next(e for e in reversed(events[:cut]) if is_map(e))
    if key(previous) != key(following):
        require(result["run"] == probe["finished_run"] + 1)
        return None
    return [previous["n"], following["n"]]


@dataclass
class Window:
    candidate: int | None
    match: dict
    span: list
    pending: dict | None
    probe: dict | None
    extra_finish: int = 0

    @property
    def awaiting_run(self):
        return self.pending["run"] if self.pending else None

    @property
    def compare_isolated(self):
        return self.pending is not None and self.match["rule"] in (EXIT, THIRD)


def read_report(source, candidate=None, finish_after=None):
    data = json.loads(source, object_pairs_hook=unique)
    fields(data, "version game names_loaded oversized_lines trailing_partial "
                 "order_matches finish_probe events")
    require(type(data["version"]) is int and data["version"] == 1)
    require(data["game"] in ("poe1", "poe2"))
    require(type(data["names_loaded"]) is bool and type(data["trailing_partial"]) is bool)
    require(type(data["oversized_lines"]) is int and 0 <= data["oversized_lines"] < 2**64)
    events = data["events"]
    require(type(events) is list and len(events) <= LIMIT)
    before = check_events(data)
    matches = list(candidates(events))
    # Python equality alone conflates true with 1 and false with 0.
    require(json.dumps(matches, sort_keys=True) == json.dumps(data["order_matches"], sort_keys=True),
            "order_matches disagrees with the anonymous event stream")
    pair = probe_pair(events, data["finish_probe"])
    selected = list(enumerate(matches, 1))
    if candidate is not None:
        require(1 <= candidate <= len(matches), "unknown candidate number")
        selected = [selected[candidate - 1]]
    elif pair and events[pair[0] - 1]["seed_id"] is not None:
        # This positive safety property is a control, not an additional candidate.
        selected.append((None, {"rule": SEEDED, "events": pair}))
    windows = []
    for index, match in selected:
        start, end = match["events"][0], match["events"][-1]
        windows.append(Window(
            index, match, events[start - 1:end],
            before[start - 1],
            data["finish_probe"] if pair == match["events"] else None,
        ))
    if finish_after is not None:
        require(candidate is not None and windows[0].match["rule"] == UNSEEDED
                and windows[0].span[0]["n"] <= finish_after <= windows[0].span[-1]["n"],
                "finish position requires a selected unseeded pair and an event in its interval")
        windows[0].extra_finish = finish_after
    return data, windows
