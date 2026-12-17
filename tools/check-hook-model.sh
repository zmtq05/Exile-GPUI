#!/usr/bin/env bash
set -euo pipefail

spec_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.agents/skills/verify-win32-hook-capture/spec" && pwd)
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
cp -- "$spec_dir"/Win32HookCapture.{tla,cfg} "$work/"
(
    cd "$work"
    printf '%s  tla2tools.jar\n' "$sha256" | sha256sum --strict --check
    java -Xmx512m -XX:+UseParallelGC -Djava.io.tmpdir="$PWD" -cp tla2tools.jar tlc2.TLC \
        -workers 1 -fp 0 -config Win32HookCapture.cfg Win32HookCapture.tla
)
