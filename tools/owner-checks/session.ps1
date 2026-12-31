#Requires -Version 7.0

function Read-SafetySnapshot {
    try {
        $dir = $env:EXILE_GPUI_HOME
        if (!$dir) { $dir = Join-Path $env:APPDATA 'Exile-GPUI' }
        $file = Get-Item -LiteralPath (Join-Path $dir 'poe1/state/safety.json') -ErrorAction Stop
        $history = ConvertFrom-Json -AsHashtable -InputObject ([IO.File]::ReadAllText($file.FullName)) -ErrorAction Stop
        if ($history.format_version -ne 1) { return }
        $entry = $history.commits[0]
        if ($entry.commit -notmatch '\A(local|[a-f0-9]{4,64})\z' -or $entry.opened -isnot [Collections.IDictionary]) { return }
        foreach ($n in @($entry.focus_taken) + @($entry.opened.Values)) {
            if ($n -isnot [long] -or $n -lt 0) { return }
        }
        [pscustomobject]@{
            Saved = $file.LastWriteTimeUtc.Ticks
            Commit = $entry.commit
            Focus = $entry.focus_taken
            Opened = $entry.opened
        }
    } catch { return }
}

function Get-SafetySummary($Session) {
    $before = $Session.Baseline
    $after = Read-SafetySnapshot
    if (!$before -or !$after -or $after.Saved -le $before.Saved -or $after.Commit -ne $before.Commit -or
        ($Session.AppCommit -ne 'unknown' -and $after.Commit -notlike "$($Session.AppCommit)*" -and
        !$Session.AppCommit.StartsWith($after.Commit)) -or $after.Focus -lt $before.Focus) {
        return '[미검증] 같은 빌드에서 점검 전후로 저장한 기록이 필요합니다.'
    }
    foreach ($key in $before.Opened.Keys) {
        if (!$after.Opened.Contains($key) -or $after.Opened[$key] -lt $before.Opened[$key]) {
            return '[미검증] 창을 연 횟수가 초기화됐습니다.'
        }
    }
    $changes = foreach ($key in $after.Opened.Keys) {
        $delta = $after.Opened[$key] - $before.Opened[$key]
        if ($delta) { "$key +$delta" }
    }
    "focus_taken $($after.Focus)회 (증가 +$($after.Focus - $before.Focus)) · opened $(if ($changes) { $changes -join ', ' } else { '변화 없음' })"
}

function Write-CheckFile($Path, [string]$Text) {
    $temp = "$Path.$([guid]::NewGuid()).tmp"
    try {
        [IO.File]::WriteAllText($temp, $Text)
        [IO.File]::Move($temp, $Path, $true)
    } finally { [IO.File]::Delete($temp) }
}

function Save-CheckSession($Session) {
    $state = $Session | Select-Object Date, AppCommit, Steps, Baseline
    Write-CheckFile $Session.StatePath (ConvertTo-Json $state -Depth 8)
    Write-CheckReport $Session
}

function Assert-CheckReportTarget($Session, [switch]$AllowLocked) {
    if (!(Test-Path -LiteralPath $Session.ReportPath)) { return }
    if (Test-Path -LiteralPath $Session.StatePath) {
        try {
            $header = Get-Content -LiteralPath $Session.ReportPath -TotalCount 1 -ErrorAction Stop
        } catch [IO.IOException] {
            if ($AllowLocked) { return }
            throw
        }
        if ($header -like '# 실게임 점검 결과 · *') { return }
    }
    throw '기존 점검표를 덮어쓸 수 없습니다. 다른 저장 폴더를 지정하세요.'
}

function Write-CheckReport($Session) {
    $ErrorActionPreference = 'Stop'
    try {
        Assert-CheckReportTarget $Session
        Write-CheckFile $Session.ReportPath (Get-CheckReportText $Session)
        $Session.ReportWarning = ''
    } catch {
        $Session.ReportWarning = '결과는 저장했지만 보고서를 갱신하지 못했습니다. 보고서 버튼을 눌러 다시 시도하세요.'
    }
}

