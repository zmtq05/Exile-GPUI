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

# Check 1 & 2: Relative link existence and archive/review isolation in living docs
$inlineLinkRegex = [regex]'\[[^\]]*\]\(([^)\r\n]+?)(?:\s+"[^"]*")?\)'
$refDefRegex = [regex]'^\s*\[[^\]]+\]:\s*(\S+)'

foreach ($docPath in $livingDocs) {
    $lines = [System.IO.File]::ReadAllLines($docPath, [System.Text.Encoding]::UTF8)
    $inFence = $false
    for ($i = 0; $i -lt $lines.Length; $i++) {
        $line = $lines[$i]
        if ($line -match '^\s*(```|~~~)') {
            $inFence = -not $inFence
            continue
        }
        if ($inFence) { continue }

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

# Check 3: GPUI pinned commit SHA sync across Cargo.toml, Cargo.lock, and any doc that mentions a SHA
$cargoTomlPath = Join-Path $repoRoot 'Cargo.toml'
$cargoLockPath = Join-Path $repoRoot 'Cargo.lock'
$cargoTomlText = [System.IO.File]::ReadAllText($cargoTomlPath, [System.Text.Encoding]::UTF8)
$cargoLockText = [System.IO.File]::ReadAllText($cargoLockPath, [System.Text.Encoding]::UTF8)

$cargoTomlMatch = [regex]::Match($cargoTomlText, '(?m)^\s*gpui\s*=\s*\{[^}]*rev\s*=\s*"([0-9a-f]{40})"')
$cargoLockMatch = [regex]::Match($cargoLockText, '(?s)\[\[package\]\]\s*name\s*=\s*"gpui"\s*version\s*=\s*"[^"]+"\s*source\s*=\s*"git\+https://github\.com/zed-industries/zed\?rev=([0-9a-f]{40})#([0-9a-f]{40})"')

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

    $guidePath = Join-Path $repoRoot 'docs\gpui-guide.md'
    if (Test-Path -LiteralPath $guidePath) {
        $guideLines = [System.IO.File]::ReadAllLines($guidePath, [System.Text.Encoding]::UTF8)
        for ($i = 0; $i -lt $guideLines.Length; $i++) {
            $line = $guideLines[$i]
            foreach ($m in [regex]::Matches($line, 'https://github\.com/zed-industries/zed/blob/([0-9a-f]{40})/')) {
                if ($m.Groups[1].Value -ne $pinnedSha) {
                    Add-CheckError "docs/gpui-guide.md:$($i + 1): Zed blob SHA $($m.Groups[1].Value) does not match Cargo.lock ($pinnedSha)"
                }
            }
            if ($line -match 'Zed 고정 커밋[^0-9a-f]*([0-9a-f]{40})') {
                if ($Matches[1] -ne $pinnedSha) {
                    Add-CheckError "docs/gpui-guide.md:$($i + 1): pinned Zed SHA $($Matches[1]) does not match Cargo.lock ($pinnedSha)"
                }
            }
        }
    }
}

# Check 4: Any section references in clippy.toml must exist as headings in docs/gpui-guide.md
$guidePathForSections = Join-Path $repoRoot 'docs\gpui-guide.md'
$guideHeadings = [System.Collections.Generic.HashSet[string]]::new()
if (Test-Path -LiteralPath $guidePathForSections) {
    $inFence = $false
    foreach ($line in [System.IO.File]::ReadAllLines($guidePathForSections, [System.Text.Encoding]::UTF8)) {
        if ($line -match '^\s*(```|~~~)') {
            $inFence = -not $inFence
            continue
        }
        if ($inFence) { continue }
        if ($line -match '^#{2,3}\s+(\d+(?:\.\d+)?)\b') {
            [void]$guideHeadings.Add($Matches[1])
        }
    }
}

$clippyTomlPath = Join-Path $repoRoot 'clippy.toml'
$clippyLines = [System.IO.File]::ReadAllLines($clippyTomlPath, [System.Text.Encoding]::UTF8)
for ($i = 0; $i -lt $clippyLines.Length; $i++) {
    foreach ($m in [regex]::Matches($clippyLines[$i], 'docs/gpui-guide\.md\s+§(\d+(?:\.\d+)?)')) {
        $sec = $m.Groups[1].Value
        if (-not $guideHeadings.Contains($sec)) {
            Add-CheckError "clippy.toml:$($i + 1): references missing docs/gpui-guide.md section §$sec"
        }
    }
}

# Check 5: SSoT document bloat and sprawl guards
foreach ($forbiddenDir in @('docs\archive', 'docs\plans')) {
    $forbiddenPath = Join-Path $repoRoot $forbiddenDir
    if (Test-Path -LiteralPath $forbiddenPath) {
        Add-CheckError "SSoT guard: '$($forbiddenDir.Replace('\','/'))' must not exist in working tree (use git history for completed plans/specs)"
    }
}

$allowedDocsRootFiles = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
$allowedDocsRootList = @('development.md', 'guide-glossary.md', 'notices.md', 'owner-checks-todo.md', 'usage.md')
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
