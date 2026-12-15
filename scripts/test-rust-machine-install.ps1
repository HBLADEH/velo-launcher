#Requires -Version 7.4
# Destructive machine-registration checks are restricted to the disposable RS14 VM.
# Each stage is invoked elevated by the unelevated guest coordinator. Real app/IME
# sessions run between stages with the user's normal filtered token.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Prepare','Switch','Rollback','Cleanup','Relocate')][string]$Stage,
    [Parameter(Mandatory)][string]$InputDirectory,
    [Parameter(Mandatory)][string]$EvidenceDirectory,
    [string]$AlternateDirectory
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version 2
if ($env:COMPUTERNAME -ne 'VELO-RS14-GUEST') { throw 'Machine installer acceptance is restricted to the disposable Velo RS14 guest.' }
$principal=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'An elevated guest token is required.' }
$InputDirectory=(Resolve-Path -LiteralPath $InputDirectory).Path
$EvidenceDirectory=[IO.Path]::GetFullPath($EvidenceDirectory)
if (-not $EvidenceDirectory.StartsWith($env:USERPROFILE+'\VeloRS14-Product\',[StringComparison]::OrdinalIgnoreCase)) { throw 'Use the task-only guest evidence directory.' }
New-Item -ItemType Directory -Path $EvidenceDirectory -Force | Out-Null
$manifest=Get-Content -LiteralPath (Join-Path $InputDirectory 'machine-test-input.json') -Raw | ConvertFrom-Json
foreach ($file in $manifest.Files) {
    if ($file.Name -notmatch '^[a-zA-Z0-9._-]+$' -or (Get-FileHash -LiteralPath (Join-Path $InputDirectory $file.Name)).Hash -ne $file.SHA256) { throw 'Machine acceptance input identity differs.' }
}
$root=Join-Path ${env:ProgramFiles} 'HBLADEH/Velo'
$exe=Join-Path $root 'velo-launcher.exe'
$registry='SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\HBLADEHVelo'
$cases=[Collections.Generic.List[object]]::new()
function Install-ID([string]$Directory) {
    $digest = [Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($Directory.ToUpperInvariant()))
    [Convert]::ToHexString($digest,0,16).ToLowerInvariant()
}
function Registration([string]$KeyPath=$registry) {
    $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine','Registry64')
    try {
        $key=$base.OpenSubKey($KeyPath)
        if(-not $key){return $null}
        try {@(foreach($name in ($key.GetValueNames()|Sort-Object)){[ordered]@{Name=$name;Kind=$key.GetValueKind($name).ToString();Value=$key.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)}})|ConvertTo-Json -Depth 6 -Compress}finally{$key.Dispose()}
    }finally{$base.Dispose()}
}
function Program-State([string]$Directory=$root,[string]$ID='') {
    $keyPath = if ($ID) { "$registry-$ID" } else { $registry }
    $link = if ($ID) { "Velo ($ID).lnk" } else { 'Velo.lnk' }
    $files=@(foreach($file in @((Join-Path $Directory 'velo-launcher.exe'),(Join-Path $Directory 'uninstall.exe'),
        (Join-Path $Directory '.velo-rust/installation.json'),
        (Join-Path ([Environment]::GetFolderPath('CommonPrograms')) $link),
        (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) $link))){
        if(Test-Path -LiteralPath $file){(Get-FileHash -LiteralPath $file).Hash}else{'absent'}
    })
    [ordered]@{Files=$files;Registration=(Registration $keyPath)}|ConvertTo-Json -Compress -Depth 5
}
function Invoke-Installer([string]$Name,[int]$Expected=0,[string]$Directory) {
    $arguments = if ($Directory) { "/S /D=$Directory" } else { '/S' }
    $p=Start-Process -FilePath (Join-Path $InputDirectory $Name) -ArgumentList $arguments -WindowStyle Hidden -PassThru
    try {
        # Each license copy is flushed and rehashed; a slow guest can need
        # several minutes for an upgrade plus an injected rollback.
        if(-not $p.WaitForExit(900000)){throw 'Machine installer timed out.'}
        $p.Refresh()
        if($null -eq $p.ExitCode -or $p.ExitCode -ne $Expected){throw "Machine installer result differs: $Name, observed $($p.ExitCode), expected $Expected."}
    }finally{$p.Dispose()}
}
function Invoke-Uninstaller([string]$Action,[bool]$Success,[string]$Directory=$root) {
    $result=Join-Path $Directory ('.velo-rollback/'+$(if($Success){'last-result.json'}else{'last-error.json'}))
    $before=$(if(Test-Path -LiteralPath $result){(Get-Item -LiteralPath $result).LastWriteTimeUtc}else{[datetime]::MinValue})
    $arguments='/S'+$(if($Action -eq 'Rollback'){' /ROLLBACK'}else{''})
    # A preflight rejection writes no journal. Run the uninstaller directly
    # for that case so its exit code is observable without the NSIS copy launcher.
    if(-not $Success){$arguments+=" _?=$Directory"}
    $p=Start-Process -FilePath (Join-Path $Directory 'uninstall.exe') -ArgumentList $arguments -WindowStyle Hidden -PassThru
    try {if(-not $p.WaitForExit(900000)){throw 'Uninstaller launcher timed out.'};$launcherExit=$p.ExitCode}finally{$p.Dispose()}
    if(-not $Success){
        if($launcherExit -ne 30){throw 'Expected the direct uninstaller to reject the locked program.'}
        return [ordered]@{DirectExitCode=$launcherExit;PreflightRejected=$true}
    }
    $deadline=[datetime]::UtcNow.AddSeconds(900)
    while([datetime]::UtcNow -lt $deadline){
        if((Test-Path -LiteralPath $result) -and (Get-Item -LiteralPath $result).LastWriteTimeUtc -gt $before){
            $actual=Get-Content -LiteralPath $result -Raw|ConvertFrom-Json
            if($actual.Action -eq $Action){
                if($Success -and -not $actual.Passed){throw 'Uninstaller did not report completed cleanup.'}
                return [ordered]@{LauncherExitCode=$launcherExit;OperationResult=$actual}
            }
        }
        Start-Sleep -Milliseconds 200
    }
    throw 'No fresh semantic uninstaller result; the launcher exit alone is insufficient.'
}
function Assert-Go {
    if((Get-FileHash -LiteralPath $exe).Hash -ne $manifest.GoExeSHA256){throw 'Official Go program identity changed.'}
}
function Assert-Rust([string]$Renderer,[string]$Directory=$root,[string]$ID='') {
    $resources = Join-Path $Directory '.velo-rust'
    if ((Test-Path -LiteralPath (Join-Path $resources 'licenses')) -or
        -not (Test-Path -LiteralPath (Join-Path $resources 'licenses.zip') -PathType Leaf)) {
        throw 'Expected one installed license archive without a loose license tree.'
    }
    $installation=Get-Content -LiteralPath (Join-Path $Directory '.velo-rust/installation.json') -Raw|ConvertFrom-Json
    if($installation.Renderer -ne $Renderer -or $installation.InstallID -ne $ID -or
        (Get-FileHash -LiteralPath (Join-Path $Directory 'velo-launcher.exe')).Hash -ne $manifest.ExecutableHashes.$Renderer){throw 'Installed Rust program identity differs.'}
    $base=[Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine','Registry64')
    $keyPath = if ($ID) { "$registry-$ID" } else { $registry }
    try{$key=$base.OpenSubKey($keyPath);try{if(-not $key -or $key.GetValue('Runtime') -ne 'rust' -or $key.GetValue('InstallLocation') -ne $Directory){throw 'Machine Rust registration differs.'}}finally{if($key){$key.Dispose()}}}finally{$base.Dispose()}
}
function Seed-ObsoleteSnapshot([string]$Directory) {
    $archive = Join-Path $Directory '.velo-rollback'
    $snapshot = Join-Path $archive ([guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($snapshot) | Out-Null
    [IO.File]::WriteAllText((Join-Path $snapshot 'snapshot.json'), '{"Schema":1,"Files":[],"Registry":{"Exists":false,"Values":[]},"Shortcuts":[{"Index":0,"Exists":false},{"Index":1,"Exists":false}]}')
    [IO.File]::WriteAllText((Join-Path $archive 'user-owned.keep'), 'This file is outside the transaction snapshots.')
}
function Assert-ArchiveCompacted([string]$Directory=$root) {
    $archive = Join-Path $Directory '.velo-rollback'
    if (Get-ChildItem -LiteralPath $archive -Directory -Force | Where-Object Name -Match '^(go-)?[0-9a-f]{32}$') {
        throw 'A temporary transaction snapshot was left after completion.'
    }
}
try {
    switch($Stage){
        Prepare {
            if((Registration) -or (Test-Path -LiteralPath $exe)){throw 'A fresh disposable guest machine installation is required.'}
            Invoke-Installer 'GoInstaller.exe'
            Assert-Go
            $original=Program-State
            $original|Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'original-go-state.json') -Encoding utf8NoBOM
            $installMutex=[Threading.Mutex]::new($false,'Global\Velo.MachineInstaller')
            $installMutexHeld=$false
            try {
                $installMutexHeld=$installMutex.WaitOne(0)
                if(-not $installMutexHeld){throw 'Another machine acceptance transaction is active.'}
                Invoke-Installer 'software-installer.exe' 33
                if((Program-State) -ne $original -or (Test-Path -LiteralPath (Join-Path $root '.velo-rollback'))){throw 'Concurrent installer changed program, registration, shortcuts or journal.'}
            } finally {if($installMutexHeld){$installMutex.ReleaseMutex()};$installMutex.Dispose()}
            $cases.Add(@{Name='concurrent-machine-installer-rejected-before-snapshot';Passed=$true})

            $unprotected = Join-Path $EvidenceDirectory ("unprotected-"+[guid]::NewGuid().ToString('N'))
            New-Item -ItemType Directory -Path $unprotected | Out-Null
            try {
                $acl = Get-Acl -LiteralPath $unprotected
                $acl.SetOwner([Security.Principal.WindowsIdentity]::GetCurrent().User)
                Set-Acl -LiteralPath $unprotected -AclObject $acl
                Invoke-Installer 'software-installer.exe' 35 $unprotected
                if ((Program-State) -ne $original -or (Get-ChildItem -LiteralPath $unprotected -Force)) {
                    throw 'An installer rejected for directory permissions changed machine state.'
                }
            } finally {
                if (-not (Get-ChildItem -LiteralPath $unprotected -Force | Select-Object -First 1)) {
                    [IO.Directory]::Delete($unprotected)
                }
            }
            $cases.Add(@{Name='unprotected-directory-returns-exit-35-before-change';Passed=$true})

            [IO.File]::WriteAllText((Join-Path $root 'user-owned.keep'),'Synthetic unknown file must survive takeover, rollback and Rust uninstall.')
            $locked=[IO.File]::Open($exe,'Open','Read','Read')
            try{Invoke-Installer 'software-installer.exe' 36}finally{$locked.Dispose()}
            if((Program-State) -ne $original){throw 'Locked Go takeover changed the original program or registration.'}
            $cases.Add(@{Name='locked-Go-takeover-rejected-before-change';Passed=$true})
            $originalExe=Join-Path $EvidenceDirectory 'original-go.exe'
            Copy-Item -LiteralPath $exe -Destination $originalExe
            try{
                [IO.File]::WriteAllText($exe,'Unsupported baseline must not be taken over.')
                $unsupported=Program-State
                Invoke-Installer 'software-installer.exe' 37
                if((Program-State) -ne $unsupported){throw 'Unsupported baseline rejection changed state.'}
            }finally{Copy-Item -LiteralPath $originalExe -Destination $exe -Force}
            $cases.Add(@{Name='unknown-baseline-rejected-without-change';Passed=$true})
            Seed-ObsoleteSnapshot $root
            Invoke-Installer 'software-installer.exe'
            Assert-Rust 'software'
            Assert-ArchiveCompacted
            if((Get-FileHash -LiteralPath (Join-Path $root '.velo-rollback/original-go/files/velo-launcher.exe')).Hash -ne $manifest.GoExeSHA256){throw 'Original Go rollback archive differs.'}
            if (-not (Test-Path -LiteralPath (Join-Path $root '.velo-rollback/user-owned.keep'))) { throw 'Archive cleanup deleted an unrelated file.' }
            $cases.Add(@{Name='actual-Go-to-Software-same-path-HKLM-takeover';Passed=$true})
            $cases.Add(@{Name='old-and-new-transaction-snapshots-pruned';Passed=$true})
        }
        Switch {
            Assert-Rust 'software'
            $before=Program-State
            $locked=[IO.File]::Open($exe,'Open','Read','Read')
            try{
                Invoke-Installer 'femtovg-installer.exe' 36
                $null=Invoke-Uninstaller 'Uninstall' $false
            }finally{$locked.Dispose()}
            if((Program-State) -ne $before){throw 'Locked Rust upgrade/uninstall changed state.'}
            $cases.Add(@{Name='locked-Rust-upgrade-and-uninstall-rejected';Passed=$true})
            # This separate fixture adds one throw AFTER replacement to the exact
            # embedded script, then rehashes its payload. It is never published.
            Invoke-Installer 'fault-installer.exe' 31
            $failure=Get-Content -LiteralPath (Join-Path $root '.velo-rollback/last-error.json') -Raw|ConvertFrom-Json
            if($failure.ExitCode -ne 31 -or $failure.RecoveryRequired -or (Program-State) -ne $before -or (Test-Path -LiteralPath (Join-Path $root '.velo-rollback/pending.json'))){throw 'Post-replacement failure did not restore byte-exact program/registry/shortcuts.'}
            Assert-ArchiveCompacted
            $cases.Add(@{Name='post-replacement-fault-restores-exact-Software-state';Passed=$true;FixtureOnly=$true})
            Invoke-Installer 'femtovg-installer.exe'
            Assert-Rust 'femtovg'
            $cases.Add(@{Name='actual-Software-to-FemtoVG-machine-upgrade';Passed=$true})
        }
        Rollback {
            Assert-Rust 'femtovg'
            $result=Invoke-Uninstaller 'Rollback' $true
            Assert-Go
            Assert-ArchiveCompacted
            if((Program-State) -ne (Get-Content -LiteralPath (Join-Path $EvidenceDirectory 'original-go-state.json') -Raw).Trim()){throw 'Rollback did not restore exact Go files, registration and shortcuts.'}
            if(-not(Test-Path -LiteralPath (Join-Path $root 'user-owned.keep'))){throw 'Rollback removed an unknown file.'}
            $cases.Add(@{Name='actual-Go-machine-rollback-byte-exact';Passed=$true;SemanticUninstallResult=$result})
        }
        Cleanup {
            Assert-Go
            Invoke-Installer 'software-installer.exe'
            Assert-Rust 'software'
            $result=Invoke-Uninstaller 'Uninstall' $true
            Assert-ArchiveCompacted
            if((Registration) -or (Test-Path -LiteralPath $exe) -or (Test-Path -LiteralPath (Join-Path $root '.velo-rust'))){throw 'Rust system uninstall left active product resources.'}
            foreach($folder in 'CommonPrograms','CommonDesktopDirectory'){if(Test-Path -LiteralPath (Join-Path ([Environment]::GetFolderPath($folder)) 'Velo.lnk')){throw 'Machine shortcut remains.'}}
            if(-not(Test-Path -LiteralPath (Join-Path $root 'user-owned.keep')) -or -not(Test-Path -LiteralPath (Join-Path $root '.velo-rollback/original-go/snapshot.json'))){throw 'Unknown file or retained recovery archive was deleted.'}
            $cases.Add(@{Name='actual-Rust-system-uninstall-keeps-unknown-and-rollback-archives';Passed=$true;SemanticUninstallResult=$result})
        }
        Relocate {
            if (-not $AlternateDirectory -or $AlternateDirectory -notmatch '^[A-Za-z]:\\.+') {
                throw 'Set AlternateDirectory to a new subdirectory on a separate guest drive.'
            }
            $alternate = [IO.Path]::GetFullPath($AlternateDirectory).TrimEnd('\')
            if ([IO.Path]::GetPathRoot($alternate) -eq [IO.Path]::GetPathRoot($root) -or
                (Registration) -or (Test-Path -LiteralPath $exe) -or (Test-Path -LiteralPath $alternate)) {
                throw 'The relocation test requires a fresh guest installation and a vacant directory on another drive.'
            }
            Invoke-Installer 'software-installer.exe' 0 $alternate
            Assert-Rust 'software' $alternate
            $installedDirectory = Get-Item -LiteralPath $alternate -Force
            if ($installedDirectory.FullName -ne $alternate -or
                ($installedDirectory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw 'Expected the newly installed guest directory before simulating manual removal.'
            }
            Remove-Item -LiteralPath $installedDirectory.FullName -Recurse -Force
            $stale = Program-State
            Invoke-Installer 'fault-installer.exe' 31 $alternate
            $failure = Get-Content -LiteralPath (Join-Path $alternate '.velo-rollback/last-error.json') -Raw | ConvertFrom-Json
            $leftovers = 'velo-launcher.exe','uninstall.exe','.velo-rust','.velo-rollback/pending.json' | Where-Object {
                Test-Path -LiteralPath (Join-Path $alternate $_)
            }
            if ($failure.ExitCode -ne 31 -or (Program-State) -ne $stale -or $leftovers) {
                throw 'A failed reinstall did not restore the stale registration, shortcuts and program state.'
            }
            $cases.Add(@{Name='reinstall-failure-restores-stale-registration-and-shortcuts';Passed=$true;FixtureOnly=$true})
            Invoke-Installer 'software-installer.exe' 0 $alternate
            Assert-Rust 'software' $alternate
            $cases.Add(@{Name='reinstall-after-manual-removal-with-Rust-registration';Passed=$true})
            $null = Invoke-Uninstaller 'Uninstall' $true $alternate
            if (Registration) { throw 'The alternate-drive test installation did not unregister.' }
            $cases.Add(@{Name='fresh-system-install-on-alternate-drive';Passed=$true})

            Invoke-Installer 'GoInstaller.exe'
            Assert-Go
            $original = Program-State
            $alternateID = Install-ID $alternate
            $alternateKey = "$registry-$alternateID"
            $alternateBefore = Program-State $alternate $alternateID
            Invoke-Installer 'fault-installer.exe' 31 $alternate
            $failure = Get-Content -LiteralPath (Join-Path $alternate '.velo-rollback/last-error.json') -Raw | ConvertFrom-Json
            if ($failure.ExitCode -ne 31 -or (Program-State) -ne $original -or
                (Program-State $alternate $alternateID) -ne $alternateBefore -or
                (Test-Path -LiteralPath (Join-Path $alternate '.velo-rollback/pending.json'))) {
                throw 'A failed installation changed existing Go or left a partial second installation.'
            }
            Assert-ArchiveCompacted $alternate
            $cases.Add(@{Name='second-directory-failure-preserves-existing-installation';Passed=$true;FixtureOnly=$true})

            Invoke-Installer 'software-installer.exe' 0 $alternate
            Assert-Rust 'software' $alternate $alternateID
            if ((Program-State) -ne $original -or
                (Test-Path -LiteralPath (Join-Path $alternate '.velo-rollback/original-go/snapshot.json'))) {
                throw 'Installing in another directory must preserve the Go installation and its rollback scope.'
            }
            Invoke-Installer 'software-installer.exe' 0 $root
            Assert-Rust 'software'
            $first = Program-State
            $second = Program-State $alternate $alternateID
            Invoke-Installer 'fault-installer.exe' 31 $alternate
            $failure = Get-Content -LiteralPath (Join-Path $alternate '.velo-rollback/last-error.json') -Raw | ConvertFrom-Json
            if ($failure.ExitCode -ne 31 -or (Program-State) -ne $first -or
                (Program-State $alternate $alternateID) -ne $second) {
                throw 'A failed update changed one of the two installed copies.'
            }
            Invoke-Installer 'femtovg-installer.exe' 0 $alternate
            Assert-Rust 'femtovg' $alternate $alternateID
            if ((Program-State) -ne $first) { throw 'Updating the selected copy changed the first installation.' }
            $cases.Add(@{Name='two-Rust-copies-update-in-place-independently';Passed=$true})

            $null = Invoke-Uninstaller 'Uninstall' $true $alternate
            Assert-ArchiveCompacted $alternate
            if ((Program-State) -ne $first -or (Registration $alternateKey) -or
                (Test-Path -LiteralPath (Join-Path $alternate 'velo-launcher.exe'))) {
                throw 'Uninstall did not stay within the selected copy.'
            }
            $null = Invoke-Uninstaller 'Rollback' $true
            if ((Program-State) -ne $original) { throw 'Go rollback did not restore its original state.' }
            $cases.Add(@{Name='uninstall-selected-copy-and-rollback-Go-in-place';Passed=$true})
        }
    }
    [ordered]@{AtUtc=[datetime]::UtcNow.ToString('o');Stage=$Stage;Passed=$true;Cases=$cases.ToArray();HostModified=$false}|ConvertTo-Json -Depth 10|Set-Content -LiteralPath (Join-Path $EvidenceDirectory ($Stage.ToLowerInvariant()+'.json')) -Encoding utf8NoBOM
}catch{
    [ordered]@{AtUtc=[datetime]::UtcNow.ToString('o');Stage=$Stage;Passed=$false;Cases=$cases.ToArray();Error=($_|Out-String);HostModified=$false}|ConvertTo-Json -Depth 10|Set-Content -LiteralPath (Join-Path $EvidenceDirectory ($Stage.ToLowerInvariant()+'.json')) -Encoding utf8NoBOM
    throw
}