function Get-CheckReportText($Session) {
    $results = @{}
    foreach ($group in ($Session.Steps | Group-Object Name)) {
        $statuses = $group.Group.Status
        $results[$group.Name] = if ('실패' -in $statuses) { '실패' }
            elseif ('통과' -notin $statuses) { '미검증' }
            elseif ($statuses -ne '통과') { '일부' }
            else { '통과' }
    }
    $report = foreach ($line in $Session.Template) {
        $line = $line -replace '\]\((manual)\.md#', ('](' + $Session.DocPrefix + '$1.md#')
        if ($line -eq '|  |  |') {
            "| $($Session.Date) | $($Session.AppCommit) |"
        } elseif ($line -match '^\| ([^|]+) \|' -and $results.ContainsKey(($Matches[1] -replace '`'))) {
            $name = $Matches[1] -replace '`'
            $line -replace '[^|]*\|$', " $($results[$name]) |"
        } else { $line }
    }
    $details = foreach ($step in $Session.Steps) {
        $note = [Net.WebUtility]::HtmlEncode($step.Note) -replace '[\r\n]+',' ' -replace '([\\`*_|~\[\]])','\$1'
        "- $($step.Target) · $($step.Name) · $($step.Action) · $($step.Status) $($step.Timestamp) $note".TrimEnd()
    }
    $report[0] = "# 실게임 점검 결과 · $($Session.Date)"
    ($report + '' + '## PoE1 안전 기록' + '' + (Get-SafetySummary $Session) + '' + '## 단계별 결과' + '' + $details + '') -join "`n"
}

function Get-CheckStepKey($Step) {
    $parts = foreach ($field in 'Name','Target','Action','Expected') {
        if ($Step.$field -isnot [string]) { throw "점검 단계에 $field 값이 필요합니다." }
        "$($Step.$field.Length):$($Step.$field)"
    }
    $parts -join ''
}

function Test-LegacyCheckPlan($Keys) {
    $bytes = [Text.Encoding]::UTF8.GetBytes(($Keys -join "`n"))
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $hash = $sha.ComputeHash($bytes) } finally { $sha.Dispose() }
    [BitConverter]::ToString($hash).Replace('-', '') -in @(
        '30F9EFD11B4714DA012C84D220ADA4465C9EF2C4C32EDC40231728E644E0B557'
        'ED44B76CD755D64689FC55A4B891238276E4F67D9154F392EC5AECC6C6477903'
    )
}

