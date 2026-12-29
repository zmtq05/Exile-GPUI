#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$temp = Join-Path ([IO.Path]::GetTempPath()) "demo-reset-$([Guid]::NewGuid())"
$previous = $env:EXILE_GPUI_HOME
function Get-Process { }
try {
    $null = New-Item -ItemType Directory -Path $temp
    Copy-Item -LiteralPath "$PSScriptRoot/../demo.ps1" -Destination $temp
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
