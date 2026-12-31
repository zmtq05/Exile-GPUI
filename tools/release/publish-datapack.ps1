#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Zip,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
. "$PSScriptRoot/datapack-patch.ps1"
$repo = 'zmtq05/Exile-GPUI'
$tag = 'datapack'

$zipPath = (Resolve-Path -LiteralPath $Zip).ProviderPath
$stream = [IO.File]::OpenRead($zipPath)
try {
    $size = $stream.Length
    if ($size -lt 1 -or $size -gt 1GB) {
        throw '데이터 팩 ZIP 크기는 1바이트 이상 1GiB 이하여야 합니다.'
    }
    $sha256 = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash.ToLowerInvariant()
    $stream.Position = 0
    $archive = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read, $true)
    try {
        $entries = @($archive.Entries | Where-Object { $_.FullName -cin @('datapack/meta.json', 'datapack-poe2/meta.json') })
        if ($entries.Count -ne 1) {
            throw '데이터 팩 루트에 meta.json이 하나 있어야 합니다.'
        }
        $metaStream = $entries[0].Open()
        $buffer = [IO.MemoryStream]::new()
        try {
            $metaStream.CopyTo($buffer)
            $buffer.Position = 0
            $metaHash = (Get-FileHash -InputStream $buffer -Algorithm SHA256).Hash.ToLowerInvariant()
            $meta = [Text.Encoding]::UTF8.GetString($buffer.ToArray()) | ConvertFrom-Json
        } finally {
            $buffer.Dispose()
            $metaStream.Dispose()
        }
        $game = $meta.game ?? 'poe1'
        $format = $meta.format_version
        $patch = $meta.patch
        if ($game -cnotin @('poe1', 'poe2') -or $format -notmatch '^[1-9][0-9]*$' -or
            $format -gt [uint32]::MaxValue -or !(Test-DatapackPatch $patch)) {
            throw 'meta.json에 올바른 게임, 형식 번호와 패치 번호가 필요합니다.'
        }
        $root = if ($game -ceq 'poe2') { 'datapack-poe2' } else { 'datapack' }
        if ($entries[0].FullName -cne "$root/meta.json") {
            throw '데이터 팩 루트 이름과 meta.json의 게임이 일치하지 않습니다.'
        }
    } finally {
        $archive.Dispose()
    }

    $entry = [ordered]@{
        game = $game
        format_version = [uint32]$format
        patch = $patch
        file = "datapack-$game-f$format-$patch-$($sha256.Substring(0, 8)).zip"
        size = $size
        sha256 = $sha256
        meta_sha256 = $metaHash
    }
    $manifest = [ordered]@{ manifest_version = 1; packs = @($entry) }
    if ($DryRun) {
        $manifest | ConvertTo-Json -Depth 4
        return
    }

    $scratch = Join-Path ([IO.Path]::GetTempPath()) "exile-datapack-$([Guid]::NewGuid())"
    $null = New-Item -ItemType Directory -Path $scratch
    $manifestPath = Join-Path $scratch 'manifest.json'
    $backupPath = Join-Path $scratch 'manifest-backup.json'
    $source = $null
    $names = @()
    $assetPath = Join-Path $scratch $entry.file
    try {
        $release = gh release view $tag --repo $repo --json assets 2>&1
        if ($LASTEXITCODE -ne 0) {
            if (($release -join "`n").Trim() -cne 'release not found') {
                throw "데이터 팩 릴리스를 확인하지 못했습니다. $release"
            }
            gh release create $tag --repo $repo --latest=false --prerelease --title '데이터 팩'
            if ($LASTEXITCODE -ne 0) { throw '데이터 팩 릴리스를 만들지 못했습니다.' }
        } else {
            $assets = ($release | ConvertFrom-Json).assets
            if ($assets -isnot [array]) { throw '데이터 팩 릴리스의 파일 목록이 올바르지 않습니다.' }
            # 업로드가 끊기면 내용이 없는 starter 파일만 남을 수도 있다.
            $names = ($assets | Where-Object state -ne 'starter').name
            if ($names -ccontains 'manifest.json') {
                $source = $manifestPath
            } elseif ($names -ccontains 'manifest-backup.json') {
                $source = $backupPath
            }
            if ($source) {
                gh release download $tag --repo $repo --pattern (Split-Path -Leaf $source) --dir $scratch
                if ($LASTEXITCODE -ne 0) { throw '기존 데이터 팩 목록을 받지 못했습니다.' }
                $old = Get-Content -Raw -LiteralPath $source | ConvertFrom-Json
                if ($old.manifest_version -ne 1 -or $old.packs -isnot [array]) {
                    throw '기존 데이터 팩 목록 형식이 올바르지 않습니다.'
                }
                $manifest.packs = @($old.packs | Where-Object {
                    $_.game -cne $game -or $_.format_version -ne $format
                }) + @($entry)
            }
            if ($names -like '*.zip' -and (-not $source -or $old.packs.Count -eq 0)) {
                throw '기존 데이터 팩 목록을 복구할 수 없어 배포를 중단합니다.'
            }
        }
        $manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $manifestPath -Encoding utf8

        # 목록이 아직 없는 ZIP을 가리키지 않도록 팩부터 올린다.
        if ($names -ccontains $entry.file) {
            # 두 목록이 같은 ZIP을 가리킬 수 있으므로 재시도 때도 삭제하지 않는다.
            gh release download $tag --repo $repo --pattern $entry.file --dir $scratch
            if ($LASTEXITCODE -ne 0 -or (Get-Item -LiteralPath $assetPath).Length -ne $size -or
                (Get-FileHash -LiteralPath $assetPath -Algorithm SHA256).Hash -ne $sha256) {
                throw '게시된 데이터 팩 ZIP의 크기와 SHA-256을 확인할 수 없어 배포를 중단합니다.'
            }
        } else {
            Copy-Item -LiteralPath $zipPath -Destination $assetPath
            # 여기서 덮는 것은 업로드가 끊겨 남은 빈 파일뿐이다.
            gh release upload $tag --repo $repo $assetPath --clobber
            if ($LASTEXITCODE -ne 0) { throw '데이터 팩 ZIP을 올리지 못했습니다.' }
        }
        Copy-Item -LiteralPath $manifestPath -Destination $backupPath -Force
        # 교체 중 끊겨도 목록이 하나는 남도록 복구할 때만 원본부터 올린다.
        $uploads = if ($source -eq $backupPath) { $manifestPath, $backupPath } else { $backupPath, $manifestPath }
        foreach ($path in $uploads) {
            gh release upload $tag --repo $repo $path --clobber
            if ($LASTEXITCODE -ne 0) { throw '데이터 팩 목록을 올리지 못했습니다.' }
        }
    } finally {
        [IO.File]::Delete($assetPath)
        [IO.File]::Delete($manifestPath)
        [IO.File]::Delete($backupPath)
        [IO.Directory]::Delete($scratch)
    }
} finally {
    $stream.Dispose()
}
