#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
skills_root="$repo_root/.agents/skills"
url=https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar
sha256=936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

if [[ -n ${TLA2TOOLS:-} ]]; then
    cp -- "$TLA2TOOLS" "$work/tla2tools.jar"
else
    curl --proto '=https' --fail --silent --show-error --location \
        --retry 3 --connect-timeout 10 --max-time 60 --output "$work/tla2tools.jar" "$url"
fi
(
    cd "$work"
    printf '%s  tla2tools.jar\n' "$sha256" | sha256sum --strict --check >/dev/null
)

declare -a spec_dirs=()
if [[ $# -gt 0 ]]; then
    for skill in "$@"; do
        dir="$skills_root/$skill/spec"
        if [[ ! -d "$dir" ]]; then
            echo "error: formal skill spec directory not found: $dir" >&2
            exit 1
        fi
        spec_dirs+=("$dir")
    done
else
    while IFS= read -r tla_file; do
        spec_dirs+=("$(dirname "$tla_file")")
    done < <(find "$skills_root" -mindepth 3 -maxdepth 3 -path '*/spec/*.tla' | LC_ALL=C sort)
fi

if [[ ${#spec_dirs[@]} -eq 0 ]]; then
    echo "error: no TLA+ specs found under $skills_root" >&2
    exit 1
fi

total_runs=0
for spec_dir in "${spec_dirs[@]}"; do
    skill=$(basename "$(dirname "$spec_dir")")
    mapfile -t tla_files < <(find "$spec_dir" -maxdepth 1 -name '*.tla' | LC_ALL=C sort)
    mapfile -t cfg_files < <(find "$spec_dir" -maxdepth 1 -name '*.cfg' | LC_ALL=C sort)
    if [[ ${#tla_files[@]} -ne 1 ]]; then
        echo "error: expected 1 .tla file in $spec_dir, found ${#tla_files[@]}" >&2
        exit 1
    fi
    if [[ ${#cfg_files[@]} -eq 0 ]]; then
        echo "error: no .cfg files found in $spec_dir" >&2
        exit 1
    fi
    tla_name=$(basename "${tla_files[0]}")
    primary_cfg="$spec_dir/${tla_name%.tla}.cfg"
    if [[ ! -f "$primary_cfg" ]]; then
        echo "error: primary config not found: $primary_cfg" >&2
        exit 1
    fi

    for cfg_path in "${cfg_files[@]}"; do
        cfg_name=$(basename "$cfg_path")
        run_dir="$work/$skill-${cfg_name%.cfg}"
        mkdir -p "$run_dir"
        cp -- "${tla_files[0]}" "$cfg_path" "$run_dir/"
        start_sec=$SECONDS
        log_file="$run_dir/tlc.log"
        if ! (
            cd "$run_dir"
            java -Xmx512m -XX:+UseParallelGC -Djava.io.tmpdir="$PWD" -cp "$work/tla2tools.jar" \
                tlc2.TLC -workers 1 -fp 0 -config "$cfg_name" "$tla_name" >"$log_file" 2>&1
        ); then
            echo "FAIL: $skill ($cfg_name)" >&2
            cat "$log_file" >&2
            exit 1
        fi
        elapsed=$((SECONDS - start_sec))
        summary=$(grep -E 'states generated' "$log_file" | tail -n 1 || true)
        printf 'PASS: %-30s %-30s %2ds  %s\n' "$skill" "$cfg_name" "$elapsed" "$summary"
        total_runs=$((total_runs + 1))
    done
done

echo "All $total_runs TLA+ model checks passed."
