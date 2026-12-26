param(
    [Parameter(Mandatory)] [string]$Version,
    [Parameter(Mandatory)] [string]$Commit,
    [string]$OutDir = 'release',
    [string]$AboutFile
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
$licenseMit = Join-Path $repo 'LICENSE-MIT'
$licenseApache = Join-Path $repo 'LICENSE-APACHE'
$notices = Get-Content -LiteralPath (Join-Path $repo 'THIRD_PARTY_NOTICES.md') -Raw -Encoding UTF8
if ($AboutFile) {
    if (-not (Test-Path -LiteralPath $AboutFile -PathType Leaf)) {
        throw "AboutFile을 찾을 수 없습니다: $AboutFile"
    }
    $crateNotices = Get-Content -LiteralPath $AboutFile -Raw -Encoding UTF8
    $notices += "`n`n$crateNotices"
}
# 기존 앱의 자동 업데이트도 추출하는 고지 파일에 글꼴 라이선스를 함께 싣는다.
$fontLicense = Get-Content -LiteralPath (Join-Path $repo 'crates/app/assets/fonts/LICENSE.txt') -Raw -Encoding UTF8
$stagingDir = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) "exile-gpui-package-$([guid]::NewGuid())")
$noticesFile = Join-Path $stagingDir.FullName 'THIRD_PARTY_NOTICES.md'
try {
    [IO.File]::WriteAllText($noticesFile, "$notices`n`n## Pretendard License`n`n$fontLicense")
    Compress-Archive -LiteralPath $exe, $licenseMit, $licenseApache, $noticesFile -DestinationPath (Join-Path $OutDir $windowsZip) -Force
} finally {
    [IO.File]::Delete($noticesFile)
    $stagingDir.Delete()
}
Compress-Archive -LiteralPath $pdb -DestinationPath (Join-Path $OutDir $symbolsZip) -Force

$checksums = foreach ($zip in $windowsZip, $symbolsZip) {
    $hash = Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $OutDir $zip)
    "$($hash.Hash.ToLowerInvariant())  $zip"
}
Set-Content -LiteralPath (Join-Path $OutDir 'SHA256SUMS.txt') -NoNewline -Value (($checksums -join "`n") + "`n")

# 앱이 자동 업데이트 때 읽는다. 형식은 crates/core/src/app_release.rs의 AppRelease와 맞춘다.
$windowsZipFile = Get-Item -LiteralPath (Join-Path $OutDir $windowsZip)
[ordered]@{
    manifest_version = 1
    version          = $Version
    file             = $windowsZip
    size             = $windowsZipFile.Length
    sha256           = (Get-FileHash -Algorithm SHA256 -LiteralPath $windowsZipFile.FullName).Hash.ToLowerInvariant()
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutDir 'app-manifest.json') -Encoding ascii

# 저장 형식이 바뀐 뒤 첫 릴리스에만 싣는다. 그 릴리스를 낸 뒤 지운다.
$lostValues = @'
## 다시 정해야 하는 값

이전 빌드의 설정과 메모를 이어서 쓰면 아래 값은 옮겨지지 않습니다.

- 알람: 이름 없는 시간 프리셋. 이름 붙인 타이머는 남습니다.
- 채팅 명령: 직접 정한 키와 명령, 빠른 이동의 키와 목적지.
- 메모: 메모 전체에 정한 글자색. 글자마다 정한 색과 배경색은 남습니다.
- 치트시트: 순위를 바꾼 배신 프리셋의 기피 표시.
- 시세: 룬형성 시세와 보관함 시세가 리그와 컨트롤러 화면을 따로 저장하던 빌드의 값. 두 기능이 한 값을 함께 쓰는 빌드에서 정한 값은 남습니다.
'@

Set-Content -LiteralPath (Join-Path $OutDir 'release-notes.md') -Encoding UTF8 -Value @"
# Exile-GPUI $Version

- 커밋: $Commit
- 읽을 수 있는 데이터 팩 형식: 1~$packFormat

실행 파일은 서명되지 않아 Windows SmartScreen 경고가 표시될 수 있습니다.
다운로드한 실행 파일 ZIP의 SHA-256 해시를 SHA256SUMS.txt의 값과 대조하세요.

게임 데이터 팩은 앱이 처음 실행할 때 자동으로 내려받습니다.

$lostValues
"@
