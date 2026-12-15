#Requires -Version 5.1
# Embedded in the elevated NSIS installer/uninstaller. Never used by a resident process.
[CmdletBinding()]
param(
    [ValidateSet('Install','Rollback','Uninstall','CheckDirectory')][string]$Action = 'Install',
    [Parameter(Mandatory)][string]$InstallDirectory,
    [string]$Payload,
    [string]$DirectoryCheckResult
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2
$legacyRegistration = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\HBLADEHVelo'
$registration = $legacyRegistration
$installID = ''
$installerState = 'SOFTWARE\HBLADEHVeloInstaller'
$programResources = @('velo-launcher.exe','uninstall.exe','.velo-rust')
$trustedOwners = @('S-1-5-18','S-1-5-32-544','S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464')
$checkedVolumes = @{}
$archive = $null
$diagnosticsReady = $false
$machine = $null
$transaction = $null
$recovering = $false
$installMutex = $null
$installLockHeld = $false
$code = 30
function Stop-Operation([int]$Code, [string]$Message, [string]$DirectoryIssue) {
    $failure = [InvalidOperationException]::new($Message)
    $failure.Data['VeloExitCode'] = $Code
    if ($DirectoryIssue) { $failure.Data['DirectoryIssue'] = $DirectoryIssue }
    throw $failure
}
function Resolve-InstallDirectory([string]$Path) {
    $path = $Path.Replace('/','\').TrimEnd('\')
    if ($path -notmatch '^[A-Za-z]:\\[^\\].*$') {
        Stop-Operation 34 'Choose a directory on a local drive.'
    }
    Assert-RelativePath $path.Substring(3)
    return [IO.Path]::GetFullPath($path)
}
function Assert-RelativePath([string]$Path) {
    if ($Path -match '[<>:"|?*/\x00-\x1f]') { Stop-Operation 34 'Invalid relative path.' }
    foreach ($component in $Path.Split([char]'\')) {
        if (-not $component -or $component -match '[. ]$' -or
            $component -match '^(CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|(COM|LPT)[1-9\u00b9\u00b2\u00b3])(\.|$)' -or
            $component -in '.velo-rust','.velo-rollback') {
            Stop-Operation 34 'The install path contains an unsupported directory name.'
        }
    }
}
function Assert-Protected([string]$Path, [switch]$Ancestor, [switch]$VolumeRoot) {
    try { $acl = Get-Acl -LiteralPath $Path }
    catch { Stop-Operation 35 ("Could not read the installation path permissions. " + $_.Exception.Message) }
    if ($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -notin $trustedOwners) {
        Stop-Operation 35 'The installation path must be owned by Administrators, SYSTEM or TrustedInstaller.' 'owner'
    }
    # A writable leaf can alter the recovery journal. An ancestor must also
    # prevent other users from deleting or redirecting the protected child.
    $rights = [Security.AccessControl.FileSystemRights]'DeleteSubdirectoriesAndFiles,ChangePermissions,TakeOwnership'
    if (-not $VolumeRoot) { $rights = $rights -bor [Security.AccessControl.FileSystemRights]'Delete,WriteAttributes,WriteExtendedAttributes' }
    if (-not $Ancestor) { $rights = $rights -bor [Security.AccessControl.FileSystemRights]::Write }
    $genericWriteOrAll = 0x50000000
    foreach ($rule in $acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])) {
        $sid = $rule.IdentityReference.Value
        if ($rule.AccessControlType -ne 'Allow' -or $sid -in $trustedOwners) { continue }
        # Files created below an existing leaf must be protected, too. A
        # CREATOR OWNER entry becomes the privileged creator's own ACE.
        if (($rule.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly) -and
            ($Ancestor -or $sid -eq 'S-1-3-0')) { continue }
        if ([int]$rule.FileSystemRights -band ([int]$rights -bor $genericWriteOrAll)) {
            Stop-Operation 35 'The installation path allows non-administrators to modify or replace protected resources.' 'permissions'
        }
    }
}
function Assert-LocalVolume([string]$Directory) {
    $drive = [IO.Path]::GetPathRoot($Directory)
    if (-not $checkedVolumes.ContainsKey($drive)) {
        # Win32_Volume identifies mounted volumes and excludes SUBST aliases.
        $letter = $drive.TrimEnd('\')
        $volume = Get-CimInstance -ClassName Win32_Volume -Filter "DriveLetter = '$letter'"
        if (-not $volume -or $volume.DriveType -ne 3 -or $volume.FileSystem -notin 'NTFS','ReFS') {
            Stop-Operation 34 'Choose an NTFS or ReFS directory on a local fixed drive.'
        }
        $checkedVolumes[$drive] = $true
    }
}
function Assert-InstallDirectory([string]$Directory, [switch]$Create, [switch]$CheckOnly) {
    Assert-LocalVolume $Directory
    $drive = [IO.Path]::GetPathRoot($Directory)
    $chain = [Collections.Generic.List[string]]::new()
    for ($path = $Directory; $path; $path = [IO.Path]::GetDirectoryName($path)) {
        $chain.Insert(0,$path)
    }
    foreach ($path in $chain) {
        try {
            if ($CheckOnly) {
                # A missing suffix can be created during installation. Check
                # attributes first so dangling directory links are still seen.
                try { $attributes = [IO.File]::GetAttributes($path) }
                catch [IO.FileNotFoundException], [IO.DirectoryNotFoundException] {
                    if ($path -ne $drive) { return }
                    throw
                }
                if ($attributes -band [IO.FileAttributes]::ReparsePoint) {
                    Stop-Operation 35 'Directory links and other reparse points are not supported by the machine installer.' 'link'
                }
            }
            if ($Create -and -not (Test-Path -LiteralPath $path)) {
                # Set the ACL at creation so the directory never inherits a
                # writable ACL from the volume.
                $security = [Security.AccessControl.DirectorySecurity]::new()
                $security.SetSecurityDescriptorSddlForm('O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)')
                try { [IO.Directory]::CreateDirectory($path,$security) | Out-Null }
                catch { Stop-Operation 35 ("Could not create the protected installation directory. " + $_.Exception.Message) }
            }
            if (-not (Test-Path -LiteralPath $path -PathType Container)) {
                Stop-Operation 35 'The installation path is missing, inaccessible or already occupied by a file.'
            }
            Assert-Ordinary $path
            if ($path -ne $drive) {
                # Use the actual name for comparisons between installation paths.
                $entries = [IO.Directory]::GetFileSystemEntries([IO.Path]::GetDirectoryName($path),[IO.Path]::GetFileName($path))
                if ($entries.Count -ne 1 -or $entries[0] -ne $path) {
                    Stop-Operation 34 'Use the full directory name instead of its short alias.'
                }
            }
            Assert-Protected $path -Ancestor:($path -ne $Directory) -VolumeRoot:($path -eq $drive)
        } catch {
            if ($CheckOnly) { $_.Exception.Data['DirectoryComponent'] = $path }
            throw
        }
    }
}
function Assert-Ordinary([string]$Path) {
    $next = [IO.Path]::GetFullPath($Path)
    while ($next) {
        # A destination may not exist yet. Still inspect all its ancestors,
        # including dangling reparse points, without invoking a provider per level.
        try { $attributes = [IO.File]::GetAttributes($next) }
        catch [IO.FileNotFoundException], [IO.DirectoryNotFoundException] { $attributes = 0 }
        if ($attributes -band [IO.FileAttributes]::ReparsePoint) {
            Stop-Operation 35 'Directory links and other reparse points are not supported by the machine installer.'
        }
        $next = [IO.Path]::GetDirectoryName($next)
    }
}
function Write-DurableJson([string]$Path, $Value) {
    $temporary = $Path + '.' + [guid]::NewGuid().ToString('N') + '.tmp'
    $bytes = [Text.UTF8Encoding]::new($false).GetBytes(($Value | ConvertTo-Json -Depth 12))
    $stream = [IO.File]::Open($temporary, 'CreateNew', 'Write', 'None')
    try { $stream.Write($bytes,0,$bytes.Length); $stream.Flush($true) } finally { $stream.Dispose() }
    # Windows PowerShell 5.1 binds $null string arguments as empty strings.
    # NullString is required for Replace's optional backup file name.
    if (Test-Path -LiteralPath $Path) { [IO.File]::Replace($temporary,$Path,[System.Management.Automation.Language.NullString]::Value) } else { [IO.File]::Move($temporary,$Path) }
}
function Get-StreamSHA256([IO.Stream]$Stream) {
    $hasher = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($hasher.ComputeHash($Stream)).Replace('-','') }
    finally { $hasher.Dispose() }
}
function Write-DurableFile([IO.Stream]$Source,[string]$Destination,[string]$Expected) {
    Assert-Ordinary $Destination
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Destination))
    $outputFile = [IO.File]::Open($Destination,'Create','Write','None')
    try { $Source.CopyTo($outputFile); $outputFile.Flush($true) } finally { $outputFile.Dispose() }
    $saved = [IO.File]::OpenRead($Destination)
    try {
        if ((Get-StreamSHA256 $saved) -ne $Expected) { throw 'A durable program copy failed verification.' }
    } finally { $saved.Dispose() }
}
function Copy-Durable([string]$Source,[string]$Destination,[string]$Expected,[switch]$PassThru) {
    Assert-Ordinary $Source
    $inputFile = [IO.File]::Open($Source,'Open','Read','Read')
    try {
        if (-not $Expected) {
            $Expected = Get-StreamSHA256 $inputFile
            $inputFile.Position = 0
        }
        Write-DurableFile $inputFile $Destination $Expected
        if ($PassThru) { return $Expected }
    } finally { $inputFile.Dispose() }
}
function Relative-Files([string]$Directory,[switch]$ProtectedTree) {
    Assert-Ordinary $Directory
    if ($ProtectedTree) { Assert-Protected $Directory }
    foreach ($item in [IO.DirectoryInfo]::new($Directory).EnumerateFileSystemInfos()) {
        if ($item -is [IO.DirectoryInfo]) { Relative-Files $item.FullName -ProtectedTree:$ProtectedTree }
        else { Assert-Ordinary $item.FullName; $item.FullName }
    }
}
function Remove-Owned([string]$Path,[switch]$ProtectedTree) {
    # Only three fixed program resources or a checked transaction directory.
    Assert-Ordinary $Path
    if (Test-Path -LiteralPath $Path) {
        if ([IO.Directory]::Exists($Path)) {
            foreach ($file in @(Relative-Files $Path -ProtectedTree:$ProtectedTree)) { [IO.File]::Delete($file) }
            foreach ($directory in @(Get-ChildItem -LiteralPath $Path -Directory -Recurse -Force | Sort-Object { $_.FullName.Length } -Descending)) { [IO.Directory]::Delete($directory.FullName) }
            [IO.Directory]::Delete($Path)
        } else { [IO.File]::Delete($Path) }
    }
}
function Test-TransactionSnapshotLayout([string]$Directory,[switch]$Nested) {
    Assert-Ordinary $Directory
    Assert-Protected $Directory
    foreach ($item in Get-ChildItem -LiteralPath $Directory -Force) {
        if ($item.PSIsContainer) {
            switch ($item.Name) {
                'files' {
                    Assert-Ordinary $item.FullName
                    Assert-Protected $item.FullName
                    foreach ($resource in Get-ChildItem -LiteralPath $item.FullName -Force) {
                        if ($resource.Name -notin $programResources -or
                            $resource.PSIsContainer -ne ($resource.Name -eq '.velo-rust')) { return $false }
                    }
                }
                'related' {
                    if ($Nested -or -not (Test-TransactionSnapshotLayout $item.FullName -Nested)) { return $false }
                }
                default { return $false }
            }
        } elseif ($item.Name -notmatch '^(snapshot\.json(\.[0-9a-f]{32}\.tmp)?|shortcut-[01]\.lnk|resources\.zip)$') {
            return $false
        }
    }
    return $true
}
function Remove-CompletedSnapshots([string]$Archive) {
    # The installer mutex covers cleanup and the entire lifetime of a journal.
    # Any pending journal must be recovered before freeing these snapshots.
    try {
        if (-not (Test-Path -LiteralPath $Archive -PathType Container)) { return }
        Assert-Ordinary $Archive
        Assert-Protected $Archive
        $entries = @(Get-ChildItem -LiteralPath $Archive -Force)
        if ($entries | Where-Object Name -eq 'pending.json') { return }
        foreach ($entry in $entries) {
            if (-not $entry.PSIsContainer -or $entry.Name -cnotmatch '^(go-)?[0-9a-f]{32}$' -or
                $entry.Parent.FullName -ne $Archive) { continue }
            try {
                # A partially written or previously pruned snapshot can still
                # contain only the files owned by this transaction.
                if (Test-TransactionSnapshotLayout $entry.FullName) {
                    Remove-Owned $entry.FullName -ProtectedTree
                }
            } catch { Write-Warning 'Could not clean a Velo transaction snapshot. The installer will retry next time.' }
        }
    } catch { Write-Warning 'Could not inspect the Velo installation archive for cleanup.' }
}
function Registry-State([string]$KeyPath = $registration) {
    $key = $machine.OpenSubKey($KeyPath)
    if (-not $key) { return [pscustomobject]@{ Exists=$false; Values=@() } }
    try {
        if ($key.GetSubKeyNames().Count) { throw 'Unrecognized uninstall registry subkeys must be preserved.' }
        $values = @(foreach ($name in $key.GetValueNames()) {
            $kind = $key.GetValueKind($name).ToString()
            if ($kind -notin 'String','ExpandString','DWord','QWord','MultiString','Binary','None') { throw 'Unsupported uninstall registry value type.' }
            [ordered]@{ Name=$name; Kind=$kind; Value=$key.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) }
        })
        return [pscustomobject]@{ Exists=$true; Values=$values }
    } finally { $key.Dispose() }
}
function Registered-Directory($State) {
    if (-not $State.Exists) { return }
    $uninstall = @($State.Values | Where-Object Name -eq 'UninstallString')
    $uninstallMatch = if ($uninstall.Count -eq 1) { [regex]::Match($uninstall[0].Value,'^"([^"]+\\uninstall\.exe)"$','IgnoreCase') }
    if (-not $uninstallMatch -or -not $uninstallMatch.Success) {
        Stop-Operation 37 'The existing Velo uninstall registration is invalid.'
    }
    $directory = Resolve-InstallDirectory ([IO.Path]::GetDirectoryName($uninstallMatch.Groups[1].Value))
    $location = @($State.Values | Where-Object Name -eq 'InstallLocation')
    if ($location.Count -and (Resolve-InstallDirectory $location[0].Value) -ne $directory) {
        Stop-Operation 37 'The registered Velo installation and uninstaller locations disagree.'
    }
    return $directory
}
function Get-InstallID([string]$Directory) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes($Directory.ToUpperInvariant())
        return [BitConverter]::ToString($sha.ComputeHash($bytes),0,16).Replace('-','').ToLowerInvariant()
    } finally { $sha.Dispose() }
}
function Select-InstallRegistration([string]$Directory) {
    $id = Get-InstallID $Directory
    $scopedKey = "$legacyRegistration-$id"
    $state = Registry-State $scopedKey
    if ($state.Exists) {
        if ((Registered-Directory $state) -ne $Directory) {
            Stop-Operation 37 'The per-directory Velo registration refers to a different directory.'
        }
        return $id
    }
    try {
        $legacy = Registry-State $legacyRegistration
        if (-not $legacy.Exists) { return '' }
        $legacyDirectory = Registered-Directory $legacy
    }
    catch { return $id }
    if ($legacyDirectory -eq $Directory) { return '' }
    return $id
}
function Restore-Registry($State) {
    $machine.DeleteSubKeyTree($registration,$false)
    if ($State.Exists) {
        $key = $machine.CreateSubKey($registration)
        try {
            foreach ($value in $State.Values) {
                $data = $value.Value
                switch ($value.Kind) {
                    DWord { $data = [int]$data }
                    QWord { $data = [long]$data }
                    MultiString { $data = [string[]]$data }
                    Binary { $data = [byte[]]$data }
                    None { $data = [byte[]]$data }
                    default { $data = [string]$data }
                }
                $key.SetValue($value.Name,$data,[Microsoft.Win32.RegistryValueKind]::$($value.Kind))
            }
            $key.Flush()
        } finally { $key.Dispose() }
    }
}
function Shortcut-Paths {
    $name = if ($installID) { "Velo ($installID).lnk" } else { 'Velo.lnk' }
    @((Join-Path ([Environment]::GetFolderPath('CommonPrograms')) $name),
      (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) $name))
}
function Write-ProgramShortcuts([string]$Executable, [string]$Directory) {
    # WScript.Shell rejects paths outside some systems' active code page.
    # Use the Shell Link Unicode interface for the target and working directory.
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

namespace VeloInstaller
{
    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    internal class ShellLinkObject {}

    [ComImport, Guid("000214F9-0000-0000-C000-000000000046")]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IShellLinkW
    {
        // Keep the native vtable order. Only the setters below are called.
        void GetPath();
        void GetIDList();
        void SetIDList();
        void GetDescription();
        void SetDescription();
        void GetWorkingDirectory();
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string directory);
        void GetArguments();
        void SetArguments();
        void GetHotkey();
        void SetHotkey();
        void GetShowCmd();
        void SetShowCmd();
        void GetIconLocation();
        void SetIconLocation();
        void SetRelativePath();
        void Resolve();
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string executable);
    }

    public static class Shortcut
    {
        public static void Save(string file, string executable, string directory)
        {
            var link = new ShellLinkObject();
            try
            {
                var shellLink = (IShellLinkW)link;
                shellLink.SetPath(executable);
                shellLink.SetWorkingDirectory(directory);
                ((IPersistFile)link).Save(file, true);
            }
            finally
            {
                Marshal.FinalReleaseComObject(link);
            }
        }
    }
}
'@
    foreach ($path in Shortcut-Paths) {
        [VeloInstaller.Shortcut]::Save($path, $Executable, $Directory)
    }
}
function Assert-Stopped([string]$Directory) {
    $exe = Join-Path $Directory 'velo-launcher.exe'
    if (Test-Path -LiteralPath $exe) {
        Assert-Ordinary $exe
        try {
            $handle = [IO.File]::Open($exe,'Open','ReadWrite','None')
            $handle.Dispose()
        } catch [IO.IOException] {
            if (($_.Exception.GetBaseException().HResult -band 0xffff) -in 32,33) {
                Stop-Operation 36 'The Velo program file is in use.'
            }
            throw
        }
    }
}
function Assert-Vacant([string]$Directory) {
    foreach ($name in $programResources) {
        if (Test-Path -LiteralPath (Join-Path $Directory $name)) {
            Stop-Operation 39 'The target directory already contains program files that cannot be replaced.'
        }
    }
}
function Assert-ProgramResources([string]$Directory) {
    foreach ($name in $programResources) {
        $path = Join-Path $Directory $name
        if (-not (Test-Path -LiteralPath $path)) { continue }
        Assert-Ordinary $path
        if ([IO.Directory]::Exists($path) -ne ($name -eq '.velo-rust')) {
            Stop-Operation 39 'The installation path contains an unexpected program resource.'
        }
        Assert-Protected $path
    }
}
function Related-Directory([string]$Target,[string]$Other) {
    if (-not $Other -or $Other -eq $Target) { return }
    if ($Target.StartsWith($Other+'\',[StringComparison]::OrdinalIgnoreCase) -or
        $Other.StartsWith($Target+'\',[StringComparison]::OrdinalIgnoreCase)) {
        Stop-Operation 39 'The two installation directories cannot be nested.'
    }
    return $Other
}
function Write-ResourceSnapshot([string]$Directory,[string]$Resources) {
    # Old releases have hundreds of small license files. Make one durable
    # write and verify every entry before publishing the pending journal.
    Add-Type -AssemblyName System.IO.Compression
    $stream = [IO.File]::Open([IO.Path]::Combine($Directory,'resources.zip'),'CreateNew','Write','None')
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream,'Create',$true)
        try {
            foreach ($file in Relative-Files $Resources) {
                $name = $file.Substring($Resources.Length+1)
                Assert-RelativePath $name
                $entry = $zip.CreateEntry($name.Replace('\','/'),[IO.Compression.CompressionLevel]::NoCompression)
                $source = [IO.File]::OpenRead($file)
                try {
                    $hash = Get-StreamSHA256 $source
                    $source.Position = 0
                    $dest = $entry.Open()
                    try { $source.CopyTo($dest) } finally { $dest.Dispose() }
                } finally { $source.Dispose() }
                [ordered]@{ Path=$name; SHA256=$hash }
            }
        } finally { $zip.Dispose() }
        $stream.Flush($true)
    } finally { $stream.Dispose() }
}
function Read-ResourceSnapshot([string]$Directory,$State,[string]$RestoreTo) {
    $path = [IO.Path]::Combine($Directory,'resources.zip')
    Assert-SnapshotFile $path $Directory
    Add-Type -AssemblyName System.IO.Compression
    $stream = [IO.File]::OpenRead($path)
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream,'Read')
        try {
            if ($zip.Entries.Count -ne $State.Resources.Count) { throw 'Incomplete rollback resource list.' }
            $seen = @{}
            for ($i = 0; $i -lt $zip.Entries.Count; $i++) {
                $item = $State.Resources[$i]
                $name = [string]$item.Path
                Assert-RelativePath $name
                # Restore only validated manifest paths, never ZIP-supplied paths.
                $entry = $zip.Entries[$i]
                if ($seen.ContainsKey($name) -or $entry.FullName -cne $name.Replace('\','/')) { throw 'Invalid rollback resource path.' }
                $seen[$name] = $true
                $source = $entry.Open()
                try {
                    if ($RestoreTo) {
                        Write-DurableFile $source ([IO.Path]::Combine($RestoreTo,$name)) $item.SHA256
                    } elseif ((Get-StreamSHA256 $source) -ne $item.SHA256) {
                        throw 'Rollback resource checksum mismatch.'
                    }
                } finally { $source.Dispose() }
            }
        } finally { $zip.Dispose() }
    } finally { $stream.Dispose() }
}
function Snapshot([string]$Directory, [string]$ProgramDirectory) {
    Assert-ProgramResources $ProgramDirectory
    [IO.Directory]::CreateDirectory($Directory) | Out-Null
    $state = [ordered]@{ Schema=1; ProgramDirectory=$ProgramDirectory; Files=@() }
    foreach ($name in $programResources) {
        $path = Join-Path $ProgramDirectory $name
        if ([IO.File]::Exists($path)) {
            $hash = Copy-Durable $path (Join-Path $Directory ('files\'+$name)) -PassThru
            $state.Files += [ordered]@{ Path=$name; SHA256=$hash }
        } elseif ([IO.Directory]::Exists($path)) {
            # Old installers must refuse a snapshot they cannot restore fully.
            $state.Schema = 2
            $state.Resources = @(Write-ResourceSnapshot $Directory $path)
        }
    }
    $shortcuts = @(); $i = 0
    foreach ($path in Shortcut-Paths) {
        $exists = Test-Path -LiteralPath $path
        $hash = if ($exists) { Copy-Durable $path (Join-Path $Directory ('shortcut-'+$i+'.lnk')) -PassThru }
        $shortcuts += [ordered]@{ Index=$i; Exists=[bool]$exists; SHA256=$hash }; $i++
    }
    $state.Registry = Registry-State
    $state.Shortcuts = $shortcuts
    Write-DurableJson (Join-Path $Directory 'snapshot.json') $state
    Verify-Snapshot $Directory | Out-Null
}
function Verify-Snapshot([string]$Directory) {
    Assert-Ordinary $Directory
    Assert-Protected $Directory
    $metadata = Join-Path $Directory 'snapshot.json'
    Assert-Ordinary $metadata
    Assert-Protected $metadata
    $state = Get-Content -LiteralPath $metadata -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($state.Schema -notin 1,2) { throw 'Unsupported rollback snapshot.' }
    if ($state.Schema -eq 2) { Read-ResourceSnapshot $Directory $state }
    $seen = @{}
    foreach ($entry in $state.Files) {
        $name = [string]$entry.Path
        if ($state.Schema -eq 1 -and $name.StartsWith('.velo-rust\',[StringComparison]::OrdinalIgnoreCase)) {
            Assert-RelativePath $name.Substring('.velo-rust\'.Length)
        } elseif ($name -notin 'velo-launcher.exe','uninstall.exe') { throw 'Unsafe rollback file list.' }
        if ($seen.ContainsKey($name)) { throw 'Duplicate rollback file.' }
        $seen[$name] = $true
        $path = Join-Path $Directory ('files\'+$name)
        Assert-SnapshotFile $path $Directory
        if ((Get-FileHash -LiteralPath $path).Hash -ne $entry.SHA256) { throw 'Rollback program checksum mismatch.' }
    }
    if (@($state.Shortcuts).Count -ne 2) { throw 'Rollback shortcut snapshot incomplete.' }
    foreach ($item in $state.Shortcuts) {
        if ($item.Index -notin 0,1) { throw 'Unsafe shortcut snapshot.' }
        if ($item.Exists) {
            $path = Join-Path $Directory ('shortcut-'+$item.Index+'.lnk')
            Assert-SnapshotFile $path $Directory
            if ((Get-FileHash -LiteralPath $path).Hash -ne $item.SHA256) { throw 'Rollback shortcut checksum mismatch.' }
        }
    }
    return $state
}
function Assert-SnapshotFile([string]$Path,[string]$SnapshotDirectory) {
    Assert-Ordinary $Path
    $prefix = $SnapshotDirectory+'\'
    for ($item = [IO.Path]::GetFullPath($Path); $item.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase);
        $item = [IO.Path]::GetDirectoryName($item)) {
        Assert-Protected $item
    }
    if ($item -ne $SnapshotDirectory) { throw 'Rollback file was outside the snapshot directory.' }
}
function Snapshot-ProgramDirectory($State,[string]$Fallback) {
    # Snapshots written by older installers always refer to the same directory.
    if (-not $State.PSObject.Properties['ProgramDirectory']) { return $Fallback }
    return Resolve-InstallDirectory $State.ProgramDirectory
}
function Remove-Program([string]$Directory) {
    Assert-ProgramResources $Directory
    foreach ($name in $programResources) { Remove-Owned (Join-Path $Directory $name) }
}
function Restore-Program([string]$Directory,[string]$ProgramDirectory,$State) {
    Remove-Program $ProgramDirectory
    foreach ($entry in $State.Files) {
        Copy-Durable (Join-Path $Directory ('files\'+$entry.Path)) (Join-Path $ProgramDirectory $entry.Path) -Expected $entry.SHA256
    }
    if ($State.Schema -eq 2) {
        Read-ResourceSnapshot $Directory $State -RestoreTo (Join-Path $ProgramDirectory '.velo-rust')
    }
}
function Restore-RegistrationAndShortcuts($State,[string]$Directory) {
    $paths = @(Shortcut-Paths)
    foreach ($item in $State.Shortcuts) {
        if ($item.Exists) { Copy-Durable (Join-Path $Directory ('shortcut-'+$item.Index+'.lnk')) $paths[$item.Index] -Expected $item.SHA256 }
        elseif (Test-Path -LiteralPath $paths[$item.Index]) { [IO.File]::Delete($paths[$item.Index]) }
    }
    Restore-Registry $State.Registry
}
function Preserve-GoSnapshot {
    $original = Join-Path $archive 'original-go'
    if (Test-Path -LiteralPath $original) {
        $existing = Verify-Snapshot $original
        if ((Snapshot-ProgramDirectory $existing $root) -ne $root) {
            Stop-Operation 39 'The destination already contains a different Go rollback archive.'
        }
        return
    }
    $staging = Join-Path $archive ('go-'+[guid]::NewGuid().ToString('N'))
    Snapshot $staging $root
    [IO.Directory]::Move($staging,$original)
}
function Set-PendingDirectory([string]$Directory) {
    $key = $machine.CreateSubKey($installerState)
    try {
        $key.SetValue('PendingDirectory',$Directory,[Microsoft.Win32.RegistryValueKind]::String)
        $key.Flush()
    } finally { $key.Dispose() }
}
function Begin-Transaction([string]$Other) {
    $id = [guid]::NewGuid().ToString('N')
    $backup = Join-Path $archive $id
    Snapshot $backup $root
    if ($Other) { Snapshot (Join-Path $backup 'related') $Other }
    $pending = [pscustomobject][ordered]@{ Schema=1; Transaction=$id; RelatedDirectory=$Other; InstallID=$installID }
    # A retry can select a different directory. Index the journal in HKLM
    # before making changes, so it is recovered even after a drive change.
    Set-PendingDirectory $root
    Write-DurableJson $journal $pending
    return $pending
}
function Restore-Transaction([string]$Directory,[string]$RecoveryArchive,$Pending) {
    if ($Pending.Schema -ne 1 -or $Pending.Transaction -notmatch '^[0-9a-f]{32}$') {
        throw 'Invalid pending install journal.'
    }
    # Journals predating per-directory registration used the legacy entry.
    $installID = if ($Pending.PSObject.Properties['InstallID']) { [string]$Pending.InstallID } else { '' }
    if ($installID -and $installID -cne (Get-InstallID $Directory)) {
        throw 'Install journal and registration identity disagree.'
    }
    $registration = if ($installID) { "$legacyRegistration-$installID" } else { $legacyRegistration }
    $backup = Join-Path $RecoveryArchive $Pending.Transaction
    $state = Verify-Snapshot $backup
    if ((Snapshot-ProgramDirectory $state $Directory) -ne $Directory) { throw 'Install journal and snapshot directories disagree.' }
    $other = $null
    if ($Pending.PSObject.Properties['RelatedDirectory'] -and $Pending.RelatedDirectory) {
        if ($installID) { throw 'A per-directory transaction cannot affect another install directory.' }
        $other = Related-Directory $Directory (Resolve-InstallDirectory $Pending.RelatedDirectory)
        if (-not $other) { throw 'Invalid related directory in the install journal.' }
        Assert-InstallDirectory $other
        Assert-Stopped $other
        $relatedBackup = Join-Path $backup 'related'
        $relatedState = Verify-Snapshot $relatedBackup
        if ((Snapshot-ProgramDirectory $relatedState $other) -ne $other) { throw 'Related snapshot directory disagrees with the journal.' }
    }
    Assert-Stopped $Directory
    Restore-Program $backup $Directory $state
    if ($other) { Restore-Program $relatedBackup $other $relatedState }
    Restore-RegistrationAndShortcuts $state $backup
}
function Recover-At([string]$Directory) {
    $recoveryArchive = Join-Path $Directory '.velo-rollback'
    $pendingFile = Join-Path $recoveryArchive 'pending.json'
    if (-not (Test-Path -LiteralPath $pendingFile)) { return }
    Assert-InstallDirectory $Directory
    Assert-Ordinary $pendingFile
    Assert-Protected $recoveryArchive
    Assert-Protected $pendingFile
    $pending = Get-Content -LiteralPath $pendingFile -Raw -Encoding UTF8 | ConvertFrom-Json
    Restore-Transaction $Directory $recoveryArchive $pending
    [IO.File]::Delete($pendingFile)
    Remove-CompletedSnapshots $recoveryArchive
}
function Assert-LegacyGo([string]$Directory) {
    $exe = Join-Path $Directory 'velo-launcher.exe'
    if (-not [IO.File]::Exists($exe) -or -not [IO.File]::Exists((Join-Path $Directory 'uninstall.exe')) -or
        (Test-Path -LiteralPath (Join-Path $Directory '.velo-rust'))) {
        Stop-Operation 37 'The registered installation does not contain a complete legacy Go program.'
    }
    # SHA-256 of the executable embedded in each official x64 release installer.
    $official = @(
        '9A1A898A1E3D70267481BCC68E3368F0B6594F68E8AE43B3F0DCDC06A9B329A6' # v0.9.11
        'F58A976138BDDB9AE4D481E5BF64B785808B1C42716B137BA31D73328143A137' # v0.9.10
        '310F34EAF0328AC324A42F2A2F98CCB669DB02D8282BB50791E5CBA652911BF9' # v0.9.9
        '71E8A010A503970C559AC659D5567E9E4F2B7C7B9BBC247F902159555C0FB1F0' # v0.9.8
        '80EE517A92BC3B930CB11AF08B0A3D0823E7CB7DA94FEC68B15C1B7541F94002' # v0.9.7
        '574E54C275C260D076609CE4A05B97C07BD472BCAF71DBC17278AB27ED4D69B6' # v0.9.6
        '9AC33E7649F5BBEB54CC6B417A0CA8753E68DF08BB664C9A3610C22857B2F422' # v0.9.5
        'FC079B0178C7742B26A932974B8E5F93B223C026144F6C8ECB68765E138794BA' # v0.9.4
        '6BCE224A91ED6377916646CAF39FB21E98AABCA8A779418F736F2191C135E3F8' # v0.9.3
        'A69EC978EF0FE78231633FEF5A84C94A90A2E842626C9B09728B00280FFFA47F' # v0.9.2
        'D8A2175618F206740E00950D076D898BB19E829026D78ED00737F6B33FE939FB' # v0.9.1
        '472285873FB6CFBAE9C6DB05C7F96987C19E8EFA76D2CCF1ED9BF72C49FFB2D7' # v0.9.0
        '645C7FB8CFF69AA7C84C2CAFD5EFB391653F38DB9CE459EAC99F7678DF9E41D6' # v0.8.0-beta.2
        '007BF16D5B98D1F71D03538E71EE9D030A9AD3307351171E7A29EC7BD0ABBB8E' # v0.8.0-beta.1
    )
    if ((Get-FileHash -LiteralPath $exe).Hash -notin $official) {
        Stop-Operation 37 'The registered Go executable does not match an official release.'
    }
}
function Validate-Payload {
    $list = @{}
    foreach ($line in Get-Content -LiteralPath (Join-Path $Payload 'SHA256SUMS.txt') -Encoding UTF8) {
        if ($line -notmatch '^([a-fA-F0-9]{64})  (.+)$') { throw 'Invalid product payload checksum list.' }
        $hash = $Matches[1]; $name = $Matches[2].Replace('/','\')
        Assert-RelativePath $name
        $file = [IO.Path]::GetFullPath((Join-Path $Payload $name))
        if (-not $file.StartsWith($Payload+'\',[StringComparison]::OrdinalIgnoreCase) -or $list.ContainsKey($name)) { throw 'Unsafe product payload path.' }
        Assert-Ordinary $file
        if ((Get-FileHash -LiteralPath $file).Hash -ne $hash) { throw 'Product payload checksum mismatch.' }
        $list[$name] = $hash
    }
    foreach ($file in Relative-Files $Payload) {
        $name = $file.Substring($Payload.Length+1)
        if ($name -notin 'SHA256SUMS.txt','uninstall.exe' -and -not $list.ContainsKey($name)) { throw 'Unlisted product payload file.' }
    }
    $package = Get-Content -LiteralPath (Join-Path $Payload 'package.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    if (-not $package.ProductIdentity) { throw 'Product identity is required.' }
    if ($package.InternalValidationOnly) {
        if ($package.RedistributionCleared) { throw 'Internal product metadata is inconsistent.' }
    } elseif (-not $package.RedistributionCleared -or -not $package.G4Passed -or
        -not $package.PublicReleaseApproved -or $package.ReleaseTag -notmatch '^v?\d+\.\d+\.\d+$' -or
        ($package.ReleaseTag -replace '^v', '') -ne $package.Version) {
        throw 'Product release metadata is not approved.'
    }
    if (-not $list['velo-slint.exe'] -or $list['velo-slint.exe'] -ne $package.ExecutableSHA256) { throw 'Product executable identity mismatch.' }
    return [pscustomobject]@{ Package=$package; Hashes=$list }
}
function Install-ProgramFiles($Validated,[string]$MigrationID) {
    $package = $Validated.Package
    $hashes = $Validated.Hashes
    Remove-Program $root
    Copy-Durable (Join-Path $Payload 'velo-slint.exe') (Join-Path $root 'velo-launcher.exe') -Expected $package.ExecutableSHA256
    Copy-Durable (Join-Path $Payload 'uninstall.exe') (Join-Path $root 'uninstall.exe')
    $resources = Join-Path $root '.velo-rust'
    # Only copy validated entries. Recheck the bytes on disk against their
    # original hashes, even if a temporary source changed after validation.
    foreach ($name in $hashes.Keys) {
        if ($name -notin 'velo-slint.exe','uninstall.exe','SHA256SUMS.txt') {
            Copy-Durable (Join-Path $Payload $name) (Join-Path $resources $name) -Expected $hashes[$name]
        }
    }
    Copy-Durable (Join-Path $Payload 'SHA256SUMS.txt') (Join-Path $resources 'SHA256SUMS.txt')
    Write-DurableJson (Join-Path $resources 'installation.json') ([ordered]@{ Schema=1; InstallID=$installID; MigrationID=$MigrationID; Renderer=$package.Renderer; ExecutableSHA256=$package.ExecutableSHA256 })
}
if ($Action -eq 'CheckDirectory') {
    try {
        Assert-InstallDirectory (Resolve-InstallDirectory $InstallDirectory) -CheckOnly
        exit 0
    } catch {
        $details = $_.Exception.Data
        if ($DirectoryCheckResult -and $details['DirectoryComponent']) {
            # The Unicode NSIS page reads this directly, without a console code page.
            $issue = if ($details['DirectoryIssue']) { $details['DirectoryIssue'] } else { 'path' }
            $encoding = [Text.UnicodeEncoding]::new($false,$false)
            [IO.File]::WriteAllText($DirectoryCheckResult, "$issue$([Environment]::NewLine)$($details['DirectoryComponent'])", $encoding)
        }
        if ($details['VeloExitCode']) { exit $details['VeloExitCode'] }
        exit 35
    }
}
try {
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) -or -not [Environment]::Is64BitProcess) { throw 'The machine installer requires an elevated x64 process.' }
    # The machine-wide recovery pointer also covers journals from older installers.
    $installMutex = [Threading.Mutex]::new($false,'Global\Velo.MachineInstaller')
    try { $installLockHeld = $installMutex.WaitOne(0) }
    catch [Threading.AbandonedMutexException] { $installLockHeld = $true }
    if (-not $installLockHeld) { Stop-Operation 33 'Another Velo installer or uninstaller is running; wait for it to finish.' }
    $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine,[Microsoft.Win32.RegistryView]::Registry64)
    $pendingKey = $machine.OpenSubKey($installerState)
    if ($pendingKey) {
        try { $pendingDirectory = $pendingKey.GetValue('PendingDirectory') }
        finally { $pendingKey.Dispose() }
        if ($pendingDirectory) {
            $recovering = $true
            $pendingDirectory = Resolve-InstallDirectory $pendingDirectory
            Assert-InstallDirectory $pendingDirectory
            Recover-At $pendingDirectory
            $machine.DeleteSubKey($installerState,$false)
            $recovering = $false
        }
    }
    $root = Resolve-InstallDirectory $InstallDirectory
    Assert-LocalVolume $root
    $archive = Join-Path $root '.velo-rollback'
    $journal = Join-Path $archive 'pending.json'
    $recovering = $true
    Recover-At $root
    $recovering = $false
    $installID = Select-InstallRegistration $root
    if ($installID) { $registration = "$legacyRegistration-$installID" }
    $state = Registry-State
    $registered = Registered-Directory $state
    if ($Action -ne 'Install' -and $registered -ne $root) {
        Stop-Operation 37 'No Velo system installation is registered for this directory.'
    }
    Assert-InstallDirectory $root -Create:($Action -eq 'Install')
    Assert-ProgramResources $root
    Assert-Stopped $root
    [IO.Directory]::CreateDirectory($archive) | Out-Null
    Assert-Ordinary $archive
    Assert-Protected $archive
    $diagnosticsReady = $true
    Remove-CompletedSnapshots $archive
    if ($Action -eq 'Install') {
        $Payload = [IO.Path]::GetFullPath($Payload).TrimEnd('\')
        try { $validated = Validate-Payload }
        catch { Stop-Operation 38 $_.Exception.Message }
        $package = $validated.Package
        $isGo = $false
        if ($registered) {
            $isGo = -not (Test-Path -LiteralPath (Join-Path $root '.velo-rust/installation.json') -PathType Leaf)
            # A failed reinstall can restore the Rust registration while
            # leaving the protected directory without program resources.
            $registeredRust = $state.Values | Where-Object { $_.Name -eq 'Runtime' -and $_.Kind -eq 'String' -and $_.Value -eq 'rust' }
            if ($isGo -and $registeredRust) {
                $isGo = [bool]($programResources | Where-Object { Test-Path -LiteralPath (Join-Path $root $_) } |
                    Select-Object -First 1)
            }
            if ($isGo) {
                Assert-LegacyGo $root
                Preserve-GoSnapshot
            }
        } else {
            Assert-Vacant $root
        }
        $transaction = Begin-Transaction
        $exe = Join-Path $root 'velo-launcher.exe'
        Install-ProgramFiles $validated $transaction.Transaction
        Write-ProgramShortcuts $exe $root
        $key = $machine.CreateSubKey($registration)
        try {
            $displayName = if ($package.InternalValidationOnly) { 'Velo (Rust candidate)' } else { 'Velo' }
            if ($installID) { $displayName += " ($root)" }
            foreach ($item in @{ Publisher='HBLADEH'; DisplayName=$displayName; DisplayVersion=$package.Version; DisplayIcon=$exe; InstallLocation=$root; Runtime='rust'; UninstallString=('"'+(Join-Path $root 'uninstall.exe')+'"'); QuietUninstallString=('"'+(Join-Path $root 'uninstall.exe')+'" /S') }.GetEnumerator()) { $key.SetValue($item.Key,$item.Value,[Microsoft.Win32.RegistryValueKind]::String) }
            $key.SetValue('NoModify',1,[Microsoft.Win32.RegistryValueKind]::DWord)
            $key.SetValue('NoRepair',1,[Microsoft.Win32.RegistryValueKind]::DWord)
            $key.Flush()
        } finally { $key.Dispose() }
        if ((Get-FileHash -LiteralPath $exe).Hash -ne $package.ExecutableSHA256) { throw 'Installed program verification failed.' }
    } elseif ($Action -eq 'Rollback') {
        if (-not (Test-Path -LiteralPath (Join-Path $root '.velo-rust/installation.json') -PathType Leaf)) {
            Stop-Operation 37 'Only an installed Rust product can be rolled back.'
        }
        $original = Join-Path $archive 'original-go'
        if (-not (Test-Path -LiteralPath (Join-Path $original 'snapshot.json') -PathType Leaf)) {
            Stop-Operation 40 'No original Go rollback snapshot is available.'
        }
        $saved = Verify-Snapshot $original
        $goDirectory = Snapshot-ProgramDirectory $saved $root
        $other = Related-Directory $root $goDirectory
        if ($other) {
            # Honor the archived location of a historical move only if it is
            # still vacant and has no installation of its own.
            if ($installID -or (Registry-State "$legacyRegistration-$(Get-InstallID $other)").Exists) {
                Stop-Operation 39 'The original Go location has a separate Velo registration.'
            }
            Assert-InstallDirectory $other -Create
            Assert-Vacant $other
            Remove-CompletedSnapshots (Join-Path $other '.velo-rollback')
        }
        $transaction = Begin-Transaction $other
        if ($other) { Remove-Program $root }
        Restore-Program $original $goDirectory $saved
        Restore-RegistrationAndShortcuts $saved $original
    } else {
        if (-not (Test-Path -LiteralPath (Join-Path $root '.velo-rust/installation.json') -PathType Leaf)) {
            Stop-Operation 37 'Uninstall refused: Rust installation receipt missing.'
        }
        $transaction = Begin-Transaction
        Remove-Program $root
        foreach ($path in Shortcut-Paths) { if (Test-Path -LiteralPath $path) { [IO.File]::Delete($path) } }
        $machine.DeleteSubKeyTree($registration,$false)
    }
    [IO.File]::Delete($journal)
    $transaction = $null
    $code = 0
    Remove-CompletedSnapshots $archive
    try {
        $machine.DeleteSubKey($installerState,$false)
        Write-DurableJson (Join-Path $archive 'last-result.json') ([ordered]@{ Schema=1; AtUtc=[datetime]::UtcNow.ToString('o'); Action=$Action; Passed=$true; UserDataModified=$false })
    } catch { Write-Warning $_.Exception.Message }
} catch {
    $message = $_.Exception.Message
    if ($_.Exception.Data.Contains('VeloExitCode')) { $code = $_.Exception.Data['VeloExitCode'] }
    if ($recovering) { $code = 32 }
    if ($transaction) {
        try {
            Restore-Transaction $root $archive $transaction
            [IO.File]::Delete($journal)
            $code = 31
        } catch {
            $message += ' Recovery failed: ' + $_.Exception.Message
            $code = 32
        }
        if ($code -eq 31) {
            Remove-CompletedSnapshots $archive
            try { $machine.DeleteSubKey($installerState,$false) }
            catch { Write-Warning $_.Exception.Message }
        }
    }
    # Local diagnostic only; caller exports selected fields, never user paths.
    try {
        if ($diagnosticsReady) {
            Write-DurableJson (Join-Path $archive 'last-error.json') ([ordered]@{ AtUtc=[datetime]::UtcNow.ToString('o'); Action=$Action; ExitCode=$code; Message=$message; RecoveryRequired=($code -eq 32) })
        }
    } catch { Write-Warning 'Could not write an installation diagnostic to the selected directory.' }
    Write-Error -Message $message -ErrorAction Continue
} finally {
    if ($machine) { $machine.Dispose() }
    if ($installMutex) {
        if ($installLockHeld) { $installMutex.ReleaseMutex() }
        $installMutex.Dispose()
    }
}
exit $code