function Open-CheckSession {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$OutputDir,
        [ValidatePattern('\A(unknown|local|[a-f0-9]{4,64})\z')][string]$AppCommit = 'unknown'
    )
    $ErrorActionPreference = 'Stop'
    $template = Get-Content -LiteralPath (Join-Path $Root 'docs/testing/owner-checks-todo.md')
    $rows = foreach ($line in $template) {
        if ($line -match '^\| ([^|]+) \|.*\| (?:\[미검증\] )?\|$') { $Matches[1] -replace '`' }
    }
    $items = Get-Content -Raw -LiteralPath (Join-Path $Root 'tools/owner-checks/steps.json') | ConvertFrom-Json -NoEnumerate
    if (!$rows -or $items -isnot [array] -or !$items.Count -or
        (Compare-Object @($rows) @($items.Name | Sort-Object -Unique -CaseSensitive) -CaseSensitive)) {
        throw '점검 단계와 소유자 점검표의 항목이 일치하지 않습니다.'
    }
    $steps = @(foreach ($item in $items) {
        if ($item.Target -notin 'PoE1','PoE2','앱' -or
            ($item.Name -like 'PoE2 *' -and $item.Target -ne 'PoE2')) { throw '조작 대상을 확인하세요.' }
        foreach ($field in 'Name','Action','Expected') {
            if ($item.$field -isnot [string] -or !$item.$field.Trim()) { throw "점검 단계에 $field 값이 필요합니다." }
        }
        [pscustomobject]@{
            Name = $item.Name
            Target = $item.Target
            Action = $item.Action
            Expected = $item.Expected
            Status = '미검증'
            Note = ''
            Timestamp = ''
        }
    })
    $dir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
    $docs = [IO.Path]::GetRelativePath($dir, (Join-Path $Root 'docs/testing')).Replace('\','/')
    $session = [pscustomobject]@{
        StatePath = Join-Path $dir 'session.json'
        ReportPath = Join-Path $dir 'owner-checks-todo.md'
        ReportWarning = ''
        DocPrefix = $docs.Replace('$','$$').Replace(' ','%20') + '/'
        Date = Get-Date -Format 'yyyy-MM-dd'
        AppCommit = $AppCommit
        Template = $template
        Plan = $items
        Steps = $steps
        Baseline = Read-SafetySnapshot
    }
    $migrate = $false
    if (Test-Path -LiteralPath $session.StatePath) {
        $saved = Get-Content -Raw -LiteralPath $session.StatePath | ConvertFrom-Json -AsHashtable
        if ($saved.AppCommit -isnot [string] -or $saved.AppCommit -notmatch '\A(unknown|local|[a-f0-9]{4,64})\z' -or
            ($AppCommit -ne 'unknown' -and $saved.AppCommit -ne $AppCommit) -or $saved.Steps -isnot [array]) {
            throw '앱 커밋이나 점검 단계가 다릅니다. 다른 저장 폴더를 지정하세요.'
        }
        $priorKeys = @(foreach ($prior in $saved.Steps) {
            if ($prior.Status -isnot [string] -or $prior.Status -notin '미검증','통과','실패','건너뜀' -or
                $prior.Note -isnot [string] -or $prior.Timestamp -isnot [string] -or
                ($prior.Status -ne '미검증' -and $prior.Timestamp -notmatch '^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d$') -or
                ($prior.Status -eq '미검증' -and $prior.Timestamp) -or ($prior.Status -eq '실패' -and !$prior.Note.Trim())) {
                throw '저장한 점검 결과가 올바르지 않습니다.'
            }
            Get-CheckStepKey $prior
        })
        $keys = @(foreach ($step in $steps) { Get-CheckStepKey $step })
        $migrate = ![string]::Equals(($priorKeys -join "`n"), ($keys -join "`n"), [StringComparison]::Ordinal)
        if ($migrate -and !(Test-LegacyCheckPlan $priorKeys)) {
            throw '저장한 점검 단계가 달라졌습니다. 다른 저장 폴더를 지정하세요.'
        }
        for ($i = 0; $i -lt $steps.Count; $i++) {
            $step = $steps[$i]
            $index = if ($migrate) { [array]::IndexOf($priorKeys, $keys[$i]) } else { $i }
            if ($index -lt 0) { continue }
            $prior = $saved.Steps[$index]
            $step.Status = $prior.Status
            $step.Note = $prior.Note
            $step.Timestamp = $prior.Timestamp
        }
        $session.Date = $saved.Date
        $session.AppCommit = $saved.AppCommit
        $session.Baseline = $saved.Baseline
    }
    Assert-CheckReportTarget $session -AllowLocked
    [void][IO.Directory]::CreateDirectory($dir)
    if ($migrate) {
        [IO.File]::Copy($session.StatePath, (Join-Path $dir "session.legacy.$([guid]::NewGuid()).json"))
    }
    Save-CheckSession $session
    $session
}

function Set-CheckResult {
    param(
        [Parameter(Mandatory)]$Session,
        [Parameter(Mandatory)][int]$Index,
        [Parameter(Mandatory)][ValidateSet('미검증','통과','실패','건너뜀')][string]$Status,
        [string]$Note = ''
    )
    if ($Index -lt 0 -or $Index -ge $Session.Steps.Count) { throw '점검 단계 번호가 범위를 벗어났습니다.' }
    $step = $Session.Steps[$Index]
    if ($Status -eq '실패' -and !$Note.Trim()) { throw '어떤 문제가 있었나요? 증상만 적어 주세요.' }
    $updated = $step.PSObject.Copy()
    $updated.Status = $Status
    $updated.Note = $Note.Trim()
    $updated.Timestamp = if ($Status -eq '미검증') { '' } else { Get-Date -Format 'yyyy-MM-dd HH:mm:ss' }
    $Session.Steps[$Index] = $updated
    try { Save-CheckSession $Session }
    catch {
        $Session.Steps[$Index] = $step
        throw
    }
}
