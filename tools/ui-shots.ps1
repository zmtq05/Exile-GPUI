[CmdletBinding()]
param(
    [string[]]$Only,
    [ValidateRange(1, 3600)]
    [int]$TimeoutSeconds = 180
)

$ErrorActionPreference = 'Stop'
$timer = [Diagnostics.Stopwatch]::StartNew()
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$target = Join-Path $repo 'target'
$shots = Join-Path $target 'ui-shots'
$out = Join-Path $shots 'out'
$homePath = Join-Path $shots 'home'
$stdout = Join-Path $shots 'stdout.log'
$stderr = Join-Path $shots 'stderr.log'

foreach ($path in @($target, $shots, $out)) {
    if ((Test-Path -LiteralPath $path) -and
        ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "The screenshot directory must be inside the workspace: $path"
    }
}
if (Test-Path -LiteralPath $out) {
    $resolvedOut = (Resolve-Path -LiteralPath $out).ProviderPath
    if ($resolvedOut -ne $out) {
        throw "Unexpected screenshot directory: $resolvedOut"
    }
    [IO.Directory]::Delete($resolvedOut, $true)
}
New-Item -ItemType Directory -Path $out, $homePath -Force | Out-Null
Get-Process -Name 'exile-gpui' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith("$target\", [StringComparison]::OrdinalIgnoreCase) } |
    Stop-Process -Force

$previous = @{}
$variables = @{
    EXILE_GPUI_HOME = $homePath
    EXILE_GPUI_UI_SHOTS = $out
    EXILE_GPUI_UI_SHOTS_ONLY = if ($Only) { $Only -join ',' } else { $null }
}
try {
    foreach ($name in $variables.Keys) {
        $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
        [Environment]::SetEnvironmentVariable($name, $variables[$name], 'Process')
    }
    $cargo = (Get-Command cargo -CommandType Application).Source
    $process = Start-Process -FilePath $cargo -WorkingDirectory $repo -WindowStyle Hidden `
        -ArgumentList 'test', '-p', 'exile-app', '--test', 'ui_shots', '--', '--ignored', '--nocapture' `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
    # Keep the process handle open so Windows PowerShell can read the exit code.
    $null = $process.Handle
    if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
        & taskkill.exe /PID $process.Id /T /F | Out-Null
        throw "UI screenshot test timed out after $TimeoutSeconds seconds. See $stdout and $stderr"
    }
    $exitCode = $process.ExitCode
    if ($null -eq $exitCode) { $exitCode = 1 }
} finally {
    foreach ($name in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process')
    }
}

$files = @(Get-ChildItem -LiteralPath $out -Filter '*.png' -File | Sort-Object Name)
$files | ForEach-Object { $_.FullName }
Write-Host ('{0} PNG(s) in {1:F2}s' -f $files.Count, $timer.Elapsed.TotalSeconds)
if ($exitCode -ne 0 -or $files.Count -eq 0) {
    Get-Content -LiteralPath $stdout, $stderr -Encoding utf8
    if ($exitCode -eq 0) { $exitCode = 1 }
    exit $exitCode
}
