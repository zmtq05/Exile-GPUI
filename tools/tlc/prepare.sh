prepare_tlc() {
    local work=$1 tools sha256 url
    tools=$(dirname "${BASH_SOURCE[0]}")
    read -r sha256 url <"$tools/tla2tools.pin"
    cp -- "$tools/tlc.args" "$work/"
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
}
