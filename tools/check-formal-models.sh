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

jobs=${TLC_JOBS:-1}
[[ $jobs =~ ^[1-9][0-9]*$ ]] || { echo "Invalid TLC_JOBS: $jobs" >&2; exit 1; }
declare -a slow=() checks=()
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
        # CI 실행 53047275430에서 61~89초가 걸린 설정 네 개를 먼저 시작한다.
        case ${cfg_path##*/} in
            WheelPasteAcquire.cfg|OmniMenuPaste.cfg|SettingsPersistence.cfg|Win32HookCapture.cfg)
                if [[ $jobs != 1 ]]; then
                    slow+=("${tla_files[0]}" "$cfg_path")
                    continue
                fi ;;
        esac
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
    if ! java -Xmx512m -XX:+UseParallelGC -Djava.io.tmpdir="$PWD" -cp "$work/tla2tools.jar" \
        tlc2.TLC -workers 1 -fp 0 -config "$cfg_name" "$tla_name" >tlc.log 2>&1; then
        echo "FAIL: $skill ($cfg_name)" >&2
        cat tlc.log >&2
        exit 1
    fi
    summary=$(grep -E 'states generated' tlc.log | tail -n 1 || true)
    printf 'PASS: %-30s %-30s %2ds  %s\n' "$skill" "$cfg_name" "$((SECONDS - start_sec))" "$summary"
}

export -f check_config
export work
printf '%s\0' "${slow[@]}" "${checks[@]}" | xargs -0 -n 2 -P "$jobs" bash -euo pipefail -c 'check_config "$@"' _
echo "All $(((${#slow[@]} + ${#checks[@]}) / 2)) TLA+ model checks passed."
