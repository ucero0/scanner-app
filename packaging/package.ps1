<#
.SYNOPSIS
  Builds the app for Windows and packs it for a release (stories Q-01 and Q-04).
.DESCRIPTION
  Writes to target/release-files:
    scanner-app-<version>-windows-x64-portable.zip   the program and the licences
    scanner-app-<version>-windows-x64-setup.exe      the same as an installer
    SHA256SUMS.txt                                   to check the downloads
  Only the files named here are packed, so nothing private can get in by accident.
  Names and layout follow SolidCraft's packaging/windows/package.ps1.

  Needs cargo-about, which collects the licences, and Inno Setup, which makes the
  installer. Their versions are in docs/TECH_STACK.md.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root

$version = & (Join-Path $PSScriptRoot 'version.ps1')
$target = 'x86_64-pc-windows-msvc'
$output = Join-Path $root 'target/release-files'
$name = "scanner-app-$version-windows-x64-portable"
$folder = Join-Path $output $name
# At the start, because the build takes minutes.
$places = ${env:ProgramFiles(x86)}, $env:ProgramFiles, "$env:LOCALAPPDATA/Programs"
$compiler = $places | ForEach-Object { "$_/Inno Setup 6/ISCC.exe" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $compiler) { throw 'Inno Setup 6 is missing. Install it with: winget install JRSoftware.InnoSetup' }
if (Test-Path $output) { Remove-Item -Recurse -Force $output }
New-Item -ItemType Directory -Force $folder | Out-Null

Write-Host "== licences"
cargo about --version
if ($LASTEXITCODE -ne 0) { throw 'cargo-about is missing. Install the version in docs/TECH_STACK.md.' }
cargo fetch --locked
if ($LASTEXITCODE -ne 0) { throw 'The libraries could not be downloaded.' }
# Offline: the libraries bring their licences, and a release shouldn't depend on more websites.
cargo about generate --config packaging/about.toml --manifest-path crates/app/Cargo.toml --locked --offline --fail `
    --output-file (Join-Path $folder 'THIRD-PARTY-LICENSES.txt') packaging/about.hbs
if ($LASTEXITCODE -ne 0) { throw 'A licence is missing or not in packaging/about.toml.' }

Write-Host "== build $version"
# With the C runtime inside, the program needs no Visual C++ package on other PCs.
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
# Only a release looks for newer versions (crates/app/src/updating.rs).
$env:SCANNER_RELEASE = '1'
cargo build --release --locked -p app --target $target
if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
$program = Join-Path $folder 'scanner-app.exe'
Copy-Item (Join-Path $root "target/$target/release/app.exe") $program
$content = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($program))
if ($content -match '(?i)(vcruntime|msvcp)\d+\w*\.dll') { throw "The program needs $($Matches[0]), which other PCs may not have." }

Write-Host "== pack"
Copy-Item packaging/README.txt $folder
# The app saves everything beside the folder "scans" (library.rs), so this keeps it here.
New-Item -ItemType Directory (Join-Path $folder 'scans') | Out-Null
$notices = [ordered]@{
    'solidcraft' = 'vendor/solidcraft/LICENSE-APACHE', 'vendor/solidcraft/LICENSE-MIT',
                   'vendor/solidcraft/NOTICE', 'vendor/solidcraft/ATTRIBUTION.md'
    'solidcore'  = 'vendor/solidcraft/solidcore/LICENSE', 'vendor/solidcraft/solidcore/NOTICE'
    'egui'       = 'vendor/egui/LICENSE-APACHE', 'vendor/egui/LICENSE-MIT'
    'egui-fonts' = Get-ChildItem vendor/egui/crates/epaint_default_fonts/fonts/*.txt
    'winit'      = 'vendor/winit/LICENSE'
    'ibm-plex'   = 'crates/app/fonts/ibm-plex-sans/OFL.txt'
}
foreach ($part in $notices.Keys) {
    $to = New-Item -ItemType Directory (Join-Path $folder "licences/$part")
    Copy-Item $notices[$part] $to
}
$zip = "$folder.zip"
# Not Compress-Archive: it leaves out empty folders.
[IO.Compression.ZipFile]::CreateFromDirectory($folder, $zip, 'Optimal', $true)

Write-Host "== installer"
$setup = "scanner-app-$version-windows-x64-setup"
& $compiler /Qp "/DVersion=$version" "/DFileVersion=$($version -replace '[-+].*')" "/DSource=$folder" `
    "/O$output" "/F$setup" packaging/installer.iss
if ($LASTEXITCODE -ne 0) { throw 'The installer could not be made.' }
Remove-Item -Recurse -Force $folder

$sums = foreach ($file in $zip, (Join-Path $output "$setup.exe")) {
    $hash = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $file)`n"
}
# The format of sha256sum, which the app's updater reads.
[IO.File]::WriteAllText((Join-Path $output 'SHA256SUMS.txt'), -join $sums)
Get-ChildItem $output | ForEach-Object { Write-Host "$($_.Name)  $($_.Length) bytes" }
