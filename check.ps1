# Runs every check that needs no scanner: format, lint and tests.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$steps = @(
    @('fmt', '--all', '--check'),
    @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings'),
    @('test', '--workspace', '--locked')
)
foreach ($step in $steps) {
    Write-Host "== cargo $($step -join ' ')"
    & cargo @step
    if ($LASTEXITCODE -ne 0) { Write-Host "FAILED: cargo $($step[0])"; exit 1 }
}
Write-Host 'All checks passed.'
