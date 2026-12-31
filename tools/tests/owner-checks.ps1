#Requires -Version 7.0
param([string]$LegacyPlan)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../owner-checks/session.ps1"

function Assert-Rejected([scriptblock]$Action) {
    try { & $Action } catch { return }
    throw "거부해야 하는 작업을 허용했습니다. $Action"
}

$root = Join-Path ([IO.Path]::GetTempPath()) "owner-checks-$([guid]::NewGuid())"
$previous = $env:EXILE_GPUI_HOME
try {
    $env:EXILE_GPUI_HOME = "$root/home"
    $out = "$root/results"
    $file = "$root/home/poe1/state/safety.json"
    $plan = "$root/tools/owner-checks/steps.json"
    foreach ($subdir in 'docs/testing','tools/owner-checks','home/poe1/state') {
        [void][IO.Directory]::CreateDirectory("$root/$subdir")
    }
    $template = "$root/docs/testing/owner-checks-todo.md"
    Copy-Item -LiteralPath "$PSScriptRoot/../../docs/testing/owner-checks-todo.md" -Destination $template
    $original = Get-Content -Raw -LiteralPath $template
    $names = foreach ($line in ($original -split '\r?\n')) {
        if ($line -match '^\| ([^|]+) \|.*\| (?:\[미검증\] )?\|$') { $Matches[1] -replace '`' }
    }
    $items = foreach ($name in @($names[0]) + $names) {
        $target = if ($name -like 'PoE2 *') { 'PoE2' } else { 'PoE1' }
        @{ Name = $name; Target = $target; Action = "시험 $name"; Expected = '정상' }
    }
    $items | ConvertTo-Json | Set-Content -LiteralPath $plan
    Assert-Rejected { Open-CheckSession $root "$root/docs/testing" }
    if ((Get-Content -Raw -LiteralPath $template) -cne $original) { throw '원본 변경' }
    $missing = Open-CheckSession $root "$root/no-record"
    if ((Get-SafetySummary $missing) -notmatch '미검증') { throw '기록 없음' }
    $history = @{ format_version = 1; commits = @(@{ commit = 'abcdef01'; focus_taken = 0; opened = @{ Search = 4 } }) }
    $history | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $file
    [IO.File]::SetLastWriteTimeUtc($file, [datetime]::UtcNow.AddSeconds(-10))
    $session = Open-CheckSession $root $out 'abcdef01'
    if ((Get-SafetySummary $session) -notmatch '미검증') { throw '갱신 전 기록' }
    if ($session.Steps.Count -ne $items.Count -or ($session.Steps.Status -ne '미검증')) { throw '초기 판정' }
    Assert-Rejected { Set-CheckResult $session -1 '통과' }
    Assert-Rejected { Set-CheckResult $session 0 '실패' '  ' }
    $locked = Open-CheckSession $root "$root/locked" 'abcdef01'
    $handle = [IO.File]::Open($locked.ReportPath, 'Open', 'Read', 'None')
    try {
        Set-CheckResult $locked 0 '실패' '보고서 잠김'
        $reopened = Open-CheckSession $root "$root/locked"
        foreach ($view in $locked, $reopened) {
            if (!$view.ReportWarning -or $view.Steps[0].Status -ne '실패' -or
                $view.Steps[0].Note -cne '보고서 잠김') { throw '보고서 잠금 중 판정 복원 실패' }
        }
    } finally { $handle.Dispose() }
    Write-CheckReport $locked
    if ($locked.ReportWarning -or !(Get-Content -Raw -LiteralPath $locked.ReportPath).Contains('보고서 잠김')) {
        throw '잠금 해제 후 보고서 갱신 실패'
    }
    $handle = [IO.File]::Open($locked.StatePath, 'Open', 'Read', 'Read')
    try {
        Assert-Rejected { Set-CheckResult $locked 0 '통과' }
        $disk = Get-Content -Raw -LiteralPath $locked.StatePath | ConvertFrom-Json
        if ($locked.Steps[0].Status -ne '실패' -or $disk.Steps[0].Status -ne '실패') {
            throw '세션 저장 실패 후 판정 불일치'
        }
    } finally { $handle.Dispose() }
    foreach ($case in @(
        @(0,'건너뜀','미검증'), @(1,'통과','일부'), @(0,'통과','통과'), @(1,'실패','실패')
    )) {
        Set-CheckResult $session $case[0] $case[1] "키 | 고착`n<태그>"
        $row = Get-Content -LiteralPath $session.ReportPath | Where-Object { $_.Replace('`','').StartsWith("| $($names[0]) |") }
        if (!$row.EndsWith("| $($case[2]) |")) { throw "판정 오류 $row" }
    }
    $report = Get-Content -Raw -LiteralPath $session.ReportPath
    if (!$report.Contains('키 \| 고착 &lt;태그&gt;') -or $report -notmatch 'PoE1 안전 기록' -or
        $report -notmatch '\d{4}-\d\d-\d\d \| abcdef01' -or $report -notmatch '실패 \d{4}-\d\d-\d\d \d\d:\d\d:\d\d') {
        throw '보고서의 메모, 안전 기록, 날짜 또는 시각 오류'
    }
    $history.commits[0].focus_taken = 1
    $history.commits[0].opened = @{ Search = 6; Tree = 1 }
    $history | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $file
    $items[1].Guide = @('새 안내', '다음 조작')
    $items | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $plan
    $resumed = Open-CheckSession $root $out
    if ($resumed.Plan[1].Guide[0] -ne '새 안내' -or $resumed.Steps[1].Timestamp -ne $session.Steps[1].Timestamp) {
        throw '안내 변경 후 점검 결과 복원 실패'
    }
    if ($resumed.AppCommit -ne 'abcdef01' -or $resumed.Steps[1].Status -ne '실패' -or
        $resumed.Steps[1].Note -ne "키 | 고착`n<태그>") { throw '판정 복원' }
    $hint = (Get-SafetySummary $resumed)
    if ($hint -notmatch 'focus_taken 1회 .*\+1' -or $hint -notmatch 'Search \+2' -or $hint -notmatch 'Tree \+1') {
        throw "안전 기록 차이 오류 $hint"
    }
    if (!(Get-Content -Raw -LiteralPath $resumed.ReportPath).Contains($hint) -or
        $resumed.Steps[1].Status -ne '실패') { throw '안전 기록과 수동 판정' }
    $history.commits[0].focus_taken = 0
    $history | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $file
    foreach ($entry in @(
        @{ commit = 'abcdef01'; focus_taken = 3; opened = @{ Search = 1 } },
        @{ commit = 'ffffff01'; focus_taken = 3; opened = @{ Search = 6 } }
    )) {
        $history.commits = @($entry)
        $history | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $file
        if ((Get-SafetySummary $resumed) -notmatch '미검증') { throw '안전 기록 초기화 또는 커밋 변경' }
    }
    Assert-Rejected { Open-CheckSession $root $out '12345678' }
    $items[0].Expected = '수정'
    $items | ConvertTo-Json | Set-Content -LiteralPath $plan
    Assert-Rejected { Open-CheckSession $root $out }
    $items[0].Name = '없는 항목'
    $items | ConvertTo-Json | Set-Content -LiteralPath $plan
    Assert-Rejected { Open-CheckSession $root "$root/invalid" }
    $repo = (Resolve-Path "$PSScriptRoot/../..").Path
    $dir = "$root/reconnect"
    $current = Open-CheckSession $repo $dir
    $old = [Collections.Generic.List[object]]::new()
    $old.AddRange([object[]]$current.Steps)
    $old.Insert(13, [pscustomobject]@{
        Name = '게임을 다시 켰을 때 가이드와 입력'
        Target = 'PoE1'
        Action = '앱을 켜 둔 채 PoE1을 완전히 종료한 뒤 같은 캐릭터로 돌아오세요.'
        Expected = '게임 종료 후 오버레이가 사라집니다. 재접속하면 이전 가이드 단계가 보이고 게임이 첫 키 입력을 받습니다.'
        Status = '실패'; Note = '재접속 시험'; Timestamp = '2026-12-01 10:00:00'
    })
    $old[14].Status = '실패'
    $old[14].Note = '다음 단계의 기록'
    $old[14].Timestamp = '2026-12-01 10:01:00'
    $saved = @{ Date = '2026-12-01'; AppCommit = 'local'; Steps = $old; Baseline = $null }
    $saved | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $current.StatePath
    $before = Get-FileHash -LiteralPath $current.StatePath
    $new = Open-CheckSession $repo $dir
    if ($new.Steps.Count -ne 21 -or $new.Steps.Name -contains $old[13].Name -or
        $new.Steps[13].Note -cne $old[14].Note -or $new.Steps[13].Status -ne '실패' -or
        $new.Steps[13].Timestamp -ne $old[14].Timestamp) { throw '재접속 항목 제외 후 판정 이관 실패' }
    $null = Open-CheckSession $repo $dir
    $backup = @(Get-ChildItem -LiteralPath $dir -Filter 'session.legacy.*.json')
    if ($backup.Count -ne 1 -or (Get-FileHash -LiteralPath $backup[0].FullName).Hash -ne $before.Hash) {
        throw '재접속 판정과 메모가 든 원본 백업 오류'
    }
    if ($LegacyPlan) {
        $legacy = Get-Content -Raw -LiteralPath $LegacyPlan | ConvertFrom-Json
        $old = foreach ($item in $legacy) {
            $item | Select-Object Name, Target, Action, Expected, @{n='Status';e={'실패'}},
                @{n='Note';e={$_.Action}}, @{n='Timestamp';e={'2026-12-01 10:00:00'}}
        }
        $dir = "$root/legacy"
        [void][IO.Directory]::CreateDirectory($dir)
        $state = "$dir/session.json"
        $saved = @{ Date = '2026-12-01'; AppCommit = 'abcdef01'; Steps = $old; Baseline = $null }
        $legacy[0].Action += ' 수정'
        $legacy[1], $legacy[0] | ConvertTo-Json | Set-Content -LiteralPath $plan
        @('# 시험', "| $($legacy[0].Name) | 내용 | |", "| $($legacy[1].Name) | 내용 | |") | Set-Content -LiteralPath $template
        $old[-1].Note = ''
        $saved | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $state
        Assert-Rejected { Open-CheckSession $root $dir }
        $old[-1].Note = '이전 결과'
        $saved | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $state
        $before = Get-FileHash -LiteralPath $state
        Assert-Rejected { Open-CheckSession $root $dir '12345678' }
        $new = Open-CheckSession $root $dir
        if ($new.Steps[0].Note -cne $old[1].Action -or $new.Steps[0].Status -ne '실패' -or
            $new.Steps[1].Status -ne '미검증' -or $new.Steps[1].Note) { throw '이전 결과 이관 오류' }
        $null = Open-CheckSession $root $dir
        $backup = @(Get-ChildItem -LiteralPath $dir -Filter 'session.legacy.*.json')
        if ($backup.Count -ne 1 -or (Get-FileHash -LiteralPath $backup[0].FullName).Hash -ne $before.Hash) {
            throw '기존 점검 기록 백업 오류'
        }
    }
    '실게임 점검 세션 테스트 통과'
} finally {
    $env:EXILE_GPUI_HOME = $previous
    if ((Split-Path $root -Leaf) -match '^owner-checks-[0-9a-f-]{36}$' -and (Test-Path -LiteralPath $root)) {
        Remove-Item -LiteralPath $root -Force -Recurse
    }
}
