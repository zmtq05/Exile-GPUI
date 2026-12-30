#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../owner-checks/game.ps1"

function Get-Process { $script:candidates }
function New-Candidate($folder, $handle, $exe = 'PathOfExile_KG.exe', $title = 'Path of Exile') {
    [pscustomobject]@{ Path = "C:\Games\$folder\$exe"; MainWindowHandle = [IntPtr]$handle; MainWindowTitle = $title }
}
$one = New-Candidate 'pathofexile' 1 'PATHOFEXILE_X64_KG.EXE'
$candidates = @()
if (Get-CheckGameWindow PoE1) { throw "게임 창이 없거나 모호합니다." }
$candidates = @(
    New-Candidate 'Path of Exile' 2 'other.exe'
    New-Candidate 'Path of Exile' 3 'PathOfExile_KG.exe' 'Path of Exile (Dummy)'
    New-Candidate 'Path of Exile backup' 4
    New-Candidate 'Path of Exile' 0
)
if (Get-CheckGameWindow PoE1) { throw "게임 창이 없거나 모호합니다." }
$candidates += $one
if ((Get-CheckGameWindow PoE1) -ne 1) { throw "PoE1 창 누락" }
$candidates += New-Candidate 'Path of Exile' 5
if (Get-CheckGameWindow PoE1) { throw "게임 창이 없거나 모호합니다." }
foreach ($folder in 'Path of Exile 2', 'Path of Exile2', 'PathOfExile2', 'Path of Exile II', 'pathofexileii') {
    $candidates = $one, (New-Candidate $folder 6)
    if ((Get-CheckGameWindow PoE2) -ne 6) { throw "PoE2 창 누락" }
    if ((Get-CheckGameWindow PoE1) -ne 1) { throw "두 게임 구분 실패" }
}
'게임 창 구분 테스트 통과'
