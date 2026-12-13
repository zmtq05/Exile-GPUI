[CmdletBinding()]
param(
    [ValidateSet('poe1', 'poe2')] [string]$Game = 'poe1',
    [string]$Scenario,
    [switch]$Reset,
    [string]$AppExe = (Join-Path $env:LOCALAPPDATA 'Exile-GPUI\exile-gpui.exe'),
    [string]$DemoHome = (Join-Path $env:LOCALAPPDATA 'Exile-GPUI\demo-home')
)
# 실제 슬롯·맵 기록을 건드리지 않도록 별도 EXILE_GPUI_HOME에서 앱과 더미 게임을 함께 켠다.
$ErrorActionPreference = 'Stop'
$AppExe = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($AppExe)
$DemoHome = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DemoHome)
if (-not (Test-Path -LiteralPath $AppExe -PathType Leaf)) {
    throw "앱 실행 파일이 없습니다. 먼저 .\tools\run.ps1 -NoLaunch 를 실행하세요. $AppExe"
}
# 단일 실행 잠금 때문에 이미 켜진 앱이 있으면 데모 앱이 뜨지 않는다. 켜진 앱은 종료하지 않는다.
if (Get-Process -Name 'exile-gpui' -ErrorAction SilentlyContinue) {
    Write-Warning 'Exile-GPUI가 이미 실행 중입니다. 직접 종료한 뒤 다시 실행하세요.'
    return
}
$dummyRoot = (Join-Path $env:LOCALAPPDATA 'Exile-GPUI\dummy-game') + '\'
$folder = if ($Game -eq 'poe2') { 'Path of Exile 2' } else { 'Path of Exile' }
$dummyExe = Join-Path $dummyRoot "$folder\PathOfExile_x64_KG.exe"
foreach ($p in Get-Process -Name PathOfExile_KG,PathOfExile_x64_KG -ErrorAction SilentlyContinue) {
    if (-not $p.Path -or -not $p.Path.StartsWith($dummyRoot, [StringComparison]::OrdinalIgnoreCase)) {
        Write-Warning "실제 게임이 실행 중이거나 경로를 확인할 수 없습니다 (PID $($p.Id)). 데모를 중단합니다."
        return
    }
    # 앱이 다른 게임의 더미 창에 붙지 않도록 이미 켜진 더미는 받지 않는다.
    Write-Warning "더미 게임이 이미 실행 중입니다 (PID $($p.Id)). 닫은 뒤 다시 실행하세요."
    return
}
$realHome = if ($env:EXILE_GPUI_HOME) { $env:EXILE_GPUI_HOME } else { Join-Path $env:APPDATA 'Exile-GPUI' }
if ([IO.Path]::GetFullPath($realHome).TrimEnd('\') -ieq $DemoHome.TrimEnd('\')) {
    throw "데모 폴더가 사용 중인 앱 폴더와 같습니다. 다른 -DemoHome을 지정하세요."
}
[IO.Directory]::CreateDirectory($DemoHome) | Out-Null
if ($Reset) {
    # 게임별 상태 폴더만 지운다. 데이터 팩 연결과 설정은 남긴다.
    $state = Join-Path $DemoHome $Game
    if (Test-Path -LiteralPath $state) {
        Remove-Item -LiteralPath $state -Recurse -Force
        Write-Host "데모 상태 초기화: $state"
    }
}
# 실행 파일 옆에 데이터 팩이 없으면 앱은 홈 폴더의 팩을 쓴다. 복사 대신 실제 홈의 팩을 연결한다.
$exeDir = Split-Path -Parent $AppExe
foreach ($name in 'datapack', 'datapack-poe2') {
    $link = Join-Path $DemoHome $name
    $source = Join-Path $realHome $name
    if ((Test-Path -LiteralPath (Join-Path $exeDir $name)) -or (Test-Path -LiteralPath $link)) { continue }
    if (Test-Path -LiteralPath $source -PathType Container) {
        New-Item -ItemType Junction -Path $link -Target $source | Out-Null
        Write-Host "데이터 팩 연결: $link -> $source"
    }
}
# 더미 게임을 먼저 켜야 앱이 시작할 때 게임 종류를 맞게 고른다.
$dummyArgs = @{ Game = $Game }
if ($Scenario) { $dummyArgs.Scenario = $Scenario }
& (Join-Path $PSScriptRoot 'dummy-game.ps1') @dummyArgs
# 앱이 시작할 때 더미 창을 봐야 저장된 다른 게임으로 시작했다가 다시 시작하지 않는다.
$deadline = (Get-Date).AddSeconds(15)
while (-not (Get-Process -Name PathOfExile_x64_KG -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -ieq $dummyExe -and $_.MainWindowHandle -ne [IntPtr]::Zero })) {
    if ((Get-Date) -gt $deadline) { throw "더미 게임 창이 뜨지 않았습니다. $dummyExe" }
    Start-Sleep -Milliseconds 200
}
$previous = $env:EXILE_GPUI_HOME
try {
    $env:EXILE_GPUI_HOME = $DemoHome
    Start-Process -FilePath $AppExe -WorkingDirectory $exeDir
} finally {
    $env:EXILE_GPUI_HOME = $previous
}
Write-Host "데모 실행: 홈 $DemoHome"
Write-Host '오버레이가 뜬 뒤 더미 창의 "다음 (F8)" 또는 "자동 재생"을 누르세요.'
