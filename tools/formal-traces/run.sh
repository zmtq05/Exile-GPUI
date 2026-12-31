#!/usr/bin/env bash
set -euo pipefail
python=python3
if command -v cygpath >/dev/null; then
    python=python
    export PYTHONUTF8=1
fi
if [[ ${1:-} == --map-log ]]; then
    shift
    exec "$python" "$(dirname "$0")/log-campaign-map/replay_map_log.py" "$@"
fi
cd "$(dirname "$0")/../.."
root="$PWD/tools/formal-traces"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
if command -v cygpath >/dev/null; then
    work=$(cygpath -m "$work")
fi
negative=false
mode=${1:-}
case "$mode" in
    --check)
        (( $# == 1 )) || { echo "--check runs all core models" >&2; exit 1; }
        negative=true
        shift ;;
    --negative) negative=true; shift ;;
    --mutations|--boundaries) shift ;;
esac
"$python" - "$mode" >"$work/skills" <<'PY'
import sys
import tomllib
from pathlib import Path

sys.stdout.reconfigure(newline="\n")
with Path(".github/scripts/formal_coverage.toml").open("rb") as src:
    for skill, coverage in tomllib.load(src).items():
        if sys.argv[1] in {"--mutations", "--boundaries"} or coverage.get("core"):
            print(skill)
