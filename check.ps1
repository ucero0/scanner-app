# Runs every check that needs no scanner: format, lint and tests. The code of
# others in vendor/ is built, but not formatted or linted.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$steps = @(
    @('fmt', '--check'),
    @('clippy', '--workspace', '--all-targets', '--no-deps', '--locked', '--', '-D', 'warnings'),
    @('test', '--workspace', '--locked')
)
foreach ($step in $steps) {
    Write-Host "== cargo $($step -join ' ')"
    & cargo @step
    if ($LASTEXITCODE -ne 0) { Write-Host "FAILED: cargo $($step[0])"; exit 1 }
}
Write-Host 'All checks passed.'
