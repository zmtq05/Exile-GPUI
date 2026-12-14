#!/usr/bin/env bash
# Linux counterpart of tools/ui-shots.ps1: renders the game-free UI gallery to
# target/ui-shots/out/*.png. Needs a Vulkan driver (lavapipe works headless),
# so no display server is required.
#
#   tools/ui-shots.sh [--timeout SECONDS] [NAME...]
set -euo pipefail

timeout_seconds=180
only=()
while (($#)); do
    case "$1" in
        --timeout)
            timeout_seconds="${2:?--timeout needs seconds}"
            shift 2
            ;;
        *)
            only+=("$1")
            shift
            ;;
    esac
done
if ! [[ "$timeout_seconds" =~ ^[0-9]+$ ]] || ((timeout_seconds < 1 || timeout_seconds > 3600)); then
    echo "--timeout must be 1..3600 seconds" >&2
    exit 2
fi

start=$SECONDS
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
target="$repo/target"
shots="$target/ui-shots"
out="$shots/out"
home="$shots/home"
stdout="$shots/stdout.log"
stderr="$shots/stderr.log"

for path in "$target" "$shots" "$out"; do
    if [[ -L "$path" ]]; then
        echo "The screenshot directory must be inside the workspace: $path" >&2
        exit 1
    fi
done
rm -rf -- "$out"
mkdir -p -- "$out" "$home"

only_list=""
if ((${#only[@]})); then
    only_list="$(IFS=,; echo "${only[*]}")"
fi

set +e
(
    cd "$repo"
    EXILE_GPUI_HOME="$home" \
        EXILE_GPUI_UI_SHOTS="$out" \
        EXILE_GPUI_UI_SHOTS_ONLY="$only_list" \
        timeout --kill-after=10 "$timeout_seconds" \
        cargo test -p exile-app --test ui_shots -- --ignored --nocapture
) >"$stdout" 2>"$stderr"
exit_code=$?
set -e
if ((exit_code == 124)); then
    echo "UI screenshot test timed out after $timeout_seconds seconds. See $stdout and $stderr" >&2
fi

shopt -s nullglob
files=("$out"/*.png)
printf '%s\n' "${files[@]}"
echo "${#files[@]} PNG(s) in $((SECONDS - start))s"
if ((exit_code != 0 || ${#files[@]} == 0)); then
    cat -- "$stdout" "$stderr"
    ((exit_code != 0)) || exit_code=1
    exit "$exit_code"
fi
