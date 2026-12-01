param(
    [Parameter(Mandatory)] [string]$Version,
    [Parameter(Mandatory)] [string]$Commit,
    [string]$OutDir = 'release'
)

$ErrorActionPreference = 'Stop'

$repo = Join-Path $PSScriptRoot '../..'
$manifest = Get-Content -LiteralPath (Join-Path $repo 'crates/app/Cargo.toml') -Raw
# [package] 표 안의 version만 본다. 다른 표의 version(의존성 등)과 섞이지 않게 다음 표 머리 전까지로 한정한다.
if ($manifest -notmatch '(?ms)^\[package\][ \t]*\r?\n(?:(?!^\[).)*?^[ \t]*version[ \t]*=[ \t]*"([^"]+)"') {
    throw 'crates/app/Cargo.toml의 [package]에서 앱 버전을 찾을 수 없습니다.'
}
$appVersion = $Matches[1]
if ($Version -cne $appVersion) {
    throw "릴리스 버전($Version)이 앱 버전($appVersion)과 일치하지 않습니다."
}

$exe = Join-Path $repo 'target/release/exile-gpui.exe'
$pdb = Join-Path $repo 'target/release/exile_gpui.pdb'
foreach ($file in $exe, $pdb) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "빌드 산출물이 없습니다: $file"
    }
}

$meta = Get-Content -LiteralPath (Join-Path $repo 'crates/core/src/datapack/meta.rs') -Raw
if ($meta -notmatch '(?m)^pub const DATAPACK_FORMAT: u32 = (\d+);') {
    throw 'crates/core/src/datapack/meta.rs에서 DATAPACK_FORMAT을 찾을 수 없습니다.'
}
$packFormat = $Matches[1]

$null = New-Item -ItemType Directory -Force -Path $OutDir
$windowsZip = "exile-gpui-$Version-windows-x64.zip"
$symbolsZip = "exile-gpui-$Version-symbols.zip"
Compress-Archive -LiteralPath $exe -DestinationPath (Join-Path $OutDir $windowsZip) -Force
Compress-Archive -LiteralPath $pdb -DestinationPath (Join-Path $OutDir $symbolsZip) -Force

$checksums = foreach ($zip in $windowsZip, $symbolsZip) {
    $hash = Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $OutDir $zip)
    "$($hash.Hash.ToLowerInvariant())  $zip"
}
Set-Content -LiteralPath (Join-Path $OutDir 'SHA256SUMS.txt') -NoNewline -Value (($checksums -join "`n") + "`n")

Set-Content -LiteralPath (Join-Path $OutDir 'release-notes.md') -Value @"
# Exile-GPUI $Version

- 커밋: $Commit
- 읽을 수 있는 데이터 팩 형식: 1~$packFormat

실행 파일은 서명되지 않아 Windows SmartScreen 경고가 표시될 수 있습니다.
다운로드한 실행 파일 ZIP의 SHA-256 해시를 SHA256SUMS.txt의 값과 대조하세요.

게임 데이터 팩은 별도 ZIP으로 이 릴리스에 첨부되며 SHA256SUMS.txt의 대상이 아닙니다.
"@
