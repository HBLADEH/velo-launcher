param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Helper,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$LegacyCopySource,
    [switch]$MeasureResources
)
$ErrorActionPreference = 'Stop'
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$Helper = (Resolve-Path -LiteralPath $Helper).Path
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
if (Test-Path -LiteralPath $OutputDirectory) { throw 'Complete pages verification needs a fresh directory.' }
New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
$fixture = Join-Path $OutputDirectory 'fixture'
& $Helper --prepare-ui $fixture
if ($LASTEXITCODE -ne 0) { throw 'Failed to prepare complete pages fixture.' }
$dataDirectory = Join-Path $fixture 'data'
if ($LegacyCopySource) {
    $source = (Resolve-Path -LiteralPath $LegacyCopySource).Path
    $sourceHashes = @{}
    foreach ($name in @('config.json','history.json','application-library.json','quick-launch.json','index.json')) {
        if (Test-Path -LiteralPath (Join-Path $source $name)) { $sourceHashes[$name] = (Get-FileHash -LiteralPath (Join-Path $source $name)).Hash }
    }
    # Keep all copied old fields/IDs/unknown data. Add only the synthetic helper
    # directory needed for repeatable callback checks, in the disposable copy.
    $nativeHelper = Join-Path (Split-Path -Parent $Helper) 'rs11_windows.exe'
    & $nativeHelper --prepare-copy $source $dataDirectory (Join-Path $fixture 'apps')
    if ($LASTEXITCODE -ne 0) { throw 'Failed to create an isolated old data copy.' }
}
$manual = Join-Path $fixture 'manual'
New-Item -ItemType Directory -Path $manual | Out-Null
$manualShortcut = Join-Path $manual 'RS11 自定义应用.URL'
Set-Content -LiteralPath $manualShortcut -Value '[InternetShortcut]', 'URL=steam://rungameid/42' -Encoding ascii
$instance = 'rs11-ui-' + [guid]::NewGuid().ToString('N')
foreach ($mode in @('pages-smoke-test','pages-restart-test')) {
    if ($mode -eq 'pages-restart-test') {
        # Simulate a pinned application disappearing inside this disposable fixture.
        $shortcut = Join-Path $fixture 'apps/RS10 启动验证.lnk'
        Move-Item -LiteralPath $shortcut -Destination "$shortcut.offline"
    }
    $log = Join-Path $OutputDirectory ($mode + '.stderr.log')
    $sampleResources = $MeasureResources -and $mode -eq 'pages-smoke-test'
    $phaseFile = Join-Path $dataDirectory 'pages-memory-phase.txt'
    if ($sampleResources -and (Test-Path -LiteralPath $phaseFile)) { Remove-Item -LiteralPath $phaseFile }
    $arguments = @("--$mode", '--diagnostics', "--instance-id=$instance",
        ('--data-dir="' + $dataDirectory + '"'), '--hotkey=Ctrl+Alt+Shift+F11', '--query="RS10 启动验证"')
    if ($sampleResources) { $arguments += '--pages-measure-resources' }
    $process = Start-Process -FilePath $Executable -ArgumentList $arguments `
        -WindowStyle Hidden -PassThru -RedirectStandardError $log
    try {
        # Windows PowerShell 5.1 needs the redirected process handle before exit to retain ExitCode.
        [void]$process.Handle
        $deadline = [DateTime]::UtcNow.AddSeconds(100)
        $memorySamples = [Collections.Generic.List[object]]::new()
        $sampleClock = [Diagnostics.Stopwatch]::StartNew()
        $pollInterval = if ($sampleResources) { 200 } else { 1000 }
        while (-not $process.WaitForExit($pollInterval)) {
            if ([DateTime]::UtcNow -gt $deadline) { throw 'Complete pages verification timed out.' }
            if ($sampleResources) {
                $process.Refresh()
                $phase = 'unphased'
                try {
                    if (Test-Path -LiteralPath $phaseFile) {
                        $phase = (Get-Content -LiteralPath $phaseFile -Raw).Trim()
                    }
                } catch { }
                $privateWorkingSet = $null
                try {
                    $counter = Get-CimInstance Win32_PerfRawData_PerfProc_Process `
                        -Filter "IDProcess = $($process.Id)" -ErrorAction Stop
                    if ($counter) { $privateWorkingSet = [long]$counter.WorkingSetPrivate }
                } catch { }
                if ($process.HasExited) { break }
                $memorySamples.Add([pscustomobject]@{
                    ElapsedMs = [math]::Round($sampleClock.Elapsed.TotalMilliseconds, 1)
                    Phase = $phase
                    PrivateBytes = $process.PrivateMemorySize64
                    PrivateWorkingSet = $privateWorkingSet
                    WorkingSet = $process.WorkingSet64
                })
            }
        }
        $process.Refresh()
        $text = Get-Content -LiteralPath $log -Raw
        Write-Output $text
        if ($process.ExitCode -ne 0 -or $text -notmatch 'event=pages_smoke_result passed=true' -or $text -notmatch 'event=desktop_stopped tray_removed=true') { throw "Complete pages verification failed (exit $($process.ExitCode))." }
        if ($sampleResources) {
            $memoryPath = Join-Path $OutputDirectory ($mode + '-memory.csv')
            $memorySamples | Export-Csv -LiteralPath $memoryPath -Encoding utf8
            $phaseSamples = @($memorySamples | Where-Object { $_.Phase -and $_.Phase -ne 'unphased' })
            if (-not $phaseSamples.Count) { throw 'No named memory phases were sampled.' }
            $summary = $phaseSamples | Group-Object Phase | ForEach-Object {
                $privateBytes = @($_.Group | ForEach-Object { [long]$_.PrivateBytes } | Sort-Object)
                $privateWorkingSet = @(
                    $_.Group | Where-Object { $null -ne $_.PrivateWorkingSet } |
                        ForEach-Object { [long]$_.PrivateWorkingSet } | Sort-Object
                )
                $middle = [int][math]::Floor($privateBytes.Count / 2)
                $privateMedian = if ($privateBytes.Count % 2) {
                    $privateBytes[$middle]
                } elseif ($privateBytes.Count) {
                    ($privateBytes[$middle - 1] + $privateBytes[$middle]) / 2
                } else { $null }
                $workingSetMiddle = [int][math]::Floor($privateWorkingSet.Count / 2)
                $workingSetMedian = if ($privateWorkingSet.Count % 2) {
                    $privateWorkingSet[$workingSetMiddle]
                } elseif ($privateWorkingSet.Count) {
                    ($privateWorkingSet[$workingSetMiddle - 1] + $privateWorkingSet[$workingSetMiddle]) / 2
                } else { $null }
                [pscustomobject]@{
                    Phase = $_.Name
                    Samples = $_.Count
                    MedianPrivateBytes = $privateMedian
                    MedianPrivateWorkingSet = $workingSetMedian
                }
            }
            Write-Output ($summary | ConvertTo-Json -Depth 4)
        }
    } finally { if (-not $process.HasExited) { Stop-Process -Id $process.Id -ErrorAction SilentlyContinue } }
}
$saved = Get-Content -LiteralPath (Join-Path $dataDirectory 'config.json') -Raw -Encoding UTF8 | ConvertFrom-Json
if ($saved.result_layout -ne 'grid' -or $saved.max_results -ne 20 -or $saved.auto_check_updates -or -not $saved.keep_open_on_blur -or -not $saved.prefer_existing_window) { throw 'Settings did not survive restart or an unsaved draft was persisted.' }
if (-not (Test-Path -LiteralPath (Join-Path $dataDirectory 'backup-created.png'))) { throw 'Missing backup screenshot.' }
$snapshots = @(Get-ChildItem -LiteralPath (Join-Path $dataDirectory 'backups') -Directory -Filter 'velo-*')
if ($snapshots.Count -ne 1) { throw 'Expected one settings backup folder.' }
foreach ($name in 'config.json', 'application-library.json') {
    if (-not (Test-Path -LiteralPath (Join-Path $snapshots[0].FullName $name) -PathType Leaf)) { throw "Missing $name in settings backup." }
}
if (-not (Test-Path -LiteralPath $manualShortcut)) { throw 'Removing the custom record changed the source file.' }
Write-Output 'RS-11 settings, grid, import, pin, backup, restart and confirmation integration passed.'
if ($LegacyCopySource) {
    foreach ($name in $sourceHashes.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $source $name)).Hash -ne $sourceHashes[$name]) { throw 'Original old data changed during copy verification.' }
    }
    Write-Output 'RS-11 old data copy passed; all original source file hashes are unchanged.'
}
