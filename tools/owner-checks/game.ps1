function Get-CheckGameWindow {
    param([Parameter(Mandatory)][ValidateSet('PoE1', 'PoE2')][string]$Game)

    $folders = if ($Game -eq 'PoE1') {
        'Path of Exile', 'PathOfExile'
    } else {
        'Path of Exile 2', 'Path of Exile2', 'PathOfExile2', 'Path of Exile II', 'PathOfExileII'
    }
    try {
        $windows = @(foreach ($process in Get-Process -Name PathOfExile_KG, PathOfExile_x64_KG -ErrorAction SilentlyContinue) {
            $path = $process.Path
            if ([IO.Path]::GetFileName($path) -notin 'PathOfExile_KG.exe', 'PathOfExile_x64_KG.exe') { continue }
            if ([IO.Path]::GetFileName([IO.Path]::GetDirectoryName($path)) -notin $folders) { continue }
            if ($process.MainWindowTitle -like '*(Dummy)*') { continue }
            $handle = $process.MainWindowHandle
            if ($handle -ne [IntPtr]::Zero) { $handle }
        })
        if ($windows.Count -eq 1) { return $windows[0] }
    } catch { return }
}
