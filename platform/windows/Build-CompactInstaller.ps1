#Requires -Version 5.1
param([switch]$UseExistingBinary)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$id = (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [guid]::NewGuid().ToString('N').Substring(0,6)
$work = Join-Path $root "src-tauri/target/compact-installer/$id"
$compiler = Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
$archiver = (Get-Command 7z.exe -ErrorAction SilentlyContinue).Source
if (!$archiver) { $archiver = Join-Path $env:ProgramFiles '7-Zip/7z.exe' }
if (!(Test-Path -LiteralPath $compiler -PathType Leaf)) { throw '.NET Framework C# compiler is required.' }
if (!(Test-Path -LiteralPath $archiver -PathType Leaf)) { throw '7-Zip is required to extract the installer.' }

Push-Location $root
try {
    if (!$UseExistingBinary) {
        & (Join-Path $PSScriptRoot 'Build-AudioHost.ps1')
        & npm.cmd run tauri build -- --no-bundle
        if ($LASTEXITCODE) { throw 'Windows application build failed.' }
    }

    $null = New-Item -ItemType Directory -Path $work -Force
    $helper = Join-Path $work 'SetupLibmpv.exe'
    $compileOptions = @(
        '/nologo', '/optimize+', '/target:exe', '/platform:anycpu', "/out:$helper",
        '/reference:System.IO.Compression.dll', '/reference:System.IO.Compression.FileSystem.dll',
        (Join-Path $PSScriptRoot 'SetupLibmpv.cs')
    )
    & $compiler @compileOptions
    if ($LASTEXITCODE) { throw 'Failed to build the optional libmpv downloader.' }

    $metadata = & cargo metadata --format-version 1 --no-deps --manifest-path src-tauri/Cargo.toml
    if ($LASTEXITCODE) { throw 'Cannot locate the Rust build directory.' }
    $target = ($metadata | ConvertFrom-Json).target_directory
    $version = (Get-Content src-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
    $config = Join-Path $PSScriptRoot 'Compact-Installer.json'
    $previousHelper = $env:YTM_NEXT_LIBMPV_SETUP_HELPER
    try {
        $env:YTM_NEXT_LIBMPV_SETUP_HELPER = $helper
        & npm.cmd run tauri bundle -- --bundles nsis --config $config --no-binary-patching --ci
        if ($LASTEXITCODE) { throw 'Windows installer build failed.' }
    } finally {
        $env:YTM_NEXT_LIBMPV_SETUP_HELPER = $previousHelper
    }

    $file = Get-ChildItem -LiteralPath (Join-Path $target 'release/bundle/nsis') -File -Filter "*_${version}_x64-setup.exe" |
        Select-Object -First 1
    if (!$file) { throw 'Cannot locate the Windows x64 installer.' }

    $preview = Join-Path $root 'preview'
    $null = New-Item -ItemType Directory -Path $preview -Force
    $name = "YTM-Desk-Next-$version-Windows-x64-Compact-Setup-$id"
    $output = Join-Path $preview "$name.exe"
    $extracted = Join-Path $preview $name
    Copy-Item -LiteralPath $file.FullName -Destination $output
    & (Join-Path $PSScriptRoot 'Sign-Update.ps1') -Installer $output -Optional
    & $archiver x $output "-o$extracted" -bsp0 -bso0
    if ($LASTEXITCODE) { throw 'Installer extraction failed.' }
    Write-Host "Installer: $output"
    Write-Host "Extracted folder: $extracted"
} finally {
    Pop-Location
}
