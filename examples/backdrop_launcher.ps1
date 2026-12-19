# Interactive Software comparison. The user data directory and global keyboard are never used.
param(
    [ValidateRange(1,10)][int] $Runs = 3,
    [ValidateRange(1,60)][int] $Cycles = 10,
    [ValidateRange(2,200)][int] $Rapid = 30,
    [ValidateSet('light','dark')][string] $Theme = 'dark',
    [switch] $NoTransitions,
    [switch] $Flush,
    [string] $Exe = (Join-Path $PSScriptRoot '../target/x86_64-pc-windows-msvc/release/examples/backdrop_spike.exe')
)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
. (Join-Path $PSScriptRoot 'support/backdrop_screen.ps1')

function Measure-Launcher([string]$Mode, [int]$Run) {
    $argsForProbe = if ($Mode -eq 'solid') { 'none --reveal=immediate' }
        elseif ($Flush) { 'acrylic --reveal=flush' }
        else { 'acrylic --reveal=cloak' }
    $info = [Diagnostics.ProcessStartInfo]::new($Exe, "--launcher --trace $Theme $argsForProbe")
    if ($NoTransitions) { $info.Arguments += ' --no-transitions' }
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($info)
    $output = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    $cases = [Collections.Generic.List[object]]::new()
    $h = [IntPtr]::Zero
    try {
        for ($j=0; $j -lt 120 -and !$process.HasExited; $j++) {
            Wait-Desktop 25
            $h = [RecallScreen]::Find($process.Id)
            if ($h -ne 0) { break }
        }
        if ($h -eq 0) { throw 'Missing probe HWND' }
        $null = [RecallScreen]::SetWindowPos($h,-1,$form.Left+25,$form.Top+25,0,0,1)
        Wait-Desktop 600
        $null = [RecallScreen]::SetForegroundWindow($h)
        Wait-Desktop 250
        [RecallScreen]::Key($h,120) # F9, home
        Wait-Desktop 90

        # Two complete note/backspace sequences, then retain n for the recall phase.
        $length = 0
        foreach ($vk in (@(78,79,84,69,8,8,8,8)*2 + @(78))) {
            $length += $(if ($vk -eq 8) { -1 } else { 1 })
            $cases.Add(@{ Phase='typing'; Length=$length; Frames=[RecallScreen]::Capture($h,135,$vk,22,$true) })
            [Windows.Forms.Application]::DoEvents()
        }
        Wait-Desktop 300
        foreach ($i in 1..7) { [RecallScreen]::Key($h,40); Wait-Desktop 24 }
        Wait-Desktop 200
        [RecallScreen]::Key($h,120) # last result, scrolled
        Wait-Desktop 80
        foreach ($i in 1..7) { [RecallScreen]::Key($h,38); Wait-Desktop 24 }
        Wait-Desktop 270
        [RecallScreen]::Key($h,120) # first result
        Wait-Desktop 100

        foreach ($i in 1..$Cycles) {
            [RecallScreen]::Key($h,118) # F7, let the OS hide transition settle
            $cases.Add(@{ Phase='recall'; Length=$length; Frames=[RecallScreen]::Capture($h,690,0,0,$true) })
            [Windows.Forms.Application]::DoEvents()
        }
        [RecallScreen]::Key($h,120)
        Wait-Desktop 100
        foreach ($i in 1..$Rapid) {
            $vk = if ($i % 2) {8} else {78} # alternate home and results before animation settles
            $length = if ($i % 2) {0} else {1}
            [RecallScreen]::Key($h,119)
            $cases.Add(@{ Phase='rapid'; Length=$length; Frames=[RecallScreen]::Capture($h,200,$vk,135,$true) })
            [Windows.Forms.Application]::DoEvents()
        }
        Wait-Desktop 400
        [RecallScreen]::Key($h,120)
        Wait-Desktop 100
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
    $shows = [regex]::Matches($log,'recall=(\d+) shown=(\d+) redraw=(\d+) deferred=(\d+) end=(\d+) cloaked=(\w+) timeout=(\w+)')
    $edits = [regex]::Matches($log,'edit=(\d+) model=(\d+) length=(\d+) rows=(\d+)')
    $memory = [regex]::Matches($log,'private_bytes=(\d+) private_working_set=(\d+)')
    $state = [regex]::Matches($log,'input_focused=(\w+) opacity=(\S+) scroll=(\S+)')
    if ($shows.Count -ne ($Cycles+$Rapid) -or $edits.Count -ne (17+$Rapid) -or $memory.Count -ne 5 -or
        $state.Count -ne 5 -or $log -notmatch 'renderer=software' -or $log -match 'timeout=true|sample_focused=false|input_focused=false' -or
        ($Mode -eq 'acrylic' -and $log -match 'active=false|cloaked=false')) {
        throw "Invalid launcher run ($Mode) $log"
    }

    if ([double]$state[1].Groups[3].Value -ge 0 -or [double]$state[2].Groups[3].Value -le [double]$state[1].Groups[3].Value) {
        throw 'Keyboard selection did not scroll to the last result and return to the first'
    }
    $ei = $si = 0
    $header = if ($Theme -eq 'dark') { 0x2e2e2e } else { 0xffffff }
    foreach ($case in $cases) {
        $frames = $case.Frames
        $row = [ordered]@{
            Theme=$Theme; Mode=$Mode; Run=$Run; Phase=$case.Phase; Seq=0; Length=$case.Length
            FirstMs=$null; InputMs=$null; ModelMs=$null; Blank=0; Stale=0; Drop=0; Partial=0
            InkChanged=$null; ListColors=$null; ListEnd=$null; Body=$null; GapMs=$null
            Fade=0; PB=$null; PWS=$null; Scroll=$null; Opacity=$null; BeforeFirst=$null
            NoTransitions=$NoTransitions.IsPresent
            Flush=($Flush -and $Mode -eq 'acrylic')
        }
        $row.GapMs = ($frames[-1].Time-$frames[0].Time)/10000/($frames.Count-1)
        $row.Body = $frames[-1].Body.ToString('X6')
        if ($case.Phase -ne 'typing') {
            $start = [long]$shows[$si].Groups[1].Value
            $marker = if ($si % 2) { 0xd47800 } else { 0x608000 }
            $old = if ($si % 2) { 0x608000 } else { 0xd47800 }
            $si++
            $row.Seq = $si
            $colors = [Collections.Generic.HashSet[int]]::new()
            $hidden = $false
            $cleared = $false
            foreach ($s in $frames) {
                $red = $s.Header -eq 255 -and $s.Body -eq 255 -and $s.Marker -eq 255
                if (!$s.Visible) { $hidden = $true }
                if ($red) { $cleared = $true }
                if ($s.Time -lt $start) {
                    continue
                }
                if ($null -eq $row.FirstMs -and ($s.Header -ne $header -or $s.Marker -ne $marker)) {
                    # BGR landmarks distinguish an OS fade tail from a material-only frame.
                    $row.BeforeFirst += ('{0:X6}/{1:X6}/{2:X6} ' -f $s.Header,$s.Body,$s.Marker)
                }
                if ($s.Header -eq $header -and $s.Marker -eq $marker) {
                    if ($null -eq $row.FirstMs) { $row.FirstMs = ($s.Time-$start)/10000 }
                    $null = $colors.Add($s.Selection)
                } elseif ($null -ne $row.FirstMs) { $row.Drop++ }
                elseif ($s.Marker -eq $old) { $row.Stale++ }
                elseif ($red) { continue }
                # A fading old window can still be blended over the red test card.
                elseif (!$cleared -and ($s.Header -ne $s.Body -or $s.Marker -ne $s.Body) -and
                    $s.Header -ne $header -and $s.Marker -ne $marker) { $row.Fade++ }
                elseif ($s.Header -ne $header -and $s.Marker -ne $marker) { $row.Blank++ }
                else { $row.Partial++ }
            }
            if (!$hidden -or $null -eq $row.FirstMs) { throw "Missing hidden interval or frame at $Mode $si" }
            $row.ListColors = $colors.Count
            $row.ListEnd = $frames[-1].Selection.ToString('X6')
        }
        if ($case.Phase -ne 'recall') {
            $edit = $edits[$ei].Groups
            $ei++
            if ($case.Phase -eq 'typing') { $row.Seq = $ei }
            $expected = if ($ei % 2) { 0x0055cc } else { 0xcc5566 }
            if ([int]$edit[3].Value -ne $case.Length -or [int]$edit[4].Value -ne $(if ($case.Length) {8} else {0})) {
                throw "Unexpected query length or result count at $Mode edit $ei"
            }
            $row.ModelMs = ([long]$edit[2].Value-[long]$edit[1].Value)/10000
            $before = $null
            foreach ($s in $frames) {
                if (!$s.Sent) {
                    if ($s.Header -eq $header) { $before = $s.Ink }
                } elseif ($s.Edit -eq $expected -and $s.Header -eq $header) {
                    $row.InputMs = ($s.Time-$s.Sent)/10000
                    $row.InkChanged = $null -ne $before -and $s.Ink -ne $before
                    break
                }
            }
            if ($null -eq $row.InputMs) { throw "No edit frame $Mode $ei" }
            $row.ListColors = @($frames | Where-Object Sent | Select-Object -ExpandProperty Selection -Unique).Count
            $row.ListEnd = $frames[-1].Selection.ToString('X6')
        }
        [pscustomobject]$row
    }
    for ($i=0; $i -lt 5; $i++) {
        foreach ($field in @($row.Keys)) { $row[$field]=$null }
        $row.Theme=$Theme; $row.Mode=$Mode; $row.Run=$Run; $row.Phase='memory'; $row.Seq=$i+1
        $row.NoTransitions=$NoTransitions.IsPresent
        $row.Flush=($Flush -and $Mode -eq 'acrylic')
        $row.PB=[long]$memory[$i].Groups[1].Value; $row.PWS=[long]$memory[$i].Groups[2].Value
        $row.Scroll=$state[$i].Groups[3].Value; $row.Opacity=$state[$i].Groups[2].Value
        [pscustomobject]$row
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
        $modes = if ($run % 2) { 'solid','acrylic' } else { 'acrylic','solid' }
        foreach ($mode in $modes) { Measure-Launcher $mode $run }
    }
} finally {
    $form.Dispose()
    $null = [RecallScreen]::SetThreadDpiAwarenessContext($previous)
}
