#requires -Version 7.0
using namespace System.Windows.Forms
using namespace System.Drawing

[CmdletBinding()]
param(
    [ValidateSet('Auto','PoE1','PoE2','앱')][string]$Game = 'Auto',
    [string]$AppCommit = 'unknown',
    [string]$OutputDir = (Join-Path $PSScriptRoot '../target/owner-checks'),
    [switch]$SmokeTest
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'Windows에서 pwsh -STA -File tools/owner-checks.ps1 명령으로 실행하세요.'
}
. (Join-Path $PSScriptRoot 'owner-checks/session.ps1')
. (Join-Path $PSScriptRoot 'owner-checks/game.ps1')
$root = Split-Path $PSScriptRoot
if ($SmokeTest) {
    if ($Game -eq 'Auto') { $Game = 'PoE2' }
    $OutputDir = Join-Path ([IO.Path]::GetTempPath()) "owner-checks-test-$([guid]::NewGuid())"
}
Add-Type -AssemblyName System.Windows.Forms
. "$PSScriptRoot/owner-checks/quick-button.ps1"
[void][Application]::SetHighDpiMode('SystemAware')
[Application]::EnableVisualStyles()
$form = [Form]::new()
$form.StartPosition = 'Manual'
$form.Location = [Point]::new(12, 12)
$form.TopMost = $true
$form.MaximizeBox = $false
$form.FormBorderStyle = 'FixedSingle'
$form.BackColor = '#17212E'
$form.ForeColor = '#F1F5F9'
$form.Font = [Font]::new('Malgun Gothic', 10)
$scale = $form.DeviceDpi / 96
$width = [int](350 * $scale)
$gap = [int](6 * $scale)
$body = [FlowLayoutPanel]@{
    Dock = 'Fill'
    FlowDirection = 'TopDown'
    WrapContents = $false
    AutoScroll = $true
    Padding = [Padding]::new(2 * $gap)
}
$form.Controls.Add($body)

function Add-CheckLabel([string]$Text, [string]$Color = '#F1F5F9') {
    $label = [Label]@{
        Text = $Text
        ForeColor = $Color
        AutoSize = $true
        MaximumSize = [Size]::new($width, 0)
        Margin = [Padding]::new(0, 0, 0, $gap)
        UseMnemonic = $false
    }
    $body.Controls.Add($label)
    return $label
}

function Add-CheckRow {
    $row = [FlowLayoutPanel]@{
        Width = $width
        Height = [int](34 * $scale)
        Margin = [Padding]::new(0, 0, 0, $gap)
        WrapContents = $false
    }
    $body.Controls.Add($row)
    return $row
}

function Add-CheckButton($Row, $Text, $Count, $Handler, $Color = '#34485F', [switch]$Quick) {
    $button = if ($Quick) { [OwnerChecks.QuickButton]::new() } else { [Button]::new() }
    $button.Text = $Text
    $button.FlatStyle = 'Flat'
    $button.BackColor = $Color
    $button.Width = [math]::Floor(($width + $gap) / $Count) - $gap
    $button.Height = $Row.Height
    $button.Margin = [Padding]::new(0, 0, $gap, 0)
    $button.FlatAppearance.BorderSize = 0
    $button.Add_Click($Handler)
    $Row.Controls.Add($button)
    return $button
}

$tabs = Add-CheckRow
foreach ($name in 'PoE2','PoE1','앱') {
    [void](Add-CheckButton $tabs $name 3 { Select-Group $this.Text } -Quick)
}
$progressLabel = Add-CheckLabel '' '#7EE3CD'
$jump = [ComboBox]@{
    DropDownStyle = 'DropDownList'
    Width = $width
    Margin = [Padding]::new(0, 0, 0, $gap)
    AccessibleName = '점검 항목'
}
$body.Controls.Add($jump)
$action = Add-CheckLabel ''
$expected = Add-CheckLabel '' '#9FE9D8'
$action.MinimumSize = [Size]::new(0, $form.Font.Height * 3)
$expected.MinimumSize = [Size]::new(0, $form.Font.Height * 2)

