<#
.SYNOPSIS
What Tauri's bundler runs for each file it wants signed, in a job that can
sign nothing (MCR-78).

.DESCRIPTION
build-and-smoke.ps1 gives it to the bundler as bundle.windows.signCommand.
The bundler calls it for the app's exe, the installer's plugin DLLs, the
uninstaller (through NSIS's !uninstfinalize) and last the installer itself.
No certificate is near it: the files are signed in between, by sign.ps1 in
a job of the environment `release`, where the bundler does not run.

  sign-command.ps1 collect <folder> <file>
    The first bundle. Copies the file to <folder>\<its SHA-256>.exe (or
    .dll) and adds "<SHA-256>  <its name>" to <folder>\PARTS. The file
    stays as it is.

  sign-command.ps1 place <folder> <file>
    The second bundle. Replaces the file with <folder>\<its SHA-256>.exe (or
    .dll): the signed copy of exactly these bytes. A file with no such copy
    fails the bundle, so the second bundle holds what the first one made
    and nothing else.

The installer itself (*-setup.exe) is left alone in both: the last signing
job signs it.

NSIS may go on after a failed !uninstfinalize command, so a failure here for
the uninstaller can pass unseen: build-and-smoke.ps1 checks afterwards that
the uninstaller was collected, and that the installed one is a signed part.
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory, Position = 0)] [ValidateSet('collect', 'place')] [string] $Mode,
  [Parameter(Mandatory, Position = 1)] [string] $Dir,
  [Parameter(Mandatory, Position = 2)] [string] $File
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

function Fail([string] $Message) {
  Write-Output "::error::sign-command: $Message"
  exit 1
}

if (-not (Test-Path -LiteralPath $File -PathType Leaf)) { Fail "$File is not a file" }
$name = [IO.Path]::GetFileName($File)
if ($name -like '*-setup.exe') {
  Write-Output "sign-command: $name is the installer; the last signing job signs it"
  exit 0
}

$bytes = [IO.File]::ReadAllBytes($File)
if ($bytes.Length -lt 2 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) { Fail "$name is not a Windows executable" }
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $File).Hash.ToLowerInvariant()
# The uninstaller comes under a temporary name with no fixed extension
$extension = if ([IO.Path]::GetExtension($name) -ieq '.dll') { '.dll' } else { '.exe' }
$part = Join-Path $Dir "$hash$extension"

if ($Mode -eq 'collect') {
  New-Item -ItemType Directory -Force -Path $Dir | Out-Null
  $list = Join-Path $Dir 'PARTS'
  $known = (Test-Path -LiteralPath $list) -and
    @([IO.File]::ReadAllLines($list) | Where-Object { $_.StartsWith("$hash  ") }).Count -gt 0
  if (-not $known) {
    [IO.File]::WriteAllBytes($part, $bytes)
    [IO.File]::AppendAllText($list, "$hash  $name`n")
  }
  Write-Output "sign-command: collected $name ($hash)"
  exit 0
}

if (-not (Test-Path -LiteralPath $part -PathType Leaf)) {
  # Asked a second time for a file that already is its signed copy
  $placed = @(Get-ChildItem -File -LiteralPath $Dir | Where-Object { $_.Length -eq $bytes.Length } |
      Where-Object { (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash -ieq $hash })
  if ($placed.Count -gt 0) {
    Write-Output "sign-command: $name is a signed copy already"
    exit 0
  }
  Fail "No signed copy of $name ($hash) in ${Dir}: this bundle is not the one whose parts were signed"
}
$signed = [IO.File]::ReadAllBytes($part)
if ($signed.Length -le $bytes.Length) { Fail "$part is not larger than $name, so it carries no signature" }
# Written into the file, as signtool does: the bundler may hold it open
[IO.File]::WriteAllBytes($File, $signed)
Write-Output "sign-command: placed the signed copy of $name ($hash)"
exit 0
