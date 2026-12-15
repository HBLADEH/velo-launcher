#Requires -Version 5.1
# Exercise the embedded script's file operations without running its elevated
# entry point, registering Velo, or touching the user's installation.
$ErrorActionPreference = 'Stop'
$scriptPath = Join-Path $PSScriptRoot '../windows/machine-install.ps1'
$ast = [Management.Automation.Language.Parser]::ParseFile($scriptPath,[ref]$null,[ref]$null)
foreach ($statement in $ast.EndBlock.Statements) {
    if ($statement -is [Management.Automation.Language.FunctionDefinitionAst]) {
        . ([scriptblock]::Create($statement.Extent.Text))
    }
}
Set-StrictMode -Version 2
$programResources = @('velo-launcher.exe','uninstall.exe','.velo-rust')
$installID = ''
function Registry-State { [pscustomobject]@{ Exists=$false; Values=@() } }
function Shortcut-Paths { @("$fixture\one.lnk","$fixture\two.lnk") }
function Assert-Protected([string]$Path) {
    if (-not $Path.StartsWith($fixture+'\',[StringComparison]::OrdinalIgnoreCase)) { throw 'Outside fixture.' }
}
function Expect-Failure([scriptblock]$Action,[string]$Message) {
    try { & $Action | Out-Null }
    catch { if ($_.Exception.Message -like $Message) { return }; throw }
    throw "Expected failure matching $Message"
}

$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$fixture = Join-Path $temp ('velo-install-files-'+[guid]::NewGuid().ToString('N'))
$root = Join-Path $fixture 'program'
$Payload = Join-Path $fixture 'payload'
$backup = Join-Path $fixture 'backup'
$resources = Join-Path $root '.velo-rust'
$notice = 'licenses\old package\'+[char]0x8bb8+'.txt'
try {
    [void][IO.Directory]::CreateDirectory("$resources\licenses\old package")
    [IO.File]::WriteAllText("$root\velo-launcher.exe",'original')
    [IO.File]::WriteAllText("$root\other.keep",'unrelated')
    [IO.File]::WriteAllBytes("$resources\$notice",[byte[]](0,1,13,255))
    [IO.File]::WriteAllText("$resources\installation.json",'old receipt')
    $original = (Get-FileHash -LiteralPath "$resources\$notice").Hash
    Snapshot $backup $root
    if (-not [IO.File]::Exists("$backup\resources.zip") -or [IO.Directory]::Exists("$backup\files\.velo-rust")) {
        throw 'Expected a single resource archive for the old installation.'
    }

    [void][IO.Directory]::CreateDirectory($Payload)
    foreach ($name in 'velo-slint.exe','uninstall.exe','licenses.zip') { [IO.File]::WriteAllText("$Payload\$name",$name) }
    $exeHash = (Get-FileHash -LiteralPath "$Payload\velo-slint.exe").Hash
    @{ ProductIdentity=$true; InternalValidationOnly=$true; RedistributionCleared=$false; Renderer='software'
       ExecutableSHA256=$exeHash } | ConvertTo-Json | Set-Content -LiteralPath "$Payload\package.json" -Encoding UTF8
    $sums = foreach ($name in 'velo-slint.exe','licenses.zip','package.json') {
        '{0}  {1}' -f (Get-FileHash -LiteralPath "$Payload\$name").Hash,$name
    }
    $sums | Set-Content -LiteralPath "$Payload\SHA256SUMS.txt" -Encoding UTF8
    $verified = Validate-Payload
    Install-ProgramFiles $verified 'synthetic'
    if (-not [IO.File]::Exists("$resources\licenses.zip") -or [IO.Directory]::Exists("$resources\licenses")) {
        throw 'Failed to replace the old license tree.'
    }
    $current = Join-Path $fixture 'current'
    Snapshot $current $root
    [IO.File]::WriteAllText("$Payload\licenses.zip",'changed after validation')
    Expect-Failure { Install-ProgramFiles $verified 'synthetic' } '*copy failed verification*'
    Restore-Program $current $root (Verify-Snapshot $current)
    if ([IO.File]::ReadAllText("$resources\licenses.zip") -ne 'licenses.zip') { throw 'ZIP rollback failed.' }
    Expect-Failure { Validate-Payload } '*checksum mismatch*'

    $metadata = "$backup\snapshot.json"
    $manifest = [IO.File]::ReadAllBytes($metadata)
    $state = Verify-Snapshot $backup
    $state.Resources[0].SHA256 = '0' * 64
    Write-DurableJson $metadata $state
    Expect-Failure { Verify-Snapshot $backup } '*resource checksum mismatch*'
    $state.Resources[0].Path = '..\outside'
    Write-DurableJson $metadata $state
    Expect-Failure { Verify-Snapshot $backup } '*unsupported directory name*'
    [IO.File]::WriteAllBytes($metadata,$manifest)
    Restore-Program $backup $root (Verify-Snapshot $backup)
    if ((Get-FileHash -LiteralPath "$resources\$notice").Hash -ne $original -or
        [IO.File]::ReadAllText("$root\velo-launcher.exe") -ne 'original' -or
        [IO.File]::ReadAllText("$root\other.keep") -ne 'unrelated') { throw 'Loose resource rollback failed.' }

    # Existing schema-1 journals still point to ordinary files.
    $legacy = Join-Path $fixture 'legacy'
    $relative = '.velo-rust\licenses\old.txt'
    [void][IO.Directory]::CreateDirectory("$legacy\files\.velo-rust\licenses")
    [IO.File]::Copy("$resources\$notice","$legacy\files\$relative")
    Write-DurableJson "$legacy\snapshot.json" @{
        Schema=1; Files=@(@{Path=$relative;SHA256=$original})
        Shortcuts=@(@{Index=0;Exists=$false},@{Index=1;Exists=$false})
    }
    Restore-Program $legacy $root (Verify-Snapshot $legacy)
    if ((Get-FileHash -LiteralPath "$root\$relative").Hash -ne $original) { throw 'Legacy recovery failed.' }
    Write-Output 'Installer file tests passed, including both snapshot schemas and corruption handling.'
} finally {
    if ([IO.Path]::GetDirectoryName($fixture) -ne $temp.TrimEnd('\') -or
        [IO.Path]::GetFileName($fixture) -notmatch '^velo-install-files-[0-9a-f]{32}$') { throw 'Invalid fixture path.' }
    Remove-Item -LiteralPath $fixture -Recurse -Force
}