$outcomes = Add-CheckRow
$pass = Add-CheckButton $outcomes '통과' 3 { Save-QuickResult '통과' } '#087665' -Quick
$skip = Add-CheckButton $outcomes '나중에' 3 { Save-QuickResult '건너뜀' } -Quick
$fail = Add-CheckButton $outcomes '실패' 3 {
    if ($note.Visible) { Save-Observation '실패' }
    else {
        $note.Visible = $true
        $fail.Text = '실패 저장'
        $message.Text = '증상만 적고 Enter를 누르세요. ESC로 취소합니다.'
        [void]$note.Focus()
    }
} '#96384A'
$note = [TextBox]@{
    Width = $width
    Margin = [Padding]::new(0, 0, 0, $gap)
    AccessibleName = '실패 증상'
    PlaceholderText = '증상만 입력하세요. 개인정보는 빼 주세요.'
    MaxLength = 120
}
$note.Add_KeyDown({
    if ($_.KeyCode -eq 'Enter') {
        $_.SuppressKeyPress = $true
        Save-Observation '실패'
    } elseif ($_.KeyCode -eq 'Escape') {
        $_.SuppressKeyPress = $true
        Show-CheckStep
    }
})
$body.Controls.Add($note)
$nav = Add-CheckRow
$previous = Add-CheckButton $nav '이전' 4 { $jump.SelectedIndex-- } -Quick
$next = Add-CheckButton $nav '다음' 4 { $jump.SelectedIndex++ } -Quick
$edit = Add-CheckButton $nav '결과 수정' 4 { Show-CheckStep -Editing:(!$outcomes.Enabled) } -Quick
[void](Add-CheckButton $nav '보고서' 4 {
    Write-CheckReport $session
    Update-CheckLayout
    if ($session.ReportWarning) { return }
    try {
        Invoke-Item -LiteralPath $session.ReportPath
    }
    catch { $message.Text = "보고서를 열지 못했습니다. $($session.ReportPath)" }
})
$reportWarning = Add-CheckLabel '' '#FFD58D'
$message = Add-CheckLabel '' '#FFD58D'

function Update-CheckLayout {
    $reportWarning.Text = $session.ReportWarning
    $reportWarning.Visible = [bool]$session.ReportWarning
    $extra = if ($session.Plan[$indices[$jump.SelectedIndex]].Guide) {
        $action.PreferredHeight + $expected.PreferredHeight - $action.MinimumSize.Height - $expected.MinimumSize.Height
    } else { 0 }
    if ($session.ReportWarning) { $extra += $reportWarning.PreferredHeight + $gap }
    $form.ClientSize = [Size]::new(
        $width + 4 * $gap + [SystemInformation]::VerticalScrollBarWidth,
        [math]::Min([int](344 * $scale) + $extra, [Screen]::FromControl($form).WorkingArea.Height - 70)
    )
}

function Get-StepTitle($Index) {
    $step = $session.Steps[$indices[$Index]]
    $title = $session.Plan[$indices[$Index]].Title ?? $step.Name
    $status = if ($step.Status -eq '건너뜀') { '나중에' } else { $step.Status }
    "$($Index + 1). $title  ·  $status"
}

function Select-Group($Name) {
    $script:indices = @(for ($i = 0; $i -lt $session.Steps.Count; $i++) {
        if ($session.Steps[$i].Target -eq $Name) { $i }
    })
    foreach ($tab in $tabs.Controls) {
        $tab.BackColor = if ($tab.Text -eq $Name) { '#266085' } else { '#34485F' }
    }
    $jump.Items.Clear()
    for ($i = 0; $i -lt $indices.Count; $i++) {
        [void]$jump.Items.Add((Get-StepTitle $i))
    }
    $statuses = $session.Steps[$indices].Status
    $start = [array]::IndexOf($statuses, '미검증')
    if ($start -lt 0) { $start = [array]::IndexOf($statuses, '건너뜀') }
    $jump.SelectedIndex = [math]::Max(0, $start)
}

function Show-CheckStep([switch]$Editing) {
    $index = $jump.SelectedIndex
    if ($index -lt 0) { return }
    $step = $session.Steps[$indices[$index]]
    $all = $session.Steps[$indices]
    $pending = $all.Where({ $_.Status -eq '미검증' }).Count
    $later = $all.Where({ $_.Status -eq '건너뜀' }).Count
    $failed = $all.Where({ $_.Status -eq '실패' }).Count
    $passed = $all.Count - $pending - $later - $failed
    $progressLabel.Text = "통과 $passed    실패 $failed    나중에 $later    남음 $pending"
    $plan = $session.Plan[$indices[$index]]
    $action.Text = if ($plan.Guide) { $plan.Guide -join "`n" } else { $step.Action }
    $expected.Text = $plan.Check ?? $step.Expected
    Update-CheckLayout
    $fail.Text = '실패'
    $note.Visible = $false
    $note.Text = if ($step.Status -eq '실패') { $step.Note } else { '' }
    $edit.Enabled = $step.Status -in '통과','실패'
    $edit.Text = if ($Editing) { '취소' } else { '결과 수정' }
    $outcomes.Enabled = !$edit.Enabled -or $Editing
    $previous.Enabled = $index -gt 0
    $next.Enabled = $index -lt $all.Count - 1
    $message.Text = if ($Editing) { '바꿀 결과를 누르세요.' }
        elseif ($step.Status -eq '실패') { $step.Note }
        elseif (!$pending -and $later) { "나중에 볼 $later개는 위 목록에서 골라 주세요." }
        elseif (!$pending) { '이 목록의 점검을 마쳤습니다.' }
        elseif ($step.Status -eq '통과') { '기록을 바꾸려면 결과 수정을 누르세요.' }
        else { '' }
}

