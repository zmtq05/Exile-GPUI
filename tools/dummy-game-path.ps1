function Get-DummyGamePath {
    param([string]$Game, [string]$RootDir, [switch]$Demo, [switch]$NoLaunch)

    if (-not $NoLaunch) {
        $prefix = $RootDir.TrimEnd('\') + '\'
        foreach ($p in Get-Process -Name PathOfExile_KG,PathOfExile_x64_KG -ErrorAction SilentlyContinue) {
            if (-not $p.Path -or -not $p.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
                $action = if ($Demo) { '데모를' } else { '더미 실행을' }
                Write-Warning "실제 게임이 실행 중이거나 경로를 확인할 수 없습니다 (PID $($p.Id)). $action 중단합니다."
                return
            }
            if ($Demo) {
                Write-Warning "더미 게임이 이미 실행 중입니다 (PID $($p.Id)). 닫은 뒤 다시 실행하세요."
                return
            }
        }
    }
    $folder = if ($Game -eq 'poe2') { 'Path of Exile 2' } else { 'Path of Exile' }
    Join-Path $RootDir "$folder\PathOfExile_x64_KG.exe"
}
