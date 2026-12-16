<#
Builds the release executable, the portable zip and, if Inno Setup 6 is installed, the installer.
Output goes to dist\. Set CARGO_TARGET_DIR to build somewhere with more free space.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$version = (Get-Content VERSION -Raw).Trim()

cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc |
    ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
$target = $metadata.target_directory

$name = "WhatsRustApp-$version-portable"
$stage = Join-Path $root "dist\$name"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item (Join-Path $target 'release\WhatsRustApp.exe') $stage
Copy-Item LICENSE, README.md, README-TR.md, THIRD_PARTY_NOTICES.md, SECURITY.md, CHANGELOG.md $stage

# Most dependency licenses require their text to travel with the binary.
$out = Join-Path $stage 'THIRD_PARTY_LICENSES.txt'
$resolved = $metadata.resolve.nodes.id
$packages = $metadata.packages |
    Where-Object { $_.id -in $resolved -and $_.name -ne 'whatsrustapp' } |
    Sort-Object name, version
$text = foreach ($package in $packages) {
    "=============================================================================="
    "$($package.name) $($package.version) - $($package.license)"
    $folder = Split-Path $package.manifest_path -Parent
    $files = Get-ChildItem $folder -File | Where-Object Name -Match '^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)'
    if (-not $files) { "(no license file in the published crate; see $($package.repository))" }
    foreach ($file in $files) { "--- $($file.Name)"; Get-Content $file.FullName -Raw }
}
Set-Content -Path $out -Value $text -Encoding utf8

$zip = Join-Path $root "dist\$name.zip"
Compress-Archive -Path "$stage\*" -DestinationPath $zip -Force

$compiler = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($compiler) {
    & $compiler /Qp "/DVersion=$version" "/DStage=$stage" packaging\installer.iss
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
} else {
    Write-Warning 'Inno Setup 6 not found; only the portable zip was built.'
}
Get-ChildItem dist -File | Select-Object Name, Length