function Save-QuickResult($Status) {
    $now = [Environment]::TickCount64
    if ($script:lastClick -and $now - $script:lastClick -lt [SystemInformation]::DoubleClickTime) { return }
    $script:lastClick = $now
    Save-Observation $Status
}

function Save-Observation($Status) {
    if (!$outcomes.Enabled) { return }
    $index = $jump.SelectedIndex
    $memo = if ($Status -eq '실패') { $note.Text.Trim() } else { '' }
    if ($Status -eq '실패' -and !$memo) {
        $message.Text = '실패한 증상을 적어 주세요.'
        return
    }
    $editing = $edit.Enabled
    try {
        Set-CheckResult $session $indices[$index] $Status $memo
    } catch {
        $message.Text = "저장하지 못했습니다. $($_.Exception.Message)"
        return
    }
    $jump.Items[$index] = Get-StepTitle $index
    if (!$editing) {
        $statuses = $session.Steps[$indices].Status
        $pending = [array]::IndexOf($statuses, '미검증', $index + 1)
        if ($pending -lt 0) { $pending = [array]::IndexOf($statuses, '미검증') }
        if ($pending -ge 0) { $jump.SelectedIndex = $pending; return }
    }
    Show-CheckStep
}

$OutputDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
[void][IO.Directory]::CreateDirectory($OutputDir)
try {
    $lock = [IO.File]::Open((Join-Path $OutputDir 'panel.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
} catch [IO.IOException] {
    throw '이 폴더에 점검 결과를 기록할 수 없습니다. 이미 열린 점검 창이 있는지 확인하세요.'
}
try {
    $session = Open-CheckSession -Root $root -OutputDir $OutputDir -AppCommit $AppCommit
    if ($Game -eq 'Auto') {
        $running = @('PoE1','PoE2' | Where-Object { Get-CheckGameWindow $_ })
        $pendingGroups = @($session.Steps | Where-Object Status -in '미검증','건너뜀' | Select-Object -ExpandProperty Target -Unique)
        $Game = if ($pendingGroups.Count -eq 1) { $pendingGroups[0] }
            elseif ($running.Count -eq 1) { $running[0] }
            else { '앱' }
    }
    $form.Text = 'Exile-GPUI  ·  실게임 점검'
    $jump.Add_SelectedIndexChanged({ Show-CheckStep })
    Select-Group $Game
    if (!$SmokeTest) {
        [void]$form.ShowDialog()
        return
    }
    foreach ($group in 'PoE2','PoE1','앱') {
        Select-Group $group
        $first = $indices[0]
        $script:lastClick = $null
        Save-QuickResult '통과'
        Save-QuickResult '통과'
        if ($jump.SelectedIndex -ne 1 -or $session.Steps[$first].Status -ne '통과') { throw '즉시 저장 실패' }
        Save-Observation '건너뜀'
        if ($jump.SelectedIndex -ne 2) { throw '나중에 이동 실패' }
        Save-Observation '실패'
        if ($jump.SelectedIndex -ne 2 -or $session.Steps[$indices[2]].Status -ne '미검증') { throw '빈 증상 허용' }
        $note.Text = '시험용 증상'
        Save-Observation '실패'
        $jump.SelectedIndex = 2
        if ($outcomes.Enabled) { throw '결과 잠금 실패' }
        Show-CheckStep -Editing
        Save-Observation '통과'
        if ($session.Steps[$indices[2]].Note) { throw '실패 메모가 남았습니다.' }
        Select-Group $group
        if ($jump.SelectedIndex -ne 3) { throw '이어서 점검 실패' }
    }
    $saved = Open-CheckSession $root $OutputDir
    if ($saved.Steps.Where({$_.Status -eq '통과'}).Count -ne 6 -or
        $saved.Steps.Where({$_.Status -eq '건너뜀'}).Count -ne 3) { throw '결과 복원 실패' }
    "실게임 점검 창 테스트 통과  $($saved.ReportPath)"
} finally {
    $form.Dispose()
    $lock.Dispose()
}
