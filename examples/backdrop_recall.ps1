# Run after cargo build --locked --release --example backdrop_spike (Software).
# Interactive desktop only. Read a single pixel column inside the probe, never save images.
param(
    [ValidateRange(1, 100)][int] $Cycles = 10,
    [ValidateRange(1, 10)][int] $Runs = 1,
    [ValidateSet('immediate','cloak','flush')][string[]] $Modes = @('immediate','cloak','flush'),
    [ValidateSet('light','dark')][string] $Theme = 'dark',
    [switch] $SlowFrame,
    [string] $Exe = (Join-Path $PSScriptRoot '../target/x86_64-pc-windows-msvc/release/examples/backdrop_spike.exe')
)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
. (Join-Path $PSScriptRoot 'support/backdrop_screen.ps1')

function Test-Recall([string]$Mode, [int]$Run) {
    $info = [Diagnostics.ProcessStartInfo]::new($Exe, "acrylic $Theme --trace --reveal=$Mode")
    if ($SlowFrame) { $info.Arguments += ' --slow-frame' }
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($info)
    $output = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    $samples = [Collections.Generic.List[object]]::new()
    $h = [IntPtr]::Zero
    try {
        for ($j=0; $j -lt 120 -and !$process.HasExited; $j++) {
            Wait-Desktop 25
            $h = [RecallScreen]::Find($process.Id)
            if ($h -ne 0) { break }
        }
        if ($h -eq 0) { throw "Missing probe HWND" }
        $null = [RecallScreen]::SetWindowPos($h,-1,$form.Left+25,$form.Top+25,0,0,1)
        $null = [RecallScreen]::SetForegroundWindow($h)
        Wait-Desktop 800
        foreach ($i in 1..$Cycles) {
            if ($process.HasExited) { throw "Probe exited" }
            $null = [RecallScreen]::PostMessageW($h,256,72,0x00230001)
            $null = [RecallScreen]::PostMessageW($h,257,72,0xC0230001)
            Wait-Desktop 695
            if ([RecallScreen]::IsWindowVisible($h)) { throw "H failed to hide probe" }
            $samples.Add([RecallScreen]::Capture($h))
            Wait-Desktop 240
            if (![RecallScreen]::IsWindowVisible($h)) { throw "Missing show" }
        }
    } finally {
        if (!$process.HasExited) {
            if ($h -ne 0) { $null = [RecallScreen]::PostMessageW($h,16,0,0) }
            if (!$process.WaitForExit(2000)) { $process.Kill() }
        }
        $log = $output.GetAwaiter().GetResult()
        $diagnostics = $errors.GetAwaiter().GetResult()
        $process.Dispose()
    }
    if ($diagnostics) { throw "Probe error: $diagnostics" }
    $times = [regex]::Matches($log,'recall=(\d+) shown=(\d+) redraw=(\d+) deferred=(\d+) end=(\d+) cloaked=(\w+) timeout=(\w+)')
    $memory = [regex]::Matches($log,'private_bytes=(\d+) private_working_set=(\d+)')
    if ($log -notmatch 'renderer=software' -or $log -match 'active=false|sample_focused=false|timeout=true' -or
        $times.Count -ne $Cycles -or $memory.Count -ne $Cycles) { throw "Invalid run: $log" }
    for ($i=0; $i -lt $Cycles; $i++) {
        $t = $times[$i].Groups
        if (($t[6].Value -eq 'true') -ne ($Mode -ne 'immediate')) { throw "Unexpected cloak result" }
        $start = [long]$t[1].Value
        $frames = $samples[$i]
        # COLORREF is BGR. Red is the underlay. Only an intact header + new marker counts.
        $header = if ($Theme -eq 'dark') { 0x202020 } else { 0xfcf8f6 }
        $new = if ($i % 2 -eq 0) { 0x608000 } else { 0xd47800 }
        $old = if ($i % 2 -eq 0) { 0xd47800 } else { 0x608000 }
        $first = $null
        $blank = $stale = $partial = $drop = $black = 0
        $blankBody = $null
        $gaps = @()
        $prev = 0
        foreach ($s in $frames) {
            if ($prev) { $gaps += ($s.Time-$prev)/10000 }
            $prev = $s.Time
            if ($s.Time -lt $start) { continue }
            if ($s.Marker -eq $new -and $s.Header -eq $header) {
                if (!$first) { $first = $s.Time }
            } elseif ($first) { $drop++ }
            elseif ($s.Marker -eq $old) { $stale++ }
            elseif ($s.Header -eq 255 -and $s.Body -eq 255 -and $s.Marker -eq 255) { continue }
            elseif ($s.Header -ne $header -and $s.Marker -ne $new) {
                $blank++
                if (!$s.Header -and !$s.Body -and !$s.Marker) { $black++ }
                if ($null -eq $blankBody) { $blankBody = $s.Body.ToString('X6') }
            }
            else { $partial++ }
        }
        if (!$first -or $frames[0].Time -ge $start -or $frames[0].Marker -ne 255 -or
            $frames[0].Header -ne 255 -or $frames[0].Body -ne 255 -or $frames[-1].Body -eq 255) {
            throw "Missing underlay, first frame or material in $Mode cycle $i, check desktop and focus"
        }
        [pscustomobject]@{
            Theme=$Theme; SlowFrame=$SlowFrame.IsPresent
            Mode=$Mode; Run=$Run; Cycle=$i+1; Blank=$blank; Stale=$stale; Partial=$partial; Drop=$drop
            Black=$black; BlankBgr=$blankBody; LastBgr=$frames[-1].Body.ToString('X6')
            ShowMs=([long]$t[2].Value-$start)/10000; RedrawMs=([long]$t[3].Value-$start)/10000
            DeferredMs=([long]$t[4].Value-$start)/10000; EndMs=([long]$t[5].Value-$start)/10000
            FirstMs=($first-$start)/10000; GapMs=($gaps | Measure-Object -Average).Average
            PB=[long]$memory[$i].Groups[1].Value; PWS=[long]$memory[$i].Groups[2].Value
        }
    }
}

$previous = [RecallScreen]::SetThreadDpiAwarenessContext(-4)
$form = [Windows.Forms.Form]::new()
try {
    $form.FormBorderStyle = 'None'
    $form.StartPosition = 'Manual'
    $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $form.Bounds = [Drawing.Rectangle]::new($area.X+15,$area.Y+15,[Math]::Min(1360,$area.Width-30),[Math]::Min(880,$area.Height-30))
    $form.BackColor = [Drawing.Color]::Red
    $form.Show()
    Wait-Desktop 200
    foreach ($run in 1..$Runs) {
        for ($m=0; $m -lt $Modes.Count; $m++) {
            Test-Recall $Modes[($m+$run-1)%$Modes.Count] $run
        }
    }
} finally {
    $form.Dispose()
    $null = [RecallScreen]::SetThreadDpiAwarenessContext($previous)
}