PY
[[ -s "$work/skills" ]] || { echo "No formal models registered" >&2; exit 1; }
if (( $# == 0 )); then
    mapfile -t covered <"$work/skills"
    set -- "${covered[@]}"
fi
for skill in "$@"; do
    if [[ ! $skill =~ ^[a-z0-9-]+$ ]] || ! grep -Fxq -- "$skill" "$work/skills"; then
        echo "Unknown model for this mode: $skill" >&2
        exit 1
    fi
done

pin=tools/check-formal-models.sh
jar="$work/tla2tools.jar"
if [[ -n ${TLA2TOOLS:-} ]]; then
    cp -- "$TLA2TOOLS" "$jar"
else
    curl --proto '=https' --fail --silent --show-error --location --retry 3 \
        --connect-timeout 10 --max-time 60 -o "$jar" "$(sed -n 's/^url=//p' "$pin")"
fi
printf '%s  %s\n' "$(sed -n 's/^sha256=//p' "$pin")" "$jar" | sha256sum --strict --check >/dev/null

if [[ $mode == --mutations || $mode == --boundaries ]]; then
    "$python" - "$work" "$mode" "$@" <<'PY'
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
import tomllib

work = Path(sys.argv[1]).resolve()
mode, *skills = sys.argv[2:]
clean = "Model checking completed. No error has been found."
expected = {
    "invariant": ("INVARIANT", 12, "Invariant {} is violated."),
    "action": ("PROPERTY", 13, "Action property {} is violated."),
    "temporal": ("PROPERTY", 13, "Temporal properties were violated."),
}

def active_rules(config):
    section = None
    for line in config.splitlines():
        items = line.partition("\\*")[0].split()
        if not items:
            continue
        if items[0].isupper():
            section = items.pop(0)
        if section in {"INVARIANT", "INVARIANTS", "PROPERTY", "PROPERTIES"}:
            for name in items:
                yield ("INVARIANT" if section.startswith("INV") else "PROPERTY", name)

def check(source, model, config, label, code, diagnostic, wrapper=None):
    with TemporaryDirectory(dir=work) as tmp:
        path = Path(tmp)
        (path / source.name).write_text(model)
        if wrapper is not None:
            source = path / "ModelBoundaries.tla"
            source.write_text(wrapper)
        (path / "test.cfg").write_text(config + "\n")
        run = subprocess.run(
            ["java", "-Xmx512m", "-XX:+UseParallelGC", f"-Djava.io.tmpdir={tmp}",
             "-cp", work / "tla2tools.jar", "tlc2.TLC", "-workers", "1", "-fp", "0",
             "-config", "test.cfg", source.name],
            cwd=path, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
    if run.returncode != code or diagnostic not in run.stdout:
        print(run.stdout[-12000:], file=sys.stderr)
        sys.exit(f"{label}: expected TLC exit {code} with {diagnostic}")
    print(f"{label} (TLC {code})", flush=True)
    return run.stdout

def boundaries(skill, source, model, config, probes):
    if not probes or any(not re.fullmatch("[a-z][a-z0-9_]*", tag) for tag in probes):
        sys.exit(f"{skill}: missing or invalid boundary labels")
    # PrintT returns TRUE. This adds observations, never a state constraint.
    lines = ["---- MODULE ModelBoundaries ----", f"EXTENDS {source.stem}, TLC", "Observe =="]
    for tag, condition in probes.items():
        lines.append(f'    /\\ (({condition}) => PrintT("observed-{tag}"))')
    output = check(source, model, config + "\nINVARIANT Observe", f"{skill} primary", 0, clean,
                   "\n".join([*lines, "====", ""]))
    seen = set(re.findall(r'^"observed-([a-z0-9_]+)"$', output, re.MULTILINE))
    if missing := probes.keys() - seen:
        sys.exit(f"{skill}: unreachable boundaries: {', '.join(sorted(missing))}")
    print(f"{skill}: reached {', '.join(probes)}", flush=True)
    return len(probes)

count = 0
for skill in skills:
    spec = Path(".agents/skills") / skill / "spec"
    source, = spec.glob("*.tla")
    model = source.read_text()
    config = source.with_suffix(".cfg").read_text()
    plan = tomllib.loads((Path("tools/formal-traces") / skill / "mutations.toml").read_text())
    if mode == "--boundaries":
        count += boundaries(skill, source, model, config, plan["boundaries"])
        continue
    active = {"primary": set(active_rules(config))}
    flow = spec / (source.stem + "Flow.cfg")
    if flow.exists():
        active["flow"] = set(active_rules(flow.read_text()))
    tests = plan["mutation"]
    if not any(test["rule"].startswith("temporal ") for test in tests):
        sys.exit(f"{skill}: missing temporal mutation")
    if not any(test["rule"].split()[0] in {"invariant", "action"} for test in tests):
        sys.exit(f"{skill}: missing safety mutation")
    groups = {}
    for test in tests:
        kind, name = test["rule"].split()
        keyword, code, message = expected[kind]
        target = test.get("target", "primary")
        if (keyword, name) not in active.get(target, set()):
            sys.exit(f"{skill}: inactive {target} rule {keyword} {name}")
        old, new = test["before"], test["after"]
        if not old or old == new or model.count(old) != 1:
            sys.exit(f"{skill} / {name}: expected one unambiguous edit of {old!r}")
        config = test.get("config", plan["config"]).strip()
        if any(active_rules(config)):
            sys.exit(f"{skill} / {name}: setup contains additional checks")
        rule = f"{keyword} {name}"
        groups.setdefault(config, []).append((rule, name, code, message.format(name), old, new))
    for setup, edits in groups.items():
        rules = list(dict.fromkeys(edit[0] for edit in edits))
        check(source, model, "\n".join([setup, *rules]), f"{skill} baseline", 0, clean)
        for rule, name, code, message, old, new in edits:
            # TLC's temporal diagnostic identifies no rule, so check one property at a time.
            count += 1
            check(source, model.replace(old, new, 1), f"{setup}\n{rule}",
                  f"{skill} / {name} detected mutation {count}", code, message)

if mode == "--boundaries":
    print(f"Reached {count} boundary conditions across {len(skills)} models.")
else:
    print(f"Rejected {count} model mutations across {len(skills)} models.")
PY
    exit 0
fi

EXILE_TRACE_DIR="$work" cargo test --locked -p exile-core --test formal_traces
replay_model() {
    local skill=$1 models name dir start_sec=$SECONDS
    if [[ ! -s "$work/$skill.json" ]]; then
        echo "Missing Rust traces for $skill" >&2
        exit 1
    fi
    models=(.agents/skills/"$skill"/spec/*.tla)
    if (( ${#models[@]} != 1 )) || [[ ! -f ${models[0]} ]]; then
        echo "Expected one TLA+ model for $skill" >&2
        exit 1
    fi
    name=$(basename "${models[0]}" .tla)Trace
    dir="$work/$skill"
    mkdir "$dir"
    cp -- "${models[0]}" "$root/$skill/$name.tla" "$root/$skill/$name.cfg" "$dir/"
    (
        cd "$dir"
        "$python" - "$skill" "$negative" "$root/$skill/mutations.toml" "$name" <<'PY'
import json
from pathlib import Path
import re
import sys
import tomllib

skill, negative, plan, module = sys.argv[1:]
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

def corruptions(v):
    if isinstance(v, list):
        for i, value in enumerate(v):
            for changed in corruptions(value):
                yield [*v[:i], changed, *v[i+1:]]
    elif isinstance(v, dict):
        for key, value in v.items():
            for changed in corruptions(value):
                yield {**v, key: changed}
    elif type(v) is bool:
        yield not v
    elif type(v) is int:
        yield v - 1 if v > 0 else v + 1
    elif isinstance(v, str):
        yield v + "_invalid"
    else:
        raise ValueError("unsupported observation")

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

CheckedAdvance(Observe(_)) ==
    /\ AdvanceTrace
    /\ Observe(RustEvent)
    /\ \A i \in DOMAIN RustEvent.alternatives:
            ~Observe([RustEvent EXCEPT !.after = RustEvent.alternatives[i]])

TraceDone == traceIndex = Len(Cases[traceName]) + 1
====
""")

events = [e for steps in cases.values() for e in steps]
count = 0
for event in events:
    alternatives = list(corruptions(event["after"]))
    if not alternatives:
        sys.exit(f"{skill}: empty observation in {event['op']}")
    event["alternatives"] = alternatives
    count += len(alternatives)

print(f"{skill}: {len(cases)} scenarios, {len(events)} events, {count} observed fields")
Path("counts").write_text(f"{len(cases)} {len(events)} {count}\n")
Path("expected").write_text("".join(f'"{name}"\n' for name in cases), newline="\n")
write_module("RustEvents.tla")
if negative == "true":
    def replace_field(observed, path, value):
        if not path:
            if type(observed) not in (str, bool, int) or type(value) is not type(observed) or value == observed:
                sys.exit(f"{skill}: expected a change to one scalar of the same type")
            return value
        i, *rest = path
        if not isinstance(observed, list) or type(i) is not int or not 1 <= i <= len(observed):
            sys.exit(f"{skill}: invalid observation field")
        changed = observed.copy()
        changed[i-1] = replace_field(observed[i-1], rest, value)
        return changed

    case = next(iter(cases))
    probes = [(case, len(cases[case]), cases[case][-1]["alternatives"][0])]
    controls = tomllib.loads(Path(plan).read_text())["observations"]
    if not controls:
        sys.exit(f"{skill}: no boundary observations")
    for case, control in controls.items():
        step = control["step"]
        if case not in cases or type(step) is not int or not 1 <= step <= len(cases[case]):
            sys.exit(f"{skill}: invalid scenario or event for {case}")
        event = cases[case][step-1]
        if event["op"] != control["op"]:
            sys.exit(f"{skill}: wrong operation at {case} event {step}")
        probes.append((case, step, replace_field(event["after"], control["field"], control["value"])))

    # A deadlock on one branch does not rule out a match on another.
    checks = ["---- MODULE TraceControls ----", f"EXTENDS {module}", "ControlsRejected =="]
    for case, step, changed in probes:
        checks.append(rf'    /\ ((traceName = {tla(case)} /\ traceIndex = {step}) =>')
        checks.append(rf'         ~ENABLED Observe([RustEvent EXCEPT !.after = {tla(changed)}]))')
    Path("TraceControls.tla").write_text("\n".join([*checks, "====", ""]))
    Path("TraceControls.cfg").write_text(Path(module + ".cfg").read_text() +
                                         "\nINVARIANT ControlsRejected\n")

    with Path("invalid-at").open("w", newline="\n") as pending:
        for number, (case, step, changed) in enumerate(probes):
            event = cases[case][step-1]
            saved = event["after"]
            event["after"] = changed
            write_module(f"invalid-{number}.tla")
            event["after"] = saved
            print(number, case, step, file=pending)
            print(f"Negative control: {case} / {event['op']} at event {step}")
PY
        replay() {
            local module=$1 meta
            meta=$(mktemp -d ./tlc-meta.XXXXXXXX) || return 1
            java -Xmx512m -XX:+UseParallelGC -Djava.io.tmpdir="$PWD" -cp "$jar" \
                tlc2.TLC -workers 1 -fp 0 -metadir "$meta" -config "$module.cfg" "$module.tla" 2>&1 | tr -d '\r' >tlc.log
        }
        checked=$name
        if "$negative"; then checked=TraceControls; fi
        replay "$checked" || { cat tlc.log >&2; exit 1; }
        # A filtered Init can otherwise silently omit one of the Rust scenarios.
        while read -r scenario; do
            grep -Fxq "$scenario" tlc.log || {
                echo "TLC did not consume all events in $skill / $scenario" >&2
                cat tlc.log >&2
                exit 1
            }
        done <expected
        grep -A2 '^Warning:' tlc.log >&2 || true
        grep 'states generated' tlc.log | tail -1
        if "$negative"; then
            while read -r number case_name case_index; do
                mv "invalid-$number.tla" RustEvents.tla
                status=0
                replay "$name" || status=$?
                if (( status != 11 )) || ! grep -Fq 'Deadlock reached' tlc.log ||
                    [[ $(grep -F 'traceName = ' tlc.log | tail -1) != "/\\ traceName = \"$case_name\"" ]] ||
                    [[ $(grep -F 'traceIndex = ' tlc.log | tail -1) != "/\\ traceIndex = $case_index" ]]; then
                    cat tlc.log >&2
                    echo "Expected a deadlock in $case_name at event $case_index" >&2
                    exit 1
                fi
                echo "Rejected corrupted observation in $case_name at event $case_index."
            done <invalid-at
        fi
    )
    printf 'PASS: %s traces (%ds)\n' "$skill" "$((SECONDS - start_sec))"
}

jobs=${TLC_JOBS:-1}
if [[ $mode == --check && $jobs != 1 ]]; then
    [[ $jobs =~ ^[1-9][0-9]*$ ]] || { echo "Invalid TLC_JOBS: $jobs" >&2; exit 1; }
    # Each model owns its directory. Its negative controls rewrite RustEvents.tla in order.
    export -f replay_model
    export work root jar python negative
    status=0
    printf '%s\0' "$@" | xargs -0 -n 1 -P "$jobs" bash -euo pipefail -c \
        'replay_model "$1" >"$work/$1.log" 2>&1' _ || status=$?
    for skill in "$@"; do
        cat "$work/$skill.log"
    done
    (( status == 0 )) || exit "$status"
else
    for skill in "$@"; do
        replay_model "$skill"
    done
fi
awk '{ scenarios += $1; events += $2; fields += $3 }
     END { printf "Validated %d models, %d scenarios, %d events, %d observed fields.\n", NR, scenarios, events, fields }' \
    "$work"/*/counts

if [[ $mode == --check ]]; then
    cargo build --locked -p datapack-build --bin datapack-build
    cd "$root/log-campaign-map"
    TLA2TOOLS="$jar" "$python" -m unittest -v test_map_log test_replay_map_log test_trace_controls
fi
