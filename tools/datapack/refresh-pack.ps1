<#
.SYNOPSIS
    같은 패치의 데이터 팩을 만들고 검사한 뒤 앱의 사용자 폴더에 설치합니다.
.PARAMETER Patch
    게임 패치 번호입니다. 생략하면 GGG 패치 서버에서 PoE1 최신 번호를 한 번 받아 사용합니다.
.PARAMETER InstallHome
    -Home으로 지정하는 사용자 폴더입니다. 기본값은 EXILE_GPUI_HOME 또는 %APPDATA%\Exile-GPUI입니다.
.PARAMETER SkipWiki
    Wiki 수집을 생략합니다. 해당 패치에 이미 준비된 상인 자료가 있으면 사용합니다.
.PARAMETER NoInstall
    데이터 팩을 만들고 검사만 합니다. 설치 폴더를 변경하지 않습니다.
.PARAMETER AssetsFrom
    아이콘·글꼴을 이 패치의 build\raw\<패치>\에서 재사용합니다. 지정하면 그림·글꼴 추출(npm assets)을 건너뜁니다.
.EXAMPLE
    .\tools\datapack\refresh-pack.ps1
.EXAMPLE
    .\tools\datapack\refresh-pack.ps1 -Home D:\exile-test -SkipWiki
.EXAMPLE
    .\tools\datapack\refresh-pack.ps1 -AssetsFrom 3.29.3.4
