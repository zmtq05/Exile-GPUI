#Requires -Version 7.0
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$repoRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$errors = [System.Collections.Generic.List[string]]::new()

function Add-CheckError {
    param([string]$Message)
    $errors.Add($Message)
}

function ConvertTo-RepoRelative {
    param([string]$FullPath)
    $normalizedRoot = $repoRoot.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
    if ($FullPath.StartsWith($normalizedRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
        return $FullPath.Substring($normalizedRoot.Length).Replace('\', '/')
    }
    return $FullPath.Replace('\', '/')
}

function Strip-InlineCode {
    param([string]$Line)
    # Replace backticked inline spans (`...` or ``...``) with CODE so code examples
    # are not parsed as Markdown links while keeping [`label`](target) intact.
    $result = [regex]::Replace($Line, '``[^`]*``', 'CODE')
    return [regex]::Replace($result, '`[^`]*`', 'CODE')
}

function Test-MarkdownLinkTarget {
    param(
        [string]$SourceFile,
        [int]$LineNumber,
        [string]$RawTarget,
        [string]$ArchiveRoot,
        [string]$ReviewsRoot
    )

    $target = $RawTarget.Trim()
    if ($target.StartsWith('<') -and $target.EndsWith('>') -and $target.Length -ge 2) {
        $target = $target.Substring(1, $target.Length - 2).Trim()
    }
    if (-not $target) { return }
    if ($target -match '^(https?|mailto):' -or $target.StartsWith('#')) { return }

    $pathPart = ($target -split '#', 2)[0].Trim()
    $fragment = if ($target.Contains('#')) { ($target -split '#', 2)[1].Trim() } else { '' }
    if (-not $pathPart) { return }

    if ($fragment -match '^L\d+(?:-L?\d+)?$') {
        $relSource = ConvertTo-RepoRelative $SourceFile
        Add-CheckError "${relSource}:${LineNumber}: local link '$RawTarget' must use section headings, not line numbers"
    }

    $sourceDir = [System.IO.Path]::GetDirectoryName($SourceFile)
    $resolved = [System.IO.Path]::GetFullPath((Join-Path $sourceDir $pathPart))
    $relSource = ConvertTo-RepoRelative $SourceFile

    if ($resolved.StartsWith($ArchiveRoot, [System.StringComparison]::OrdinalIgnoreCase) -or
        $resolved.StartsWith($ReviewsRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
        Add-CheckError "${relSource}:${LineNumber}: living doc must not link to archived/review doc '$RawTarget'"
        return
    }

    if (-not (Test-Path -LiteralPath $resolved)) {
        Add-CheckError "${relSource}:${LineNumber}: broken relative link '$RawTarget' (resolved: $(ConvertTo-RepoRelative $resolved))"
    }
}

# Collect living Markdown files (AGENTS.md, README.md, and docs/**/*.md excluding docs/archive and docs/reviews)
$archiveRoot = [System.IO.Path]::GetFullPath((Join-Path $repoRoot 'docs\archive')) + [System.IO.Path]::DirectorySeparatorChar
$reviewsRoot = [System.IO.Path]::GetFullPath((Join-Path $repoRoot 'docs\reviews')) + [System.IO.Path]::DirectorySeparatorChar

$livingDocs = [System.Collections.Generic.List[string]]::new()
foreach ($rootDoc in @('AGENTS.md', 'README.md', 'THIRD_PARTY_NOTICES.md')) {
    $full = [System.IO.Path]::GetFullPath((Join-Path $repoRoot $rootDoc))
    if (Test-Path -LiteralPath $full) {
        $livingDocs.Add($full)
    } else {
        Add-CheckError "Missing required root doc: $rootDoc"
    }
}

$docsDir = [System.IO.Path]::GetFullPath((Join-Path $repoRoot 'docs'))
if (Test-Path -LiteralPath $docsDir) {
    Get-ChildItem -LiteralPath $docsDir -Recurse -Filter '*.md' -File | Sort-Object FullName | ForEach-Object {
        $full = [System.IO.Path]::GetFullPath($_.FullName)
        if (-not $full.StartsWith($archiveRoot, [System.StringComparison]::OrdinalIgnoreCase) -and
            -not $full.StartsWith($reviewsRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
            $livingDocs.Add($full)
        }
    }
}

# Check 1 & 2: PowerShell 예시 구문과 현행 문서의 링크 및 본문 검사
$inlineLinkRegex = [regex]'\[[^\]]*\]\(([^)\r\n]+?)(?:\s+"[^"]*")?\)'
$refDefRegex = [regex]'^\s*\[[^\]]+\]:\s*(\S+)'

function Test-Markdown {
    param(
        [string]$DocPath,
        [string[]]$Lines = [System.IO.File]::ReadAllLines($DocPath, [System.Text.Encoding]::UTF8),
        [switch]$FencesOnly
    )
    for ($i = 0; $i -lt $lines.Length; $i++) {
        $line = $lines[$i]
        if ($line -match '^\s*(`{3,}|~{3,})\s*(\S*)') {
            $fence = $Matches[1]
            $language = $Matches[2]
            $closing = '^\s*' + $fence[0] + '{' + $fence.Length + ',}\s*$'
            $first = $i + 1
            $i = $first
            while ($i -lt $lines.Length -and $lines[$i] -notmatch $closing) { $i++ }

            if ($language -in 'powershell', 'pwsh', 'ps1') {
                $code = [string]::Join("`n", $lines, $first, ($i - $first))
                $parseErrors = $null
                $null = [System.Management.Automation.Language.Parser]::ParseInput($code, [ref]$null, [ref]$parseErrors)
                foreach ($issue in $parseErrors) {
                    $lineNumber = $first + $issue.Extent.StartLineNumber
                    Add-CheckError "$(ConvertTo-RepoRelative $docPath):${lineNumber}: PowerShell $($issue.ErrorId): $($issue.Message)"
                }
            }
            continue
        }
        if ($FencesOnly) { continue }

        $refMatch = $refDefRegex.Match($line)
        if ($refMatch.Success) {
            Test-MarkdownLinkTarget -SourceFile $docPath -LineNumber ($i + 1) -RawTarget $refMatch.Groups[1].Value -ArchiveRoot $archiveRoot -ReviewsRoot $reviewsRoot
            continue
        }

        $clean = Strip-InlineCode $line
        foreach ($m in $inlineLinkRegex.Matches($clean)) {
            Test-MarkdownLinkTarget -SourceFile $docPath -LineNumber ($i + 1) -RawTarget $m.Groups[1].Value -ArchiveRoot $archiveRoot -ReviewsRoot $reviewsRoot
        }

        if ($line -match '\d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2} \d+ [0-9a-f]+ \[INFO Client') {
            Add-CheckError "$(ConvertTo-RepoRelative $docPath):$($i + 1): living doc must not include raw game client log lines"
        }
        if ($line -match '[A-Za-z]:\\Users\\[A-Za-z0-9._-]+\\') {
            Add-CheckError "$(ConvertTo-RepoRelative $docPath):$($i + 1): living doc must not include personal user profile paths"
        }
    }
}

foreach ($docPath in $livingDocs) { Test-Markdown $docPath }

$skillsDir = Join-Path $repoRoot '.agents/skills'
if (Test-Path -LiteralPath $skillsDir) {
    foreach ($dir in (Get-ChildItem -LiteralPath $skillsDir -Directory -Force)) {
        $skill = Join-Path $dir.FullName 'SKILL.md'
        if (Test-Path -LiteralPath $skill -PathType Leaf) { Test-Markdown $skill -FencesOnly }
    }
}

# Check 3: GPUI pinned commit SHA sync across Cargo.toml, Cargo.lock, and any doc that mentions a SHA
$cargoTomlPath = Join-Path $repoRoot 'Cargo.toml'
$cargoLockPath = Join-Path $repoRoot 'Cargo.lock'
$cargoTomlText = [System.IO.File]::ReadAllText($cargoTomlPath, [System.Text.Encoding]::UTF8)
$cargoLockText = [System.IO.File]::ReadAllText($cargoLockPath, [System.Text.Encoding]::UTF8)

$cargoTomlMatch = [regex]::Match($cargoTomlText, '(?m)^\s*gpui\s*=\s*\{[^}]*rev\s*=\s*"([0-9a-f]{40})"')
$cargoLockMatch = [regex]::Match($cargoLockText, '(?s)\[\[package\]\]\s*name\s*=\s*"gpui"\s*version\s*=\s*"[^"]+"\s*source\s*=\s*"git\+https://github\.com/zed-industries/gpui\?rev=([0-9a-f]{40})#([0-9a-f]{40})"')

if (-not $cargoTomlMatch.Success) {
    Add-CheckError 'Cargo.toml: could not find pinned gpui rev SHA'
}
if (-not $cargoLockMatch.Success) {
    Add-CheckError 'Cargo.lock: could not find pinned gpui git source SHA'
}

if ($cargoTomlMatch.Success -and $cargoLockMatch.Success) {
    $tomlSha = $cargoTomlMatch.Groups[1].Value
    $lockRevSha = $cargoLockMatch.Groups[1].Value
    $lockCommitSha = $cargoLockMatch.Groups[2].Value

    if ($lockRevSha -ne $lockCommitSha) {
        Add-CheckError "Cargo.lock: gpui rev ($lockRevSha) does not match resolved commit ($lockCommitSha)"
    }
    if ($tomlSha -ne $lockCommitSha) {
        Add-CheckError "Cargo.toml ($tomlSha) does not match Cargo.lock gpui SHA ($lockCommitSha)"
    }

    $pinnedSha = $lockCommitSha

    $agentsPath = Join-Path $repoRoot 'AGENTS.md'
    if (Test-Path -LiteralPath $agentsPath) {
        $agentsLines = [System.IO.File]::ReadAllLines($agentsPath, [System.Text.Encoding]::UTF8)
        for ($i = 0; $i -lt $agentsLines.Length; $i++) {
            foreach ($m in [regex]::Matches($agentsLines[$i], '\b([0-9a-f]{40})\b')) {
                if ($m.Groups[1].Value -ne $pinnedSha) {
                    Add-CheckError "AGENTS.md:$($i + 1): commit SHA $($m.Groups[1].Value) does not match Cargo.lock gpui SHA ($pinnedSha)"
                }
            }
        }
    }
}

function Read-RepoText {
    param([string]$RelativePath)
    $full = Join-Path $repoRoot $RelativePath
    if (-not (Test-Path -LiteralPath $full)) {
        Add-CheckError "Missing file referenced by check-docs: $RelativePath"
        return ''
    }
    return [System.IO.File]::ReadAllText($full, [System.Text.Encoding]::UTF8)
}

function Get-CodeMatch {
    param([string]$RelativePath, [string]$Text, [string]$Pattern, [string]$What)
    $m = [regex]::Match($Text, $Pattern)
    if (-not $m.Success) {
        Add-CheckError "${RelativePath}: could not find $What (update tools/check-docs.ps1 if the code moved)"
        return $null
    }
    return $m.Groups[1].Value
}

# Check 4: Facts restated in docs must match the code that owns them
$usageRel = 'docs/usage.md'
$usageText = Read-RepoText $usageRel

# 4a. Every tray menu label in crates/app/src/tray.rs is listed in docs/usage.md
$trayRel = 'crates/app/src/tray.rs'
$trayText = Read-RepoText $trayRel
$copyRel = 'crates/app/src/copy.rs'
$copyText = Read-RepoText $copyRel
$namesRel = 'crates/core/src/names.rs'
$namesText = Read-RepoText $namesRel
$sources = @{
    action = Get-CodeMatch $copyRel $copyText '(?ms)^pub\(crate\) mod action\s*\{(.*?)^\}' 'mod action'
    feature = (Get-CodeMatch $copyRel $copyText '(?ms)^pub\(crate\) mod feature\s*\{(.*?)^\}' 'mod feature') + $namesText
}

function Test-TrayMenu([string]$TrayText, [string]$Row) {
    $items = [regex]::Matches($TrayText, '(?<!let\s+status_item\s*=\s*)\bmenu\.item\s*\(\s*("[^"]*"|[^,]+),')
    $count = Get-CodeMatch $trayRel $TrayText 'struct MenuIds(?:<[^>]+>)?\(\[[^;]+;\s*(\d+)\]' 'MenuIds count'
    if ($items.Count -ne $count) {
        Add-CheckError "${trayRel}: expected $count menu constructors, found $($items.Count)"
    }
    $labels = foreach ($item in $items) {
        $arg = $item.Groups[1].Value.Trim()
        if ($arg -cmatch '^"([^"]+)"$') {
            $Matches[1]
        } elseif ($arg -cmatch '^(action|feature)::(\w+)$') {
            $source = $sources[$Matches[1]]
            $pattern = '(?m)^\s*(?:pub const {0}:\s*&str\s*=|{0}\s*=\s*\w+:)\s*"([^"]+)"' -f $Matches[2]
            Get-CodeMatch $trayRel $source $pattern $arg
        } elseif ($arg -ceq 'anoints_name' -and $TrayText -cmatch 'let\s+anoints_name\s*=\s*feature::anoints\(game\);') {
            foreach ($game in 'Poe1', 'Poe2') {
                $pattern = 'fn anoints\([^}]+Game::' + $game + '\s*=>\s*"([^"]+)"'
                Get-CodeMatch $namesRel $namesText $pattern "anoints($game)"
            }
        } else {
            Add-CheckError "${trayRel}: unresolved tray label '$arg'"
        }
    }
    # 구분선 설명 뒤의 예시나 '설정 폴더 열기'의 일부가 별도 메뉴로 인정되지 않게 한다.
    $documented = ($Row -split '\s+\(·', 2)[0] -split '[,·().]' | ForEach-Object { $_.Trim() -creplace '^PoE2\s+', '' }
    foreach ($label in $labels) {
        if ($label -and $documented -cnotcontains $label) {
            Add-CheckError "${usageRel}: tray menu row is missing '$label' from $trayRel"
        }
    }
}
$trayRow = Get-CodeMatch $usageRel $usageText '(?m)^\|\s*알림 영역\(트레이\) 메뉴\s*\|([^\r\n|]+)\|' 'tray menu row'
if ($trayRow) { Test-TrayMenu $trayText $trayRow }

# 4b. Hold times in the usage table match the ESC constant and Timing defaults
$dispatchRel = 'crates/platform/src/hook/dispatch.rs'
$dispatchText = Read-RepoText $dispatchRel
$settingsRel = 'crates/core/src/settings/mod.rs'
$settingsText = Read-RepoText $settingsRel
$holdFacts = @(
    @{ Value = (Get-CodeMatch $settingsRel $settingsText 'impl Default for Timing\s*\{[^}]*?\bguide_hint_hold_ms:\s*(\d+)' 'Timing default guide_hint_hold_ms'); Format = '`Tab` (길게, 기본 {0}ms)' },
    @{ Value = (Get-CodeMatch $dispatchRel $dispatchText 'const ESC_HOLD_MS: u32 = (\d+);' 'ESC_HOLD_MS'); Format = '길게({0}ms): 퀵메뉴' }
)
$longPress = Get-CodeMatch $settingsRel $settingsText 'impl Default for Timing[\s\S]*?long_press_ms:\s*(\d+)' 'Timing default long_press_ms'
if ($longPress) {
    $holdFacts += @{ Value = ([int]$longPress / 1000).ToString([System.Globalization.CultureInfo]::InvariantCulture); Format = '(길게, 기본 {0}초)' }
}
foreach ($fact in $holdFacts) {
    if ($null -eq $fact.Value) { continue }
    $expected = [string]::Format($fact.Format, $fact.Value)
    if (-not $usageText.Contains($expected)) {
        Add-CheckError "${usageRel}: expected '$expected' to match the code value"
    }
}

# 4c. The PoE2 hint notice names the same upstream commit that hints.rs downloads from
$hintsRel = 'crates/datapack-build/src/hints.rs'
$hintsSha = Get-CodeMatch $hintsRel (Read-RepoText $hintsRel) 'Lailloken/Exile-UI/([0-9a-f]{40})/' 'upstream Exile-UI commit in RAW_BASE'
$hintsNoticeRel = 'tools/datapack/hints/poe2/NOTICE-Exile-UI-hints.txt'
$hintsNoticeSha = Get-CodeMatch $hintsNoticeRel (Read-RepoText $hintsNoticeRel) '참조판:[^\r\n]*\(([0-9a-f]{40})\)' 'reference commit'
if ($hintsSha -and $hintsNoticeSha -and $hintsSha -ne $hintsNoticeSha) {
    Add-CheckError "${hintsNoticeRel}: reference commit $hintsNoticeSha does not match $hintsRel ($hintsSha)"
}

# 4d. Toolchain channel in living docs
$toolchainRel = 'rust-toolchain.toml'
$channel = Get-CodeMatch $toolchainRel (Read-RepoText $toolchainRel) '(?m)^channel\s*=\s*"([^"]+)"' 'toolchain channel'
if ($channel) {
    $valuePattern = '(?<![0-9.])' + [regex]::Escape($channel) + '(?![0-9])'
    foreach ($docPath in $livingDocs) {
        $lines = [System.IO.File]::ReadAllLines($docPath, [System.Text.Encoding]::UTF8)
        for ($i = 0; $i -lt $lines.Length; $i++) {
            if ($lines[$i] -match $valuePattern) {
                Add-CheckError "$(ConvertTo-RepoRelative $docPath):$($i + 1): restates toolchain channel '$channel'; link to $toolchainRel instead"
            }
        }
    }
}

# 4e. 캠페인 초기화의 누름 시간과 조작 위치
$timerSection = Get-CodeMatch $usageRel $usageText '(?ms)^### 캠페인 타이머\r?\n(.*?)(?=^##|\z)' '캠페인 타이머'
$holdRel = 'crates/app/src/ui/widgets/hold_confirm.rs'
$holdMs = Get-CodeMatch $holdRel (Read-RepoText $holdRel) 'const HOLD_DURATION: Duration = Duration::from_millis\((\d+)\)' 'HOLD_DURATION'
$seconds = ([int]$holdMs / 1000).ToString([System.Globalization.CultureInfo]::InvariantCulture)
if ($timerSection -match '퀵메뉴[^.\r\n]*(타이머|초기화)' -or
    $timerSection -notmatch "(?<![\d.])$([regex]::Escape($seconds))초") {
    Add-CheckError "${usageRel}: 퀵메뉴의 초기화 안내를 지우고 타이머 버튼의 우클릭 ${seconds}초 조작을 안내하세요."
}

$hotkeyRel = 'crates/core/src/settings/hotkey.rs'
$hotkeyText = Read-RepoText $hotkeyRel
function Test-OptionalHotkeys([string]$HotkeyText, [string]$Row) {
    $impl = Get-CodeMatch $hotkeyRel $HotkeyText '(?ms)^impl Default for Hotkeys\s*\{(.*?)^\}' 'impl Default for Hotkeys'
    if (-not $impl) { return }
    $fields = Get-CodeMatch $hotkeyRel $impl '(?m)^[ \t]+(?:Hotkeys|Self)\s*\{([^{}]+)\}' 'Hotkeys default fields'
    if (-not $fields) { return }
    $optional = [regex]::Matches($fields, '(?m)^\s*(\w+)\s*:\s*None\s*(?:,|$)')
    if (-not $optional.Count) {
        Add-CheckError "${hotkeyRel}: no None fields found in Hotkeys::default"
        return
    }

    $list = Get-CodeMatch $usageRel $Row '`\[hotkeys\]`에서\s+(`\w+`(?:,\s*`\w+`)*)(?:을|를)\s' '선택 단축키 목록'
    if (-not $list) { return }
    $remaining = [System.Collections.Generic.HashSet[string]]::new()
    foreach ($field in $optional) { [void]$remaining.Add($field.Groups[1].Value) }
    foreach ($key in ($list.Replace('`', '') -split ',\s*')) {
        if (-not $remaining.Remove($key)) {
            Add-CheckError "${usageRel}: unexpected or duplicate optional hotkey '$key'"
        }
    }
    foreach ($key in $remaining) {
        Add-CheckError "${usageRel}: missing optional hotkey '$key' from $hotkeyRel"
    }
}
$optionalRow = Get-CodeMatch $usageRel $usageText '(?m)^\|\s*선택 단축키 \(기본 미지정\)\s*\|([^\r\n|]+)\|' '선택 단축키'
if ($optionalRow) { Test-OptionalHotkeys $hotkeyText $optionalRow }

# Check 5: SSoT document bloat and sprawl guards
foreach ($forbiddenDir in @('docs\archive', 'docs\plans')) {
    $forbiddenPath = Join-Path $repoRoot $forbiddenDir
    if (Test-Path -LiteralPath $forbiddenPath) {
        Add-CheckError "SSoT guard: '$($forbiddenDir.Replace('\','/'))' must not exist in working tree (use git history for completed plans/specs)"
    }
}

$allowedDocsRootFiles = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
$allowedDocsRootList = @('development.md', 'guide-glossary.md', 'notices.md', 'owner-checks-todo.md', 'dot-review-publisher.md', 'perf-baseline.md', 'usage.md')
foreach ($name in $allowedDocsRootList) {
    [void]$allowedDocsRootFiles.Add($name)
}
if (Test-Path -LiteralPath $docsDir) {
    foreach ($f in (Get-ChildItem -LiteralPath $docsDir -Filter '*.md' -File)) {
        if (-not $allowedDocsRootFiles.Contains($f.Name)) {
            Add-CheckError "SSoT guard: unexpected root doc 'docs/$($f.Name)' (allowed: $($allowedDocsRootList -join ', '))"
        }
    }
}

$sizeBudgets = [ordered]@{
    'AGENTS.md'                 = 2048
    'README.md'                 = 25600
    'docs\owner-checks-todo.md' = 8192
}
$sizeSummary = [System.Collections.Generic.List[string]]::new()
foreach ($entry in $sizeBudgets.GetEnumerator()) {
    $full = Join-Path $repoRoot $entry.Key
    if (Test-Path -LiteralPath $full) {
        $bytes = (Get-Item -LiteralPath $full).Length
        $rel = $entry.Key.Replace('\', '/')
        $sizeSummary.Add("${rel}=${bytes}B/$($entry.Value)B")
        if ($bytes -gt $entry.Value) {
            Add-CheckError "SSoT guard: '$rel' exceeds size budget ($bytes > $($entry.Value) bytes)"
        }
    }
}

$designsDir = Join-Path $docsDir 'designs'
if (Test-Path -LiteralPath $designsDir) {
    $designFiles = @(Get-ChildItem -LiteralPath $designsDir -Filter '*.md' -File)
    if ($designFiles.Count -gt 3) {
        Add-CheckError "SSoT guard: docs/designs has $($designFiles.Count) files (max 3 pending design docs)"
    }
    foreach ($df in $designFiles) {
        $bytes = $df.Length
        $sizeSummary.Add("docs/designs/$($df.Name)=${bytes}B/6144B")
        if ($bytes -gt 6144) {
            Add-CheckError "SSoT guard: 'docs/designs/$($df.Name)' exceeds 6144 bytes ($bytes bytes)"
        }
    }
}

if ($errors.Count -gt 0) {
    foreach ($err in $errors) {
        Write-Error -Message $err -ErrorAction Continue
    }
    exit 1
}

Write-Output "check-docs passed ($($livingDocs.Count) living docs checked; sizes: $($sizeSummary -join ', '))."
