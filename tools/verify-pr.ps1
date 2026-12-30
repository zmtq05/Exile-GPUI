#Requires -Version 7.0
<#
.SYNOPSIS
    Windows에서 PR 검사를 실행합니다. -Fast는 Rust, 형식 검증, npm 설치와 TypeScript 검사를 건너뜁니다.
.DESCRIPTION
    -SkipFormal은 모델 검사와 커버리지 검사를 생략합니다. Rust 트레이스와 익명 로그 검사는 Rust와 형식 검증을 모두 실행할 때 수행합니다.
    CDN 재생 테스트에는 Node.js가 필요합니다.
    PR 기준은 origin/main과의 공통 조상입니다. 다른 기준은 -Base로 지정합니다.
#>
param(
    [switch]$SkipFormal,
    [switch]$SkipRust,
    [switch]$Fast,
    [string]$Base = 'origin/main'
)

$ErrorActionPreference = 'Stop'
function Invoke-Check {
    param([scriptblock]$Command)
    Write-Host ">>$Command"
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "Failed ($LASTEXITCODE): $Command"
    }
}

$saved = @{}
foreach ($name in 'PATH','PYTHONDONTWRITEBYTECODE','CARGO_PROFILE_DEV_DEBUG','BASE_SHA','GITHUB_EVENT_NAME') {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name)
}
Push-Location (Split-Path $PSScriptRoot)
try {
    $env:PYTHONDONTWRITEBYTECODE = '1'
    $env:CARGO_PROFILE_DEV_DEBUG = 'line-tables-only'
    $gitPaths = @('C:\Program Files\Git\usr\bin', 'C:\Program Files\Git\bin') |
        Where-Object { Test-Path -LiteralPath $_ -PathType Container }
    $env:PATH = (@($gitPaths) + $env:PATH) -join ';'
    $env:BASE_SHA = git merge-base HEAD $Base
    if ($LASTEXITCODE -ne 0) { throw "Cannot determine merge base for $Base" }
    $env:GITHUB_EVENT_NAME = 'pull_request'
    Invoke-Check { python .github/scripts/check_privacy.py --base $env:BASE_SHA }
    Invoke-Check { python .github/scripts/check_privacy.py --staged }
    Invoke-Check { python tools/check-license-lists.py }
    Invoke-Check { python -m unittest discover -s .github/scripts -p test_ci_policy.py }
    Invoke-Check { python -m unittest discover -s .github/scripts -p test_formal_coverage.py }
    Invoke-Check { python -m unittest discover -s tools/market-mirror }
    Invoke-Check { python -m unittest discover -s tools/essences }
    Invoke-Check { python -m unittest discover -s tools/map-mods }
    Invoke-Check { python -m unittest discover -s tools/extract }
    Invoke-Check { python -m unittest discover -s tools/datapack }
    if (!$SkipFormal -and !$Fast) {
        Invoke-Check { python .github/scripts/formal_coverage.py check }
        Invoke-Check { bash tools/check-formal-models.sh }
        if (!$SkipRust) {
            Invoke-Check { bash tools/formal-traces/run.sh --check }
        }
    }
    $env:PATH = $saved.PATH
    foreach ($test in 'check-docs','demo-reset','publish-datapack','owner-checks','owner-game') {
        Invoke-Check { pwsh -NoProfile -File "tools/tests/$test.ps1" }
    }
    Invoke-Check { pwsh -NoProfile -STA -File tools/owner-checks.ps1 -SmokeTest }
    if (!$Fast) {
        Invoke-Check { npm ci --prefix tools/extract }
        Invoke-Check { npm test --prefix tools/extract }
        Invoke-Check { npx --prefix tools/extract tsc --noEmit -p tools/extract }
    }
    if (!$SkipRust -and !$Fast) {
        Invoke-Check { cargo fmt --all --check }
        Invoke-Check { cargo clippy --workspace --all-targets -- -D warnings }
        Invoke-Check { cargo test --workspace --no-fail-fast }
        Invoke-Check { python tools/datapack/check_core.py --pack-only }
    }
} finally {
    Pop-Location
    foreach ($entry in $saved.GetEnumerator()) {
        [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value)
    }
}
