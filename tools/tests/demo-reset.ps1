#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$temp = Join-Path ([IO.Path]::GetTempPath()) "demo-reset-$([Guid]::NewGuid())"
$previous = $env:EXILE_GPUI_HOME
function Get-Process { $candidates }
try {
    $null = New-Item -ItemType Directory -Path $temp
    foreach ($script in 'demo.ps1', 'dummy-game.ps1', 'dummy-game-path.ps1') {
        $bytes = [IO.File]::ReadAllBytes("$PSScriptRoot/../$script")
        if ([BitConverter]::ToString($bytes, 0, 3) -ne 'EF-BB-BF') {
            throw "Windows PowerShell 5.1에서 한글을 읽으려면 $script 파일에 UTF-8 BOM이 필요합니다."
        }
    }
    Copy-Item -LiteralPath "$PSScriptRoot/../demo.ps1", "$PSScriptRoot/../dummy-game-path.ps1" -Destination $temp
    . "$temp/dummy-game-path.ps1"
    $candidates = @()
    foreach ($game in 'poe1','poe2') {
        $folder = if ($game -eq 'poe2') { 'Path of Exile 2' } else { 'Path of Exile' }
        $expected = "$temp\$folder\PathOfExile_x64_KG.exe"
        if ((Get-DummyGamePath $game $temp -Demo) -cne $expected) { throw '더미 실행 경로 오류' }
    }
    $candidates = @([pscustomobject]@{ Path = $expected.ToUpperInvariant(); Id = 7 })
    if ((Get-DummyGamePath poe2 "$temp\") -cne $expected -or (Get-DummyGamePath poe2 $temp -Demo)) {
        throw '기존 더미 창이 있으면 데모만 중단해야 합니다.'
    }
    foreach ($path in $null, "$temp-backup\PathOfExile_KG.exe") {
        $candidates = @([pscustomobject]@{ Path = $path; Id = 7 })
        if ((Get-DummyGamePath poe1 $temp) -or (Get-DummyGamePath poe1 $temp -Demo) -or
            !(Get-DummyGamePath poe1 $temp -NoLaunch)) { throw '실제 게임 실행 중 더미 보호 오류' }
    }
    $null = New-Item -ItemType File -Path $expected -Force
    & "$PSScriptRoot/../dummy-game.ps1" -Game poe2 -RootDir $temp
    try {
        & "$PSScriptRoot/../dummy-game.ps1" -Game poe2 -RootDir $temp -NoLaunch
        throw '-NoLaunch에서 기존 실행 파일을 확인하지 않았습니다.'
    } catch {
        if ($_.Exception.Message -notlike '더미 게임이 아닌 파일이 있습니다.*') { throw }
    }
    $candidates = @()
    # 초기화 직후 멈춰 실제 게임과 앱을 띄우지 않는다.
    Set-Content -LiteralPath "$temp/dummy-game.ps1" -Value "throw 'dummy'"
    $demo = Join-Path $temp 'demo'
    $state = Join-Path $demo 'poe1'
    $aliasPath = Join-Path $temp 'alias'
    $null = New-Item -ItemType Directory -Path $demo
    $null = New-Item -ItemType Junction -Path $aliasPath -Target $demo
    $drive = 90..68 | ForEach-Object { "$([char]$_):" } |
        Where-Object { "$_\" -notin [IO.Directory]::GetLogicalDrives() } | Select-Object -First 1
    if (-not $drive) { throw '테스트용 빈 드라이브 문자가 없습니다.' }
    subst.exe $drive $temp
    if ($LASTEXITCODE) { throw '테스트용 드라이브 연결 실패' }
    $mapped = $true
    foreach ($case in @(
        @{ home = $demo; demo = "$drive\demo" }
        @{ home = "$demo/POE1"; demo = $demo }
        @{ home = "$state/profile"; demo = $demo }
        @{ home = $temp; demo = $demo }
        @{ home = $temp; demo = "$demo/new"; absent = $true }
        @{ home = $state; demo = $demo; relative = $true }
        @{ home = $state; demo = $aliasPath }
        @{ home = "$aliasPath/poe1"; demo = $demo }
        @{ home = "$temp/linked-game"; demo = $demo; linkedGame = $true }
        @{ home = "$state-backup"; demo = $demo; nested = $true }
        @{ home = "$state-backup"; demo = $demo; allow = $true }
    )) {
        $env:EXILE_GPUI_HOME = if ($case.relative) { 'demo\poe1' } else { $case.home }
        if ($case.linkedGame) {
            $null = New-Item -ItemType Directory -Path $case.home
            $link = New-Item -ItemType Junction -Path "$($case.home)/poe1" -Target $state
        }
        $slots = Join-Path $case.home 'poe1/state/slots'
        $null = New-Item -ItemType Directory -Path $slots -Force
        Set-Content -LiteralPath "$slots/save" -Value 'keep'
        if ($case.nested) {
            $link = New-Item -ItemType Junction -Path "$state/link" -Target $slots
        }
        $marker = Join-Path $state 'demo-save'
        Set-Content -LiteralPath $marker -Value 'preserve'
        foreach ($reset in $false, $true) {
            $reason = ''
            try {
                & "$temp/demo.ps1" -Game poe1 -Reset:$reset -DemoHome $case.demo -AppExe "$temp/demo.ps1"
            } catch {
                $reason = $_.Exception.Message
            }
            if ((Get-Content -LiteralPath "$slots/save") -ne 'keep') { throw '슬롯 손상' }
            if (-not $reset -and (Get-Content -LiteralPath $marker) -ne 'preserve') { throw '데모 상태 손상' }
            if ($case.allow) {
                if ($reason -ne 'dummy' -or ($reset -and (Test-Path -LiteralPath $state))) { throw "초기화 실패 $reason" }
            } elseif ($reason -notlike '*-DemoHome*' -or
                      ($case.absent -and (Test-Path -LiteralPath $case.demo))) {
                throw "초기화를 쓰기 전에 거부하지 않았습니다. $reason"
            }
        }
        if ($case.nested -or $case.linkedGame) { $link.Delete() }
    }
} finally {
    if ($mapped) { subst.exe $drive /D }
    $env:EXILE_GPUI_HOME = $previous
    Remove-Item -LiteralPath $temp -Recurse -Force
}
