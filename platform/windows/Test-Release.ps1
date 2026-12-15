#Requires -Version 5.1
# Run from an x64 VS developer shell. The test binary needs the same common-controls binding as the application.
param([string]$Installer)
$ErrorActionPreference = 'Stop'
# Developer shells can inherit PS7 modules that shadow Windows PowerShell 5.1.
if ($PSVersionTable.PSEdition -eq 'Desktop') {
    Import-Module (Join-Path $PSHOME 'Modules/Microsoft.PowerShell.Utility/Microsoft.PowerShell.Utility.psd1') -Force
}
if (!(Get-Command mt.exe -ErrorAction SilentlyContinue)) { throw 'Run from an x64 Visual Studio Developer PowerShell.' }
$previous = @($env:TEMP, $env:TMP, $env:YTM_VERIFY_PACKAGE)
if ($Installer) {
    $env:YTM_VERIFY_PACKAGE = (Resolve-Path -LiteralPath $Installer).Path
    if (!(Test-Path -LiteralPath "$env:YTM_VERIFY_PACKAGE.sig")) { throw 'Missing .exe.sig file.' }
}
Push-Location (Join-Path $PSScriptRoot '../..')
try {
    if ($Installer) {
        $folder = $env:YTM_VERIFY_PACKAGE.Substring(0, $env:YTM_VERIFY_PACKAGE.Length - 4)
        if (Test-Path -LiteralPath $folder -PathType Container) {
            $version = (Get-Content src-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
            $exe = Join-Path $folder 'ytm-desk-next.exe'
            foreach ($file in @('tools/YtmAudio.exe','tools/YtmMedia.exe','tools/YtmMpv.exe','tools/yt-dlp.exe','connect/bridge.cjs','connect/connect.cjs','connect/connect-client.cjs')) {
                $source = Join-Path 'src-tauri' $file
                $copy = Join-Path $folder $file
                if ((Get-FileHash -LiteralPath $copy).Hash -ne (Get-FileHash -LiteralPath $source).Hash) { throw "Package mismatch: $file" }
            }
            if ((Get-FileHash -LiteralPath $exe).Hash -ne (Get-FileHash -LiteralPath 'src-tauri/target/release/ytm-desk-next.exe').Hash) { throw 'Packaged binary mismatch' }
            & (Join-Path $PSScriptRoot 'Test-UpdateFlow.ps1') -Binary $exe -Version $version
        }
    }
    & node --test tests/lyrics-progress.mjs tests/connect-sync.cjs
    if ($LASTEXITCODE) { throw 'Lyric progress tests failed.' }
    $testBinary = & cargo test --release --manifest-path src-tauri/Cargo.toml --lib --no-run --message-format=json |
        ForEach-Object {
            $item = $_ | ConvertFrom-Json
            if ($item.reason -eq 'compiler-artifact' -and $item.profile.test -and $item.executable) { $item.executable }
        } | Select-Object -Last 1
    if ($LASTEXITCODE -or !$testBinary) { throw 'Failed to compile Rust tests.' }
    $testDir = (New-Item -Force -ItemType Directory -Path 'src-tauri/target/qa-temp').FullName
    $env:TEMP = $testDir
    $env:TMP = $testDir
    $harness = Join-Path $testDir 'tests.exe'
    $manifest = Join-Path $testDir 'tests.manifest'
    Copy-Item -LiteralPath $testBinary -Destination $harness -Force
    Set-Content -LiteralPath $manifest -Encoding ascii -Value '<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency></assembly>'
    & mt.exe -nologo -manifest $manifest "-outputresource:$harness;#1"
    if ($LASTEXITCODE) { throw 'Failed to embed test manifest.' }
    & $harness
    if ($LASTEXITCODE) { throw 'Rust tests failed.' }
} finally {
    $env:TEMP, $env:TMP, $env:YTM_VERIFY_PACKAGE = $previous
    Pop-Location
}
