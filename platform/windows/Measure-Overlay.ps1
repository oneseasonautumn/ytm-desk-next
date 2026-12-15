#Requires -Version 5.1
# Run after building the release overlay_compare example and the GPUI helper.
param([ValidateSet('base','web','gpui')][string[]]$Modes = @('base','web','gpui'))
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$hostExe = Join-Path $root 'src-tauri/target/release/examples/overlay_compare.exe'
$renderer = Join-Path $root 'platform/gpui-overlay/target/release/ytm-lyrics-gpui.exe'
$folder = Join-Path $env:TEMP ('YtmOverlayCompare-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $folder
Copy-Item -LiteralPath $hostExe,$renderer -Destination $folder
$cpus = [Environment]::ProcessorCount
# Cargo's example target does not inherit Tauri's Common Controls v6 manifest.
$mt = Get-ChildItem (Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\bin\*\x64\mt.exe') | Sort-Object FullName | Select-Object -Last 1 -ExpandProperty FullName
$manifest = Join-Path $folder 'controls.manifest'
& $mt -nologo "-inputresource:$(Join-Path $root 'src-tauri/target/release/ytm-desk-next.exe');#1" "-out:$manifest"
if ($LASTEXITCODE) { throw 'Missing release manifest' }
& $mt -nologo -manifest $manifest "-outputresource:$(Join-Path $folder 'overlay_compare.exe');#1"
if ($LASTEXITCODE) { throw 'Cannot prepare benchmark host' }
foreach ($mode in $Modes) {
    $prefix = Join-Path $folder $mode
    $process = Start-Process -FilePath (Join-Path $folder 'overlay_compare.exe') -ArgumentList $mode,'ytm-lyrics-gpui.exe' -WorkingDirectory $folder -WindowStyle Hidden -PassThru -RedirectStandardOutput "$prefix.out" -RedirectStandardError "$prefix.err"
    Start-Sleep -Milliseconds 4450
    if ($process.HasExited) { Get-Content "$prefix.err"; throw "Failed to start $mode" }
    $ids = @($process.Id)
    $children = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' OR Name='ytm-lyrics-gpui.exe'"
    do {
        $more = @($children | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | Select-Object -ExpandProperty ProcessId)
        $ids += $more
    } while ($more.Count)
    $start = (Get-Process -Id $ids | Measure-Object -Property CPU -Sum).Sum
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $mem = foreach ($n in 1..14) {
        Start-Sleep -Milliseconds 500
        (Get-Process -Id $ids | Measure-Object -Property PrivateMemorySize64 -Sum).Sum / 1MB
    }
    $cpu = (Get-Process -Id $ids | Measure-Object -Property CPU -Sum).Sum - $start
    $elapsed = $timer.Elapsed.TotalSeconds
    if (!$process.WaitForExit(10000)) { throw "Example did not exit, see $folder" }
    $logs = Get-Content "$prefix.out","$prefix.err"
    $fps = @($logs | ForEach-Object { if ($_ -match '^(web_rAF|sweep_fps)=([\d.]+)') { [double]$Matches[2] } })
    if ($mode -ne 'base' -and $fps.Count -lt 5) { $logs; throw "Missing frame samples for $mode" }
    [pscustomobject]@{
        Engine = $mode
        Processes = $ids.Count
        CPUPercent = [math]::Round(100 * $cpu / $elapsed / $cpus, 3)
        PrivateMiB = [math]::Round(($mem | Measure-Object -Average).Average, 1)
        CallbackHz = if ($fps.Count) { [math]::Round(($fps | Select-Object -Skip 1 | Measure-Object -Average).Average, 1) }
    }
}
foreach ($binary in 'overlay_compare.exe','ytm-lyrics-gpui.exe') {
    Remove-Item -LiteralPath (Join-Path $folder $binary)
}
Write-Host "Logs: $folder"
