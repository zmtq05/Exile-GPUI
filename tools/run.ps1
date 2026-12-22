[CmdletBinding()]
param(
    [ValidateSet('debug', 'release')]
    [string]$Profile = 'debug',
    [switch]$NoBuild,
    [switch]$NoLaunch,
    [switch]$CreateShortcut,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Exile-GPUI')
)

$ErrorActionPreference = 'Stop'

$repo = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$targetRoot = [System.IO.Path]::GetFullPath((Join-Path $repo 'target')) + [System.IO.Path]::DirectorySeparatorChar
$installRoot = [System.IO.Path]::GetFullPath($InstallDir)

function Stop-TargetProcesses {
    Get-Process -Name 'exile-gpui' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith($targetRoot, [StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object {
            Write-Host "target/ 잠금 해제: $($_.Path)"
            Stop-Process -InputObject $_ -Force -ErrorAction SilentlyContinue
            Wait-Process -InputObject $_ -Timeout 5 -ErrorAction SilentlyContinue
        }
}

function Install-BuildFile([string]$Source, [string]$Destination) {
    $staged = "$Destination.$([Guid]::NewGuid().ToString('N')).tmp"
    try {
        [IO.File]::Copy($Source, $staged)
        if ([IO.File]::Exists($Destination)) {
            # Windows가 실행 중인 파일을 임의 이름으로 남기지 않도록 백업 경로를 정한다.
            $previous = "$Destination.dev-old"
            if ([IO.File]::Exists($previous)) {
                Remove-Item -LiteralPath $previous -ErrorAction SilentlyContinue
            }
            if ([IO.File]::Exists($previous)) {
                # 첫 교체 전 버전이 실행 중이면 그 파일은 그대로 두고 중간 빌드만 교체한다.
                $previous = [NullString]::Value
            }
            [IO.File]::Replace($staged, $Destination, $previous)
        } else {
            [IO.File]::Move($staged, $Destination)
        }
    } finally {
        [IO.File]::Delete($staged)
    }
}

if (-not $NoBuild) {
    Stop-TargetProcesses

    Push-Location $repo
    try {
        $cargoArgs = @('build', '-p', 'exile-app')
        if ($Profile -eq 'release') {
            $cargoArgs += '--release'
        }
        Write-Host "cargo $($cargoArgs -join ' ')"
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build 실패 (exit code: $LASTEXITCODE)"
        }
    } finally {
        Pop-Location
    }
}

$srcDir = Join-Path $repo (Join-Path 'target' $Profile)
$srcExe = Join-Path $srcDir 'exile-gpui.exe'
$srcPdb = Join-Path $srcDir 'exile_gpui.pdb'

$dstExe = Join-Path $installRoot 'exile-gpui.exe'
$dstPdb = Join-Path $installRoot 'exile_gpui.pdb'

if (Test-Path -LiteralPath $srcExe -PathType Leaf) {
    [void][IO.Directory]::CreateDirectory($installRoot)
    Install-BuildFile $srcExe $dstExe
    if (Test-Path -LiteralPath $srcPdb -PathType Leaf) {
        try {
            Install-BuildFile $srcPdb $dstPdb
        } catch {
            Write-Warning "디버그 심볼을 갱신하지 못했습니다. $_"
        }
    }
    Write-Host "설치 완료: $dstExe"
} elseif (-not (Test-Path -LiteralPath $dstExe -PathType Leaf)) {
    throw "빌드 산출물이 없습니다: $srcExe"
} else {
    Write-Host "빌드 산출물이 없어 기존 설치본을 사용합니다: $dstExe"
}

if ($CreateShortcut) {
    $desktop = [Environment]::GetFolderPath('Desktop')
    $shortcutPath = Join-Path $desktop 'Exile-GPUI.lnk'
    $shellExe = (Get-Command pwsh -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source)
    if (-not $shellExe -or $shellExe.StartsWith($targetRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
        $shellExe = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    }
    $scriptPath = Join-Path $repo 'tools\run.ps1'
    $wsh = New-Object -ComObject WScript.Shell
    $shortcut = $wsh.CreateShortcut($shortcutPath)
    $shortcut.TargetPath = $shellExe
    $shortcut.Arguments = "-WindowStyle Hidden -NoProfile -ExecutionPolicy Bypass -File `"$scriptPath`" -Profile $Profile -NoBuild -InstallDir `"$installRoot`""
    $shortcut.WorkingDirectory = $repo
    $shortcut.WindowStyle = 7
    if (Test-Path -LiteralPath $dstExe -PathType Leaf) {
        $shortcut.IconLocation = "$dstExe,0"
    }
    $shortcut.Description = "Exile-GPUI ($Profile 최신 빌드 복사 후 실행)"
    $shortcut.Save()
    Write-Host "바로가기 생성: $shortcutPath"
}

if (-not $NoLaunch) {
    Stop-TargetProcesses
    $running = @(Get-Process -Name 'exile-gpui' -ErrorAction SilentlyContinue)
    if ($running.Path -contains $dstExe) {
        Write-Host "트레이 또는 게임 메뉴에서 '재시작'을 선택하면 설치한 빌드로 바뀝니다."
    } elseif ($running.Count) {
        Write-Host '다른 위치에서 실행 중이거나 실행 경로를 확인할 수 없는 앱이 있어 새로 실행하지 않습니다.'
    } else {
        Start-Process -FilePath $dstExe -WorkingDirectory $installRoot
        Write-Host "실행 완료: $dstExe"
    }
}
