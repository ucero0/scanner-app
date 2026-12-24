<#
.SYNOPSIS
  Prints the version in Cargo.toml, and refuses a release tag that doesn't match it (story Q-04).
.EXAMPLE
  pwsh -NoProfile -File packaging/version.ps1 -Tag v0.1.0
#>
param([string] $Tag)
$ErrorActionPreference = 'Stop'

$manifest = Join-Path $PSScriptRoot '..\Cargo.toml'
$section = (Get-Content -Raw $manifest) -split '(?m)^\[' | Where-Object { $_.StartsWith('workspace.package]') }
if ($section -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "No version in [workspace.package] of $manifest" }
$version = $Matches[1]
if ($Tag -and $Tag -cne "v$version") {
    throw "The tag is $Tag, but the version in Cargo.toml is $version. Tag v$version, or change the version first."
}
$version