#>
[CmdletBinding()]
param(
    [string]$Patch,
    [Alias('Home')]
    [string]$InstallHome,
    [switch]$SkipWiki,
    [string]$AssetsFrom,
    [switch]$NoInstall
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# PowerShell 7에서도 외부 명령의 종료 코드를 직접 처리합니다.
$PSNativeCommandUseErrorActionPreference = $false

function Invoke-Step {
    param([string]$Step, [string]$Command, [string[]]$Arguments, [switch]$WarnOnFailure)

    Write-Host "==> $Step"
    & $Command @Arguments
    if ($LASTEXITCODE -ne 0) {
        $message = "$Step 실패 (종료 코드: $LASTEXITCODE)"
        if ($WarnOnFailure) {
            Write-Warning "$message. 기존 팩을 백업하고 설치를 계속합니다."
        } else {
            throw $message
        }
    }
}

function Stop-App {
    $running = Get-Process -Name 'exile-gpui' -ErrorAction SilentlyContinue
    if ($running) {
        Write-Host '실행 중인 앱을 종료합니다.'
        $running | Stop-Process -Force
        $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
        if (Get-Process -Name 'exile-gpui' -ErrorAction SilentlyContinue) {
            throw '실행 중인 앱을 종료하지 못했습니다.'
        }
    }
}

Write-Host '==> 패치 및 설치 위치 확인'
$installDir = $null
$customHome = $false
if (-not $NoInstall) {
    Stop-App
    if (-not $InstallHome) {
        $InstallHome = $env:EXILE_GPUI_HOME
    }
    $customHome = [bool]$InstallHome
    if (-not $customHome) {
        $InstallHome = Join-Path $env:APPDATA 'Exile-GPUI'
    }
    $InstallHome = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($InstallHome)
    $installDir = Join-Path $InstallHome 'datapack'
}
if (-not $PSBoundParameters.ContainsKey('Patch')) {
    # GGG 패치 서버에 직접 묻습니다.
    $repoRoot = Join-Path $PSScriptRoot '..\..'
    $Patch = & cargo run --quiet --manifest-path (Join-Path $repoRoot 'Cargo.toml') -p datapack-build --target-dir (Join-Path $repoRoot 'target') -- latest-patch
    if ($LASTEXITCODE -ne 0) {
        throw "최신 패치 번호를 받지 못했습니다 (종료 코드: $LASTEXITCODE)"
    }
}
$Patch = $Patch.Trim()
if ($Patch -notmatch '^3(\.\d+)+$') {
    throw "잘못된 패치 번호: '$Patch'"
}
if ($AssetsFrom -and $AssetsFrom -notmatch '^3(\.\d+)+$') {
    throw "잘못된 에셋 원본 패치 번호: '$AssetsFrom'"
}
$installLabel = '설치 안 함 (-NoInstall)'
if ($installDir) {
    $installLabel = $installDir
}
Write-Host "패치: $Patch"
Write-Host "설치 위치: $installLabel"

$repo = Join-Path $PSScriptRoot '..\..'
$previousEncoding = [Console]::OutputEncoding
Push-Location -LiteralPath $repo
try {
    # Rust 프로그램의 표준 출력을 PowerShell에서도 UTF-8로 읽습니다.
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)

    if (-not (Test-Path -LiteralPath 'tools/extract/node_modules' -PathType Container)) {
        Invoke-Step '추출 도구 의존성 설치' 'npm.cmd' @('ci', '--prefix', 'tools/extract')
    }
    foreach ($step in 'tables', 'assets') {
        if ($step -eq 'assets' -and $AssetsFrom) {
            Write-Host "==> 게임 자료 추출: assets 생략 ($AssetsFrom 에셋 재사용)"
            continue
        }
        Invoke-Step "게임 자료 추출: $step" 'npm.cmd' @('run', '--prefix', 'tools/extract', $step, '--', '--patch', $Patch)
    }

    Invoke-Step 'datapack-build 컴파일' 'cargo' @('build', '-p', 'datapack-build', '--target-dir', 'target')
    $builder = '.\target\debug\datapack-build.exe'
    foreach ($step in 'tables', 'assets', 'wiki', 'tree') {
        if ($step -eq 'wiki' -and $SkipWiki) {
            Write-Host '==> wiki 생략 (-SkipWiki)'
            continue
        }
        $stepArgs = @('--patch', $Patch, $step)
        if ($step -eq 'assets' -and $AssetsFrom) {
            $stepArgs += @('--from', $AssetsFrom)
        }
        Invoke-Step "팩 자료 준비: $step" $builder $stepArgs
    }
    # 지역 배치 그림은 패치와 무관하게 Exile-UI `layouts` 브랜치에서 받아 build\layouts에 둡니다.
    # 이미 받은 그림은 버전이 같으면 다시 받지 않습니다. pack이 이 캐시를 팩에 넣습니다.
    Invoke-Step '팩 자료 준비: layouts' $builder @('layouts')
    Invoke-Step '팩 자료 준비: hints' $builder @('hints')
    $packPath = Invoke-Step '팩 생성: pack' $builder @('--patch', $Patch, 'pack') | ForEach-Object {
        Write-Host $_
        if ($_ -cmatch '^출력: (.+)$') {
            $Matches[1]
        }
    }
    if (-not $packPath) {
        throw "pack 결과에서 '출력: ' 줄을 찾지 못했습니다."
    }
    $packDir = (Resolve-Path -LiteralPath $packPath).ProviderPath
    Invoke-Step '팩 검사: check' $builder @('check', '--pack', $packDir)
    Invoke-Step '경로 재생: replay' $builder @('replay', '--pack', $packDir)

    $backupDir = $null
    if ($installDir) {
        $hasExisting = Test-Path -LiteralPath $installDir
        if ($hasExisting) {
            if (-not (Test-Path -LiteralPath $installDir -PathType Container)) {
                throw "설치 경로가 폴더가 아닙니다: $installDir"
            }
            Invoke-Step '기존 팩 비교: diff' $builder @('diff', $installDir, $packDir) -WarnOnFailure
        }
        Write-Host '==> 팩 설치'
        Stop-App
        [void][System.IO.Directory]::CreateDirectory($InstallHome)
        if ($hasExisting) {
            $backupName = 'datapack.backup-' + (Get-Date -Format 'yyyyMMdd-HHmmss')
            $backupDir = Join-Path $InstallHome $backupName
            Rename-Item -LiteralPath $installDir -NewName $backupName
        }
        try {
            Copy-Item -LiteralPath $packDir -Destination $installDir -Recurse -Force
        } catch {
            $copyError = $_
            try {
                if (Test-Path -LiteralPath $installDir) {
                    Remove-Item -LiteralPath $installDir -Recurse -Force
                }
                if ($backupDir) {
                    Rename-Item -LiteralPath $backupDir -NewName 'datapack'
                }
            } catch {
                throw "팩 복사 실패: $copyError. 정리 또는 복원 실패(백업: $backupDir): $_"
            }
            throw $copyError
        }
    }

    Write-Host '==> 완료'
    Write-Host "패치: $Patch"
    Write-Host "팩 폴더: $packDir"
    Write-Host "설치 위치: $installLabel"
    $backupLabel = '없음'
    if ($backupDir) {
        $backupLabel = $backupDir
    }
    Write-Host "백업 위치: $backupLabel"
    Write-Host '실행 파일 옆에 datapack\이 있거나 [paths] datapack_dir를 지정했다면 그쪽이 우선합니다.'
    if ($customHome) {
        Write-Host "앱도 EXILE_GPUI_HOME을 '$InstallHome'로 지정한 환경에서 켜세요."
    }
} finally {
    [Console]::OutputEncoding = $previousEncoding
    Pop-Location
}
