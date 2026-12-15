param([int]$OldPid, [string]$Installer, [string]$ExePath, [string]$Digest, [string]$TargetVersion)
$ErrorActionPreference = 'Stop'
$work = Split-Path -LiteralPath $Installer
$result = Join-Path (Split-Path -LiteralPath $work) 'update-result.json'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\YTM Desk Next'
$stage = 'wait'
$exitCode = $null
$originalTemp = $env:TEMP
$originalTmp = $env:TMP
function Read-InstalledDirectory {
    $record = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
    if ($record.InstallLocation) { return $record.InstallLocation.Trim('"') }
    return (Join-Path $env:LOCALAPPDATA 'YTM Desk Next')
}
function Test-InstalledVersion {
    $record = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
    $binary = Join-Path (Read-InstalledDirectory) 'ytm-desk-next.exe'
    if (!$record -or $record.DisplayVersion -ne $TargetVersion -or !(Test-Path -LiteralPath $binary -PathType Leaf)) { return $false }
    $info = (Get-Item -LiteralPath $binary).VersionInfo
    return "$($info.FileMajorPart).$($info.FileMinorPart).$($info.FileBuildPart)" -eq $TargetVersion
}
try {
    for ($i = 0; $i -lt 80; $i++) {
        if (!(Get-Process -Id $OldPid -ErrorAction SilentlyContinue)) { break }
        Start-Sleep -Milliseconds 250
    }
    if (Get-Process -Id $OldPid -ErrorAction SilentlyContinue) { throw 'Still running' }
    $stage = 'digest'
    $file = [IO.File]::Open($Installer, 'Open', 'Read', 'Read')
    try {
        if ((Get-FileHash -InputStream $file -Algorithm SHA256).Hash -ne $Digest) { throw 'Digest mismatch' }
        $stage = 'install'
        $env:TMP = $env:TEMP = (New-Item -ItemType Directory -Path (Join-Path $work 'temp') -Force).FullName
        $argsText = '/S /UPDATE'
        $dest = Read-InstalledDirectory
        if ($ExePath -eq (Join-Path $dest 'ytm-desk-next.exe')) { $argsText += " /D=$dest" }
        $exitCode = (Start-Process -FilePath $Installer -ArgumentList $argsText -WindowStyle Hidden -Wait -PassThru).ExitCode
        $stage = 'verify'
        if ($exitCode -ne 0 -or !(Test-InstalledVersion)) {
            # A silent NSIS run can report success even if the old files are still installed.
            $stage = 'interactive'
            $exitCode = (Start-Process -FilePath $Installer -ArgumentList '/UPDATE' -Wait -PassThru).ExitCode
            if ($exitCode -ne 0 -or !(Test-InstalledVersion)) { throw 'Update did not complete' }
        }
    } finally {
        $file.Dispose()
        $env:TEMP = $originalTemp
        $env:TMP = $originalTmp
    }
    $stage = 'launch'
    $launch = Join-Path (Read-InstalledDirectory) 'ytm-desk-next.exe'
    if (!(Get-Process -Name 'ytm-desk-next' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $launch })) {
        Start-Process -FilePath $launch
    }
    $stage = 'success'
    Remove-Item -LiteralPath $Installer -Force -ErrorAction SilentlyContinue
} catch {
    Add-Type -AssemblyName System.Windows.Forms
    [void][System.Windows.Forms.MessageBox]::Show("Update to $TargetVersion was not confirmed ($stage, exit $exitCode). Please check the installed version before trying again.", 'YTM Desk Next')
} finally {
    @{target=$TargetVersion;stage=$stage;exitCode=$exitCode;time=[DateTime]::UtcNow.ToString('o')} | ConvertTo-Json | Set-Content -LiteralPath $result -Encoding UTF8
}
