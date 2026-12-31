$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../crates/app/Cargo.toml') -Raw -ErrorAction Stop
if ($manifest -cnotmatch '(?ms)^[ \t]*\[package\][ \t]*\r?\n(?:(?!^[ \t]*\[).)*?^[ \t]*version[ \t]*=[ \t]*"([^"]+)"') {
    throw 'crates/app/Cargo.toml의 [package]에서 앱 버전을 찾을 수 없습니다.'
}
$Matches[1]
