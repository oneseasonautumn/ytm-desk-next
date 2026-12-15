#Requires -Version 5.1
# Simulate NSIS and its HKCU record in a private fixture. No installer or app is run.
param([Parameter(Mandatory=$true)][string]$Binary, [Parameter(Mandatory=$true)][string]$Version)
$ErrorActionPreference = 'Stop'
$dir = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "ytm-update-check-$([guid]::NewGuid().ToString('N'))")).FullName
$destDir = (New-Item -ItemType Directory -Path (Join-Path $dir 'YTM Desk Next')).FullName
$bin = Join-Path $destDir 'ytm-desk-next.exe'
Copy-Item -LiteralPath $Binary -Destination $bin
$state = @{version = ''; commands = @()}
function Get-ItemProperty {
    param($LiteralPath,$ErrorAction)
    if (!$LiteralPath.EndsWith('\Uninstall\YTM Desk Next')) { throw 'Unexpected registry key' }
    return [pscustomobject]@{ InstallLocation = $destDir; DisplayVersion = $state.version }
}
function Start-Process {
    param($FilePath,$ArgumentList,$WindowStyle,[switch]$Wait,[switch]$PassThru)
    $state.commands += $ArgumentList
    if ($FilePath -eq $bin) { return }
    if ($FilePath -ne $setup) { throw 'Unexpected executable' }
    if ($ArgumentList -eq '/UPDATE' -or !$retry) { $state.version = $Version }
    return [pscustomobject]@{ ExitCode=0 }
}
function Add-Type { throw 'Unexpected error dialog in update test' }
function Get-Process { param($Id,$Name,$ErrorAction) return $null }
foreach ($retry in @($false,$true)) {
    $state.version = '1.0.0'
    $state.commands = @()
    $folder = New-Item -ItemType Directory -Path (Join-Path $dir "test-$retry")
    $setup = Join-Path $folder.FullName 'setup.exe'
    Set-Content -LiteralPath $setup -Value 'fixture'
    $hash = (Get-FileHash -LiteralPath $setup).Hash
    & (Join-Path $PSScriptRoot 'Apply-Update.ps1') -OldPid 999999 -Installer $setup -ExePath $bin -Digest $hash -TargetVersion $Version
    $report = Get-Content -LiteralPath (Join-Path $dir 'update-result.json') -Raw | ConvertFrom-Json
    if ($report.stage -ne 'success' -or $state.commands[0] -ne "/S /UPDATE /D=$destDir" -or
        ($retry -ne ($state.commands -contains '/UPDATE'))) { throw 'Upgrade simulation failed.' }
}
Remove-Item -LiteralPath $bin -Force
Write-Host 'Verified silent upgrade and unchanged-version fallback with mock installer.'
