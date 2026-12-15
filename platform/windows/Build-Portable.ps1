#Requires -Version 5.1
param([string]$ArchivePath, [switch]$GpuiPreview, [switch]$UseBuiltApp)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$preview = Join-Path $root 'preview'
$archiver = (Get-Command 7z.exe -ErrorAction SilentlyContinue).Source
if (!$archiver) { $archiver = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) '7-Zip/7z.exe' }
if (!(Test-Path -LiteralPath $archiver -PathType Leaf)) {
    throw '7-Zip is required to build or extract the Windows portable package.'
}

function Get-Sha256([string]$File) {
    $hash = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($File)
    try { [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '') }
    finally {
        $stream.Dispose()
        $hash.Dispose()
    }
}

function Expand-PortableArchive([string]$File) {
    $fileInfo = Get-Item -LiteralPath $File
    # WebView2 failed during creation in the development checkout on the test PC.
    # Keep the archive in preview, but run the GPUI build outside the checkout.
    $isPreview = $GpuiPreview -or $fileInfo.BaseName.StartsWith('YTM-Desk-Next-GPUI-Preview-')
    $base = if ($isPreview) {
        Join-Path $env:LOCALAPPDATA 'YTM Desk GPUI Preview'
    } else {
        Join-Path $fileInfo.DirectoryName $fileInfo.BaseName
    }
    $output = $base
    for ($suffix = 2; Test-Path -LiteralPath $output; $suffix++) {
        $output = "$base-$suffix"
    }
    $null = New-Item -ItemType Directory -Path $output
    & $archiver x $fileInfo.FullName "-o$output" -bsp0 -bso0
    if ($LASTEXITCODE -ne 0) { throw 'Portable package extraction failed.' }

    $app = @(Get-ChildItem -LiteralPath $output -Recurse -File -Filter 'YTM Desk Next.exe')
    if ($app.Count -ne 1) { throw 'The extracted package must contain one YTM Desk Next.exe.' }
    $exe = $app[0].FullName
    if ($isPreview) {
        $folder = $app[0].DirectoryName
        if (!(Test-Path -LiteralPath (Join-Path $folder 'YtmLyricsGpui.exe') -PathType Leaf)) {
            throw 'GPUI renderer is missing from the extracted preview.'
        }
        $exe = (Rename-Item -LiteralPath $exe -NewName 'ytm-desk-next.exe' -PassThru).FullName
        $link = Join-Path $fileInfo.DirectoryName "$($fileInfo.BaseName).lnk"
        if (!(Test-Path -LiteralPath $link)) {
            $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
            $shortcut.TargetPath = $exe
            $shortcut.WorkingDirectory = $folder
            $shortcut.Save()
        }
    }
    Write-Host "Archive: $($fileInfo.FullName)"
    Write-Host "Extracted executable: $exe"
}

if ($ArchivePath) {
    Expand-PortableArchive $ArchivePath
    exit 0
}

