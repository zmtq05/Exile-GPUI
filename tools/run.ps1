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

function Get-ExileProcesses {
    Get-Process -Name 'exile-gpui' -ErrorAction SilentlyContinue | ForEach-Object {
        $procPath = $null
        try {
            $procPath = $_.Path
        } catch {
            $procPath = $null
        }
        [PSCustomObject]@{
            Process = $_
            Path    = if ($procPath) { [System.IO.Path]::GetFullPath($procPath) } else { $null }
        }
    }
}

function Test-TargetProcess {
    param($Item)
    return $Item.Path -and $Item.Path.StartsWith($targetRoot, [System.StringComparison]::OrdinalIgnoreCase)
}

function Stop-TargetProcesses {
    foreach ($item in Get-ExileProcesses) {
        if (Test-TargetProcess $item) {
            Write-Host "target/ 잠금 해제: $($item.Path)"
            Stop-Process -InputObject $item.Process -Force -ErrorAction SilentlyContinue
            Wait-Process -InputObject $item.Process -Timeout 5 -ErrorAction SilentlyContinue
        }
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

$external = @(Get-ExileProcesses | Where-Object { -not (Test-TargetProcess $_) })
if ($external.Count -gt 0) {
    Write-Host "target/ 밖에서 실행 중이거나 경로를 확인할 수 없는 exile-gpui.exe가 있습니다. 기존 앱의 트레이 또는 메뉴에서 '다시 시작'을 선택해 새 빌드로 교체하세요."
} elseif (Test-Path -LiteralPath $srcExe -PathType Leaf) {
    $null = New-Item -ItemType Directory -Force -Path $installRoot
    Copy-Item -LiteralPath $srcExe -Destination $dstExe -Force
    if (Test-Path -LiteralPath $srcPdb -PathType Leaf) {
        Copy-Item -LiteralPath $srcPdb -Destination $dstPdb -Force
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

if ($external.Count -gt 0) {
    exit 0
}

if (-not $NoLaunch) {
    Stop-TargetProcesses
    $prevDevBin = $env:EXILE_GPUI_DEV_BIN
    $env:EXILE_GPUI_DEV_BIN = $srcExe
    try {
        Start-Process -FilePath $dstExe -WorkingDirectory $installRoot
    } finally {
        if ($null -eq $prevDevBin) {
            Remove-Item Env:EXILE_GPUI_DEV_BIN -ErrorAction SilentlyContinue
        } else {
            $env:EXILE_GPUI_DEV_BIN = $prevDevBin
        }
    }
    Write-Host "실행 완료: $dstExe"
}
