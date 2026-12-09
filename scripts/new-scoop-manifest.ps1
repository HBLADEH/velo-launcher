#Requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('\A\d+\.\d+\.\d+\z')][string]$Version,
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [switch]$Local
)
$ErrorActionPreference = 'Stop'

$archiveFile = Get-Item -LiteralPath $Archive
if ($archiveFile -isnot [IO.FileInfo] -or $archiveFile.Name -cne 'velo-rust-x64-portable.zip') {
    throw 'Provide the Software portable release archive, velo-rust-x64-portable.zip.'
}
$output = Get-Item -LiteralPath $OutputDirectory
if ($output -isnot [IO.DirectoryInfo]) { throw 'OutputDirectory must be an existing directory.' }

$template = Join-Path (Split-Path -Parent $PSScriptRoot) 'packaging/scoop/velo-launcher.json.template'
$manifest = Get-Content -LiteralPath $template -Raw | ConvertFrom-Json -AsHashtable
$manifest.version = $Version
$manifest.architecture.'64bit'.url = if ($Local) {
    [Uri]::new($archiveFile.FullName).AbsoluteUri
} else {
    $manifest.autoupdate.architecture.'64bit'.url.Replace('$version', $Version)
}
$manifest.architecture.'64bit'.hash = (Get-FileHash -LiteralPath $archiveFile.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
$path = Join-Path $output.FullName 'velo-launcher.json'
$manifest | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $path -Encoding utf8NoBOM
$path
