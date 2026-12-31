function Test-DatapackPatch {
    param($Patch, [switch]$Poe1)

    if ($Patch -isnot [string] -or $Patch -notmatch '\A[0-9]+(?:\.[0-9]+)+\z') {
        return $false
    }
    if ($Poe1 -and !$Patch.StartsWith('3.')) { return $false }
    foreach ($part in $Patch.Split('.')) {
        if (![uint32]::TryParse($part, [ref]$null)) { return $false }
    }
    return $true
}