Push-Location $root
$stage = $null
try {
    if (!$UseBuiltApp) {
        & (Join-Path $PSScriptRoot 'Build-AudioHost.ps1')
        & npm.cmd run tauri build -- --no-bundle
        if ($LASTEXITCODE -ne 0) { throw 'Windows application build failed.' }
    }
    if ($GpuiPreview) {
        $manifest = 'platform/gpui-overlay/Cargo.toml'
        & cargo build --release --locked --manifest-path $manifest
        if ($LASTEXITCODE -ne 0) { throw 'GPUI renderer build failed.' }
        $gpuiMeta = & cargo metadata --format-version 1 --no-deps --manifest-path $manifest
        if ($LASTEXITCODE -ne 0) { throw 'Cannot locate GPUI build output.' }
        $renderer = Join-Path ($gpuiMeta | ConvertFrom-Json).target_directory 'release/ytm-lyrics-gpui.exe'
    }
    $metadata = & cargo metadata --format-version 1 --no-deps --manifest-path src-tauri/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate the Rust build output.' }
    $target = ($metadata | ConvertFrom-Json).target_directory

    $deps = Join-Path $root 'src-tauri/target/portable-deps'
    $null = New-Item -ItemType Directory -Path $deps -Force
    $mpvName = 'libmpv-v0.42.0-x86_64-w64-mingw32-lgpl.zip'
    $mpvRelease = 'https://github.com/mpv-player/mpv/releases/download/v0.42.0'
    $mpvSha = '8e5f77430efc53ef175804ba6618527e3af0448a0dcabf04d3cc72659d1a6fce'
    $mpvArchive = Join-Path $deps $mpvName
    if (!(Test-Path -LiteralPath $mpvArchive -PathType Leaf)) {
        $download = Join-Path $deps ([guid]::NewGuid().ToString('N') + '.tmp')
        try {
            & curl.exe --fail --location --silent --show-error "$mpvRelease/$mpvName" -o $download
            if ($LASTEXITCODE -ne 0) { throw 'Cannot download the official libmpv component.' }
            if ((Get-Sha256 $download) -ne $mpvSha) { throw 'libmpv component checksum mismatch.' }
            try { [IO.File]::Move($download, $mpvArchive) }
            catch [IO.IOException] { if (!(Test-Path -LiteralPath $mpvArchive -PathType Leaf)) { throw } }
        } finally {
            if (Test-Path -LiteralPath $download -PathType Leaf) { Remove-Item -LiteralPath $download }
        }
    }
    if ((Get-Sha256 $mpvArchive) -ne $mpvSha) { throw 'Cached libmpv component checksum mismatch.' }

    $id = (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [guid]::NewGuid().ToString('N').Substring(0,6)
    $stage = Join-Path $deps $id
    $bundle = Join-Path $stage 'YTM Desk Next'
    $null = New-Item -ItemType Directory -Path $bundle -Force
    Copy-Item -LiteralPath (Join-Path $target 'release/ytm-desk-next.exe') -Destination (Join-Path $bundle 'YTM Desk Next.exe')
    Copy-Item -LiteralPath 'README.md' -Destination $bundle
    if ($GpuiPreview) {
        Copy-Item -LiteralPath $renderer -Destination (Join-Path $bundle 'YtmLyricsGpui.exe')
        Copy-Item -LiteralPath 'platform/gpui-overlay/GPUI.md' -Destination $bundle
    }
    foreach ($resource in @('tools','browser-sync','connect')) {
        Copy-Item -LiteralPath (Join-Path 'src-tauri' $resource) -Destination $bundle -Recurse
    }
    $mpvStage = Join-Path $stage 'libmpv'
    & $archiver x $mpvArchive "-o$mpvStage" -bsp0 -bso0
    if ($LASTEXITCODE -ne 0) { throw 'Cannot extract the libmpv component.' }
    $mpvDll = Get-ChildItem -LiteralPath $mpvStage -Recurse -File -Filter 'libmpv-2.dll' | Select-Object -First 1
    $mpvLicense = Get-ChildItem -LiteralPath $mpvStage -Recurse -File -Filter 'LICENSE.LGPL' | Select-Object -First 1
    if (!$mpvDll -or !$mpvLicense) { throw 'The official archive is missing the libmpv runtime or its license.' }
    Copy-Item -LiteralPath $mpvDll.FullName -Destination (Join-Path $bundle 'tools/libmpv-2.dll') -Force
    Copy-Item -LiteralPath $mpvLicense.FullName -Destination (Join-Path $bundle 'tools/libmpv-LICENSE.LGPL.txt') -Force
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'THIRD-PARTY-LIBMPV.txt') -Destination $bundle

    $null = New-Item -ItemType Directory -Path $preview -Force
    $variant = if ($GpuiPreview) { "GPUI-Preview-" } else { "" }
    $archive = Join-Path $preview "YTM-Desk-Next-${variant}Windows-x64-$id.7z"
    Push-Location $stage
    try {
        # Bound peak compressor memory for iterative builds alongside a running player.
        $compression = if ($GpuiPreview) { @('-mx=5','-md=8m','-mmt=1') } else { @('-mx=7','-mmt=2') }
        & $archiver a -t7z @compression -bsp0 -bso0 $archive 'YTM Desk Next'
        if ($LASTEXITCODE -ne 0) { throw 'Portable packaging failed.' }
    } finally { Pop-Location }
    Expand-PortableArchive $archive
} finally {
    Pop-Location
    if ($stage -and (Test-Path -LiteralPath $stage -PathType Container)) {
        $stagePath = (Resolve-Path -LiteralPath $stage).Path
        $depsPath = (Resolve-Path -LiteralPath $deps).Path
        if ((Split-Path -Parent $stagePath) -eq $depsPath -and (Split-Path -Leaf $stagePath) -eq $id) {
            Remove-Item -LiteralPath $stagePath -Recurse -ErrorAction SilentlyContinue
        }
    }
}
