#Requires -Version 5.1
param(
    [Parameter(Mandatory=$true)][string]$Installer,
    [switch]$Optional
)
$ErrorActionPreference = 'Stop'
$keyName = 'YTMDeskNext.Release.v1'
if (![Security.Cryptography.CngKey]::Exists($keyName)) {
    if ($Optional) {
        Write-Warning 'No release signing key. Local build only, in-app updates will reject this installer.'
        return
    }
    throw 'Release signing key not available in this Windows profile.'
}
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../src-tauri')).Path
$exe = (Get-Item -LiteralPath $Installer).FullName
$version = (Get-Content -Raw -LiteralPath (Join-Path $root 'tauri.conf.json') | ConvertFrom-Json).version
if (!(Split-Path -Leaf $exe).Contains($version) -or !$exe.EndsWith('.exe')) { throw 'Installer version mismatch.' }
$pin = (Get-Content -Raw -LiteralPath (Join-Path $root 'update-public-key.txt')).Trim()
$key = [Security.Cryptography.CngKey]::Open($keyName)
try {
    $public = $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    if ($public.Length -ne 72 -or [Convert]::ToBase64String([byte[]](@(4)+$public[8..71])) -cne $pin) { throw 'Wrong release signing key.' }
    $signer = [Security.Cryptography.ECDsaCng]::new($key)
    $sha = [Security.Cryptography.SHA256]::Create()
    $inputFile = [IO.File]::OpenRead($exe)
    try {
        $hash = [BitConverter]::ToString($sha.ComputeHash($inputFile)).Replace('-', '').ToLowerInvariant()
    } finally {
        $inputFile.Dispose()
        $sha.Dispose()
    }
    $payload = [Text.Encoding]::UTF8.GetBytes(("YTM Desk Next", $version, $hash, "") -join [char]10)
    $signature = $signer.SignData($payload, [Security.Cryptography.HashAlgorithmName]::SHA256)
    if ($signature.Length -ne 64 -or !$signer.VerifyData($payload, $signature, [Security.Cryptography.HashAlgorithmName]::SHA256)) { throw 'Signature verification failed.' }
    [IO.File]::WriteAllBytes("$exe.sig", $signature)
    Write-Host "Update signature: $exe.sig"
} finally {
    if ($signer) { $signer.Dispose() }
    $key.Dispose()
}
