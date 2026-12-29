#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
root="$PWD/tools/formal-traces"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
negative=false
if [[ ${1:-} == --negative ]]; then
    negative=true
    shift
fi
# The coverage manifest is the inventory. A deleted replay must fail the suite.
python3 - >"$work/skills" <<'PY'
import tomllib
from pathlib import Path

with Path(".github/scripts/formal_coverage.toml").open("rb") as src:
    for skill, coverage in tomllib.load(src).items():
        if coverage.get("core"):
            print(skill)
PY
[[ -s "$work/skills" ]] || { echo "No core models registered" >&2; exit 1; }
if (( $# == 0 )); then
    mapfile -t covered <"$work/skills"
    set -- "${covered[@]}"
fi
for skill in "$@"; do
    if [[ ! $skill =~ ^[a-z0-9-]+$ ]] || ! grep -Fxq -- "$skill" "$work/skills"; then
        echo "Unknown core model $skill" >&2
        exit 1
    fi
done

# Use the same pinned TLC release as the full model check.
pin=tools/check-formal-models.sh
jar="$work/tla2tools.jar"
if [[ -n ${TLA2TOOLS:-} ]]; then
    cp -- "$TLA2TOOLS" "$jar"
else
    curl --proto '=https' --fail --silent --show-error --location --retry 3 \
        --connect-timeout 10 --max-time 60 -o "$jar" "$(sed -n 's/^url=//p' "$pin")"
fi
printf '%s  %s\n' "$(sed -n 's/^sha256=//p' "$pin")" "$jar" | sha256sum --strict --check >/dev/null

EXILE_TRACE_DIR="$work" cargo test -p exile-core --test formal_traces
for skill in "$@"; do
    if [[ ! -s "$work/$skill.json" ]]; then
        echo "Missing Rust traces for $skill" >&2
        exit 1
    fi
    models=(.agents/skills/"$skill"/spec/*.tla)
    (( ${#models[@]} == 1 ))
    name=$(basename "${models[0]}" .tla)Trace
    dir="$work/$skill"
    mkdir "$dir"
    cp -- "${models[0]}" "$root/$skill/$name.tla" "$root/$skill/$name.cfg" "$dir/"
    (
        cd "$dir"
        python3 - "$skill" "$negative" <<'PY'
import json
from pathlib import Path
import re
import sys

skill, negative = sys.argv[1:]
cases = json.loads(Path(f"../{skill}.json").read_text())
if len(cases) < 5 or not all(cases.values()):
    sys.exit(f"{skill}: missing scenarios or empty trace")

def tla(v):
    if type(v) is bool:
        return str(v).upper()
    if type(v) is int and abs(v) <= 2147483647:
        return str(v)
    if isinstance(v, str) and v.isascii() and v.isprintable():
        return json.dumps(v)
    if isinstance(v, list):
        return "<<" + ", ".join(map(tla, v)) + ">>"
    if isinstance(v, dict) and all(re.fullmatch("[a-zA-Z][a-zA-Z0-9_]*", k) for k in v):
        return "[" + ",\n".join(f"{k} |-> {tla(x)}" for k, x in v.items()) + "]"
    raise ValueError("traces accept only bounded integers, booleans, ASCII labels, tuples and records")

def write_module(path):
    Path(path).write_text("---- MODULE RustEvents ----\nEXTENDS Integers, Sequences, TLC\nCases == " +
                          tla(cases) + r"""
VARIABLES traceName, traceIndex
BeginTrace == traceName \in DOMAIN Cases /\ traceIndex = 1
RustEvent == Cases[traceName][traceIndex]
AdvanceTrace == /\ traceIndex <= Len(Cases[traceName])
                /\ traceIndex' = traceIndex + 1 /\ UNCHANGED traceName
EndTrace == /\ traceIndex = Len(Cases[traceName]) + 1
            /\ UNCHANGED <<traceName, traceIndex>>
            /\ PrintT(traceName)
====
""")

def corrupt(v):
    if isinstance(v, list):
        return [corrupt(v[0]), *v[1:]]
    if isinstance(v, dict):
        key = next(iter(v))
        return {**v, key: corrupt(v[key])}
    if type(v) is bool:
        return not v
    return v + (1 if type(v) is int else "_invalid")

print(f"{skill}: {len(cases)} scenarios, {sum(map(len, cases.values()))} events")
Path("expected").write_text("".join(f'"{name}"\n' for name in cases))
write_module("RustEvents.tla")
if negative == "true":
    case = next(iter(cases))
    event = cases[case][-1]
    event["after"] = corrupt(event["after"])
    print(f"Negative control: {case} / {event['op']} has an invalid final observation")
    write_module("invalid.tla")
PY
        replay() {
            java -Xmx512m -XX:+UseParallelGC -Djava.io.tmpdir="$PWD" -cp "$jar" \
                tlc2.TLC -workers 1 -fp 0 -config "$name.cfg" "$name.tla" >tlc.log 2>&1
        }
        replay || { cat tlc.log >&2; exit 1; }
        # A filtered Init can otherwise silently omit one of the Rust scenarios.
        while read -r scenario; do
            grep -Fxq "$scenario" tlc.log || {
                echo "TLC did not consume all events in $skill / $scenario" >&2
                cat tlc.log >&2
                exit 1
            }
        done <expected
        grep 'states generated' tlc.log | tail -1
        if "$negative"; then
            mv invalid.tla RustEvents.tla
            if replay || ! grep -q 'Deadlock reached' tlc.log; then
                cat tlc.log >&2
                echo "Expected a deadlock on the corrupted observation" >&2
                exit 1
            fi
            echo "Rejected corrupted observation."
        fi
    )
done
