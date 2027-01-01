#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
skills_root="$repo_root/.agents/skills"
source "$repo_root/tools/tlc/prepare.sh"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

prepare_tlc "$work"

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

declare -a checks=()
for spec_dir in "${spec_dirs[@]}"; do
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
        checks+=("${tla_files[0]}" "$cfg_path")
    done
done

check_config() {
    local skill tla_name=${1##*/} cfg_name=${2##*/} run_dir start_sec summary
    skill=$(basename "$(dirname "$(dirname "$1")")")
    run_dir=$(mktemp -d "$work/run.XXXXXXXX")
    cp -- "$1" "$2" "$run_dir/"
    cd "$run_dir"
    start_sec=$SECONDS
    if ! java -Djava.io.tmpdir="$PWD" -cp "$work/tla2tools.jar" @../tlc.args \
        -config "$cfg_name" "$tla_name" >tlc.log 2>&1; then
        echo "FAIL: $skill ($cfg_name)" >&2
        cat tlc.log >&2
        exit 1
    fi
    summary=$(grep -E 'states generated' tlc.log | tail -n 1 || true)
    printf 'PASS: %-30s %-30s %2ds  %s\n' "$skill" "$cfg_name" "$((SECONDS - start_sec))" "$summary"
}

jobs=${TLC_JOBS:-1}
[[ $jobs =~ ^[1-9][0-9]*$ ]] || { echo "Invalid TLC_JOBS: $jobs" >&2; exit 1; }
export -f check_config
export work
printf '%s\0' "${checks[@]}" | xargs -0 -n 2 -P "$jobs" bash -euo pipefail -c 'check_config "$@"' _
echo "All $((${#checks[@]} / 2)) TLA+ model checks passed."
