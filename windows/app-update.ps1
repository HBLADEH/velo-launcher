# Included by core::update::script after the literal, per-update parameters.
# Only the unelevated coordinator has the display pipe. Failure to report a
# stage must never interrupt installation, recovery or restarting the launcher.
function Send-Stage([string]$stage) {
    if ($ProgressPid) {
        try { [Console]::Out.WriteLine($stage) } catch {}
    }
}

$veloScript = $MyInvocation.MyCommand.Path
$veloFailureFile = Join-Path (Split-Path -Parent $veloScript) $veloFailureName
if ($ProgressPid) {
    $progress = Get-Process -Id $ProgressPid -ErrorAction SilentlyContinue
    $veloArguments += '--update-frame=' + [IO.Path]::GetFileNameWithoutExtension($veloScript)
}
try {
    $veloFailure = 'wait-for-exit'
    $veloParent = Get-Process -Id $veloParentPid -ErrorAction SilentlyContinue
    if ($veloParent -and -not $veloParent.WaitForExit(180000)) { throw $veloFailure }
    $veloFailure = 'verify-download'
    $veloHasher = [System.Security.Cryptography.SHA256]::Create()
    $veloStream = [System.IO.File]::OpenRead($veloSource)
    try { $veloHash = [BitConverter]::ToString($veloHasher.ComputeHash($veloStream)).Replace('-', '') }
    finally { $veloStream.Dispose(); $veloHasher.Dispose() }
    if ($veloHash -ne $veloExpected) { throw $veloFailure }
    if ($null -eq $veloInstallArgs) {
        $veloFailure = 'replace-executable'
        Send-Stage 'install'
        $veloReplaced = $false
        for ($veloAttempt = 0; $veloAttempt -lt 180; $veloAttempt++) {
            try {
                Copy-Item -LiteralPath $veloSource -Destination $veloTarget -Force -ErrorAction Stop
                $veloReplaced = $true
                break
            } catch { Start-Sleep -Seconds 1 }
        }
        if (-not $veloReplaced) { throw $veloFailure }
    } else {
        $veloFailure = 'start-installer'
        if ($ProgressPid) {
            # ShellExecute returns after consent. Retain the actual NSIS process
            # handle while it runs its synchronous machine-install transaction.
            $start = [Diagnostics.ProcessStartInfo]::new($veloSource, $veloInstallArgs)
            $start.UseShellExecute = $true
            $start.Verb = 'RunAs'
            Send-Stage 'authorize'
            try { $veloInstaller = [Diagnostics.Process]::Start($start) }
            catch {
                if ($_.Exception.GetBaseException().NativeErrorCode -eq 1223) { $veloFailure = 'cancelled' }
                throw
            }
            if (-not $veloInstaller) { throw $veloFailure }
            Send-Stage 'install'
            $veloInstaller.WaitForExit()
        } else {
            $veloInstaller = Start-Process -FilePath $veloSource -ArgumentList $veloInstallArgs -Verb RunAs -Wait -PassThru
        }
        $veloExitCode = $veloInstaller.ExitCode
        if ($null -eq $veloExitCode) { $veloFailure = 'missing-installer-exit-code'; throw $veloFailure }
        if ($veloExitCode -ne 0) { $veloFailure = 'installer-exit:' + $veloExitCode; throw $veloFailure }
    }
    $veloFailure = 'restart'
    Send-Stage 'restart'
    Remove-Item -LiteralPath $veloFailureFile -Force -ErrorAction SilentlyContinue
    if ($veloArguments.Count) { Start-Process -FilePath $veloTarget -ArgumentList $veloArguments }
    else { Start-Process -FilePath $veloTarget }
} catch {
    $veloFailure | Set-Content -LiteralPath ($veloScript + '.log') -Encoding Ascii -ErrorAction SilentlyContinue
    $veloFailure | Set-Content -LiteralPath ($veloScript + '.result') -Encoding Ascii -ErrorAction SilentlyContinue
    Move-Item -LiteralPath ($veloScript + '.result') -Destination $veloFailureFile -Force -ErrorAction SilentlyContinue
    Send-Stage "failed:$veloFailure"
    if ($veloArguments.Count) { Start-Process -FilePath $veloTarget -ArgumentList $veloArguments -ErrorAction SilentlyContinue }
    else { Start-Process -FilePath $veloTarget -ErrorAction SilentlyContinue }
    exit 1
} finally {
    if ($ProgressPid) {
        if ($progress) { try { $progress.WaitForExit() } catch {} }
        Remove-Item -LiteralPath ([IO.Path]::ChangeExtension($veloScript, 'exe')) -Force -ErrorAction SilentlyContinue
    }
}
Remove-Item -LiteralPath $veloSource -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $veloScript -Force -ErrorAction SilentlyContinue
