#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$temp = Join-Path ([IO.Path]::GetTempPath()) "publish-test-$([Guid]::NewGuid())"
$store = Join-Path $temp 'release'
$publish = "$PSScriptRoot/../release/publish-datapack.ps1"
. "$PSScriptRoot/../release/datapack-patch.ps1"
$canonical = Join-Path $store 'manifest.json'

function gh {
    $global:LASTEXITCODE = 0
    switch ($args[1]) {
        'view' {
            $assets = foreach ($file in Get-ChildItem -LiteralPath $store) {
                @{ name = $file.Name; state = if ($file.Length) { 'uploaded' } else { 'starter' } }
            }
            @{ assets = @($assets) } | ConvertTo-Json
        }
        'download' {
            $name = $args[[array]::IndexOf($args, '--pattern') + 1]
            $dir = $args[[array]::IndexOf($args, '--dir') + 1]
            Copy-Item -LiteralPath (Join-Path $store $name) -Destination $dir
        }
        'upload' {
            $path = $args[5]
            $dest = Join-Path $store (Split-Path -Leaf $path)
            if (Test-Path -LiteralPath $dest) {
                if ($args -notcontains '--clobber') { throw "이미 있는 파일: $dest" }
                if ($dest.EndsWith('.zip') -and (Get-Item -LiteralPath $dest).Length) { throw '게시된 ZIP을 삭제하려고 했습니다.' }
                [IO.File]::Delete($dest)
                if ($dest.EndsWith('.json') -and
                    -not (Get-ChildItem -LiteralPath $store -Filter '*.json' | Where-Object Length)) {
                    throw '마지막으로 남은 목록을 먼저 삭제했습니다.'
                }
            }
            if ($interrupt -and $dest -eq $canonical) {
                if ($interrupt -eq 'starter') { [IO.File]::WriteAllText($dest, '') }
                throw 'interrupted'
            }
            Copy-Item -LiteralPath $path -Destination $dest
        }
        default { throw "예상 밖의 gh 호출 $args" }
    }
}

try {
    $null = New-Item -ItemType Directory -Path $store
    $inputZip = Join-Path $temp 'pack.zip'
    $packDir = Join-Path $temp 'datapack'
    $null = New-Item -ItemType Directory -Path $packDir
    if (!(Test-DatapackPatch '3.4294967295' -Poe1) -or !(Test-DatapackPatch '0.4.2.1') -or
        (Test-DatapackPatch '0.4.2.1' -Poe1)) {
        throw 'PoE1 갱신과 두 게임의 배포에 잘못된 패치 범위를 사용합니다.'
    }
    foreach ($invalid in '3.4294967296', '3.０１', '3.1.', '3', 3.1) {
        @{game='poe1'; format_version=2; patch=$invalid} | ConvertTo-Json | Set-Content "$packDir/meta.json"
        Compress-Archive -LiteralPath $packDir -DestinationPath $inputZip -Force
        try {
            & $publish -Zip $inputZip -DryRun
            throw "잘못된 패치 번호를 허용했습니다. $invalid"
        } catch {
            if ($_.Exception.Message -notlike 'meta.json에 올바른*') { throw }
        }
    }
    Set-Content -LiteralPath "$packDir/meta.json" -Value '{"game":"poe1","format_version":2,"patch":"3.1"}'
    Compress-Archive -LiteralPath $packDir -DestinationPath $inputZip -Force
    $before = & $publish -Zip $inputZip -DryRun | ConvertFrom-Json
    $older = $before.packs[0].PSObject.Copy()
    $older.format_version = 1
    $older.file = 'older.zip'
    $other = $before.packs[0].PSObject.Copy()
    $other.game = 'poe2'
    $other.file = 'other.zip'
    $before.packs += @($older, $other)
    $newFile = $before.packs[0].file
    $before.packs[0].file = 'replaced.zip'
    $before | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $canonical
    $before.packs[0].file = $newFile
    [IO.File]::WriteAllText((Join-Path $store $newFile), '')
    foreach ($interrupt in 'missing', 'starter') {
        try {
            & $publish -Zip $inputZip
            throw '목록 교체가 중단되지 않았습니다.'
        } catch {
            if ($_.Exception.Message -ne 'interrupted') { throw }
        }
    }
    $interrupt = $null
    & $publish -Zip $inputZip
    $after = Get-Content -Raw -LiteralPath $canonical | ConvertFrom-Json
    if (Compare-Object $before.packs $after.packs -Property game, format_version, file) {
        throw '다른 게임이나 이전 형식의 팩이 사라졌습니다.'
    }
    $published = Join-Path $store $newFile
    $original = [IO.File]::ReadAllBytes($inputZip)
    $original[0] = $original[0] -bxor 1
    [IO.File]::WriteAllBytes($published, $original)
    try {
        & $publish -Zip $inputZip
        throw '같은 크기의 다른 ZIP을 재사용했습니다.'
    } catch {
        if ($_.Exception.Message -notlike '*SHA-256*') { throw }
    }
    Get-ChildItem -LiteralPath $store -Filter '*.json' | Remove-Item
    foreach ($backup in $null, '{"manifest_version":1,"packs":[]}') {
        if ($backup) { Set-Content -LiteralPath "$store/manifest-backup.json" -Value $backup }
        try {
            & $publish -Zip $inputZip
            throw '복구할 목록 없이 배포했습니다.'
        } catch {
            if ($_.Exception.Message -notlike '*복구할 수 없어*') { throw }
        }
        if (Test-Path -LiteralPath $canonical) { throw '잘못된 목록을 게시했습니다.' }
    }
    Get-ChildItem -LiteralPath $store | Remove-Item
    [IO.File]::WriteAllText($published, '')
    & $publish -Zip $inputZip
    if (-not (Test-Path -LiteralPath $canonical)) { throw '첫 배포가 끊긴 뒤 다시 배포하지 못했습니다.' }
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}
