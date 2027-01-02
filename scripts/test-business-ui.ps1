param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Helper,
    [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$Helper = (Resolve-Path -LiteralPath $Helper).Path
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
if (Test-Path -LiteralPath $OutputDirectory) { throw 'Business UI verification needs a fresh directory.' }
New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
$fixture = Join-Path $OutputDirectory 'fixture'
& $Helper --prepare-business-ui $fixture
if ($LASTEXITCODE -ne 0) { throw 'Failed to create synthetic business UI fixture.' }
$log = Join-Path $OutputDirectory 'business.stderr.log'
$instance = 'rs10-ui-' + [guid]::NewGuid().ToString('N')
$process = Start-Process -FilePath $Executable -ArgumentList '--business-smoke-test', '--diagnostics', '--reduce-motion',
    "--instance-id=$instance", ('--data-dir="' + (Join-Path $fixture 'data') + '"'), '--hotkey=Ctrl+Alt+Shift+F11', '--query="RS10 启动验证"' `
    -WindowStyle Hidden -PassThru -RedirectStandardError $log
$memberNames = @('RS10 启动验证', 'RS10 组合乙')
$members = @()
try {
    # Windows PowerShell 5.1 needs the redirected process handle before exit to retain ExitCode.
    [void]$process.Handle
    $elapsed = [Diagnostics.Stopwatch]::StartNew()
    $released = $false
    while (-not $process.WaitForExit(100)) {
        if (-not $released -and $members.Count -eq 2 -and (Test-Path -LiteralPath (Join-Path $fixture 'data/release-first-member'))) {
            [IO.File]::WriteAllBytes((Join-Path $fixture "apps/$($memberNames[0]).release"), [byte[]]@())
            if (-not $members[0].WaitForExit(3000)) { throw 'Fixture member did not exit.' }
            [IO.File]::WriteAllBytes((Join-Path $fixture 'data/first-member-exited'), [byte[]]@())
            $released = $true
        }
        if ($elapsed.Elapsed.TotalSeconds -gt 60) { throw 'Business UI verification timed out.' }
        if (-not $members.Count -and (Test-Path -LiteralPath (Join-Path $fixture 'data/start-group-fixture'))) {
            foreach ($name in $memberNames) {
                $members += Start-Process -FilePath (Join-Path $fixture "apps/$name.exe") -WindowStyle Hidden -PassThru
            }
        }
    }
    $process.Refresh()
    $text = Get-Content -LiteralPath $log -Raw
    Write-Output $text
    if ($process.ExitCode -ne 0 -or $text -notmatch 'event=business_smoke_result passed=true' -or
        $text -notmatch 'event=lifecycle_quit' -or $text -notmatch 'event=desktop_stopped tray_removed=true') {
        throw "Business UI verification failed (exit $($process.ExitCode))."
    }
    if ([regex]::Matches($text, 'event=launch_completed').Count -ne 1 -or
        $text -notmatch 'name=switch_original_submits_once_and_learns_once passed=true') {
        throw 'Expected only the explicit bypass to use the ordinary launch path.'
    }
    $aliasEdits = [regex]::Match($text, '(?s)name=alias_fixture_has_target passed=true.*?name=alias_edits_leave_scan_cache_history_and_launches_unchanged passed=true')
    if (-not $aliasEdits.Success -or
        $aliasEdits.Value -notmatch 'name=alias_conflict_preserves_draft_and_results passed=true' -or
        $aliasEdits.Value -match 'event=index_status scanning=true') {
        throw 'The alias editor evidence is missing or a save scheduled an index scan.'
    }
    foreach ($name in $memberNames) {
        $starts = @(Get-Content -LiteralPath (Join-Path $fixture "apps/$name.started"))
        if ($starts.Count -ne 2) { throw "Expected fixture startup and one explicit test launch for $name" }
    }
    foreach ($name in @('business-light.png', 'business-dark.png', 'business-picking-one.png', 'business-picking-two.png', 'business-group-save-run.png', 'business-group-search-report.png', 'business-group-home-report.png', 'business-alias-editor.png', 'business-switch-choice.png')) {
        if (-not (Test-Path -LiteralPath (Join-Path $fixture "data/$name"))) { throw "Missing business snapshot: $name" }
    }
} finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -ErrorAction SilentlyContinue }
    foreach ($name in $memberNames) {
        [IO.File]::WriteAllBytes((Join-Path $fixture "apps/$name.release"), [byte[]]@())
    }
    foreach ($member in $members) {
        if (-not $member.WaitForExit(3000)) { Stop-Process -Id $member.Id -ErrorAction SilentlyContinue }
    }
}
