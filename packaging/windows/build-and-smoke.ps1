<#
.SYNOPSIS
Builds the per-user NSIS installer of Agent MCR, names it, writes SHA256SUMS
and smoke-tests that very file (MCR-278).

.DESCRIPTION
The one place the Windows installer is built and checked: the release
workflow (.github/workflows/release.yml, job build-windows) runs it on the
tag, and .github/workflows/windows-installer.yml runs it on pull requests,
so a release runs exactly what a pull request tested.

  1. Builds with `tauri build --bundles nsis --target x86_64-pc-windows-msvc`
     (bundle.windows.nsis.installMode currentUser in tauri.conf.json).
  2. Copies the one installer to <OutDir>/Agent-MCR_<version>_x64-setup.exe
     and writes <OutDir>/SHA256SUMS: one line, two spaces, LF, no BOM, the
     format sha256sum and shasum write.
  3. Installs that file silently (/S), checks that
     %LOCALAPPDATA%\Agent MCR\agent-mcr.exe exists with ProductVersion
     <version>, that the HKCU uninstall entry says <version> and no HKLM one
     exists, and that the app is not running (the installer starts it only
     when given /R); then uninstalls it silently and waits for the files and
     the entry to go. The app's window is never opened.

It is meant for a clean CI runner: it refuses to run where Agent MCR is
already installed for this user, because its uninstall would remove that.

A signed release bundles twice (MCR-78), because the bundler is third-party
code and must not run in a job that can sign:

  -Unsigned <dir>  The first bundle, as above, with sign-command.ps1 as the
                   bundler's sign command: it sets aside each file the
                   bundler wants signed (the app's exe, the installer's
                   plugin DLLs, the uninstaller) in <dir>\parts, and this
                   script adds the exe cargo built as <dir>\app\agent-mcr.exe.
                   sign.ps1 then signs the parts in a job that may.
  -Signed <dir> -App <exe>
                   The second bundle, in a job with no secret: no compiling,
                   `tauri bundle` on that exe, and sign-command.ps1 puts the
                   signed copy from <dir> in place of each file the bundler
                   wants signed. The installer it makes is unsigned itself
                   (sign.ps1 signs it last) and is smoke-tested as in 3, and
                   the installed app and uninstaller must be signed parts.

Run it from anywhere after `npm ci` in the repository; <OutDir> is relative
to the repository root.

.PARAMETER Version
The version the build must carry: the release passes the tag's. Without it,
the version in src-tauri/tauri.conf.json. Either way tauri.conf.json must say
it.

.PARAMETER OutDir
Where the installer and SHA256SUMS go, relative to the repository root.

.PARAMETER Unsigned
Where the first bundle's parts and exe go, relative to the repository root.

.PARAMETER Signed
The folder of signed parts sign.ps1 wrote, relative to the repository root.

.PARAMETER App
The exe the first bundle set aside, relative to the repository root.
#>
[CmdletBinding()]
param(
  [string] $Version = '',
  [string] $OutDir = 'out',
  [string] $Unsigned = '',
  [string] $Signed = '',
  [string] $App = ''
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

function Fail([string] $Message) {
  Write-Output "::error::$Message"
  exit 1
}

function Sha256([string] $Path) {
  (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Set-Location -LiteralPath $root

# A path as given, or below the repository root
function Rooted([string] $Path) {
  [IO.Path]::GetFullPath([IO.Path]::Combine($root, $Path))
}

# The file that makes sign-command.ps1 the bundler's sign command. Its
# arguments are a list, so a path with a space stays one argument; the
# bundler puts each file's path in place of %1.
function SignCommandConfig([string] $Mode, [string] $Dir) {
  $command = [ordered] @{
    cmd  = 'pwsh'
    args = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $PSScriptRoot 'sign-command.ps1'), $Mode, $Dir, '%1')
  }
  $file = Join-Path ([IO.Path]::GetTempPath()) "agent-mcr-sign-command-$PID.json"
  [IO.File]::WriteAllText($file, (@{ bundle = @{ windows = @{ signCommand = $command } } } | ConvertTo-Json -Depth 5))
  return $file
}

if ($Unsigned -ne '' -and $Signed -ne '') { Fail '-Unsigned is the first bundle and -Signed the second: give one of them' }
if (($Signed -ne '') -ne ($App -ne '')) { Fail '-Signed and -App go together' }

$configured = (Get-Content -Raw -LiteralPath 'src-tauri\tauri.conf.json' | ConvertFrom-Json).version
if ($Version -eq '') { $Version = $configured }
if ($Version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+$') { Fail "The version '$Version' is not MAJOR.MINOR.PATCH" }
if ($configured -ne $Version) { Fail "src-tauri/tauri.conf.json says version '$configured', not $Version" }

$dir = Join-Path $env:LOCALAPPDATA 'Agent MCR'
$exe = Join-Path $dir 'agent-mcr.exe'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Agent MCR'
$machineKey = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Agent MCR'
if ((Test-Path -LiteralPath $dir) -or (Test-Path -LiteralPath $key)) {
  Fail "Agent MCR is already installed for this user ($dir): this script would uninstall it"
}

# 1. Build. An installer left by an earlier build must not be the one picked.
$target = 'x86_64-pc-windows-msvc'
$release = Join-Path $root "src-tauri\target\$target\release"
$built = Join-Path $release 'agent-mcr.exe'
$bundle = Join-Path $release 'bundle\nsis'
if (Test-Path -LiteralPath $bundle) { Remove-Item -Recurse -Force -LiteralPath $bundle }
# tauri.cmd itself, not `npm run tauri -- ...`: PowerShell drops the `--` it
# passes to npm.ps1
$tauri = Join-Path $root 'node_modules\.bin\tauri.cmd'
$signedParts = @()
if ($Signed -ne '') {
  $signedDir = Rooted $Signed
  $appFile = Rooted $App
  if (-not (Test-Path -LiteralPath $signedDir -PathType Container)) { Fail "$Signed is not a folder" }
  if (-not (Test-Path -LiteralPath $appFile -PathType Leaf)) { Fail "$App is not a file" }
  $signedParts = @(Get-ChildItem -File -LiteralPath $signedDir | ForEach-Object { Sha256 $_.FullName })
  if ($signedParts.Count -lt 2) { Fail "$Signed holds $($signedParts.Count) signed parts, not the app and the uninstaller at least" }
  New-Item -ItemType Directory -Force -Path $release | Out-Null
  Copy-Item -Force -LiteralPath $appFile -Destination $built
  & $tauri bundle --bundles nsis --target $target --config (SignCommandConfig 'place' $signedDir)
} elseif ($Unsigned -ne '') {
  $unsignedDir = Rooted $Unsigned
  if (Test-Path -LiteralPath $unsignedDir) { Remove-Item -Recurse -Force -LiteralPath $unsignedDir }
  $partsDir = Join-Path $unsignedDir 'parts'
  & $tauri build --bundles nsis --target $target --config (SignCommandConfig 'collect' $partsDir)
} else {
  & $tauri build --bundles nsis --target $target
}
if ($LASTEXITCODE -ne 0) { Fail "The installer build exited with $LASTEXITCODE" }

if ($Unsigned -ne '') {
  # The parts a signed release needs: the app and, under a temporary name,
  # the uninstaller. NSIS may go on when collecting the uninstaller failed.
  $list = Join-Path $partsDir 'PARTS'
  if (-not (Test-Path -LiteralPath $list -PathType Leaf)) { Fail 'The bundler asked for no file to be signed' }
  $lines = @([IO.File]::ReadAllLines($list))
  if (@($lines | Where-Object { $_ -cmatch '^[0-9a-f]{64}  agent-mcr\.exe$' }).Count -ne 1) {
    Fail 'The bundler did not ask for agent-mcr.exe to be signed once'
  }
  if (@(Get-ChildItem -File -Filter '*.exe' -LiteralPath $partsDir).Count -lt 2) {
    Fail 'The bundler did not ask for the uninstaller to be signed'
  }
  # The exe as cargo built it: the bundler puts it back after bundling
  $appDir = Join-Path $unsignedDir 'app'
  New-Item -ItemType Directory -Force -Path $appDir | Out-Null
  Copy-Item -LiteralPath $built -Destination (Join-Path $appDir 'agent-mcr.exe')
  Write-Output "Set aside $($lines.Count) parts to sign:"
  Write-Output $lines
}

# 2. Name it, write SHA256SUMS.
$found = @(Get-ChildItem -File -Filter '*-setup.exe' -LiteralPath $bundle)
if ($found.Count -ne 1) { Fail "Expected one NSIS installer in $bundle, found $($found.Count)" }
$name = "Agent-MCR_${Version}_x64-setup.exe"
$out = Join-Path $root $OutDir
New-Item -ItemType Directory -Force -Path $out | Out-Null
$setup = Join-Path $out $name
Copy-Item -LiteralPath $found[0].FullName -Destination $setup
$hash = Sha256 $setup
[IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS'), "$hash  $name`n")
Write-Output "$hash  $name"

# 3. Install, check, uninstall.
$install = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru
if ($install.ExitCode -ne 0) { Fail "The silent install exited with $($install.ExitCode)" }
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { Fail "The install left no $exe" }
$product = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
if ($product -ne $Version) { Fail "The installed app says version '$product', not $Version" }
if (-not (Test-Path -LiteralPath $key)) { Fail "The install wrote no per-user uninstall entry ($key)" }
$display = Get-ItemPropertyValue -LiteralPath $key -Name DisplayVersion
if ($display -ne $Version) { Fail "The per-user uninstall entry says version '$display', not $Version" }
if (Test-Path -LiteralPath $machineKey) {
  Fail 'The installer wrote a machine-wide uninstall entry: it is meant to install for the current user only'
}
if (Get-Process -Name 'agent-mcr' -ErrorAction SilentlyContinue) { Fail 'The silent install started the app' }
Write-Output "Installed $exe, version $product"
if ($Signed -ne '') {
  # Byte for byte the files sign.ps1 signed, so they carry its signatures
  $installed = Sha256 $exe
  $uninstaller = Sha256 (Join-Path $dir 'uninstall.exe')
  if ($signedParts -cnotcontains $installed) { Fail 'The installed agent-mcr.exe is not one of the signed parts' }
  if ($signedParts -cnotcontains $uninstaller) { Fail 'The installed uninstall.exe is not one of the signed parts' }
  if ($installed -ceq $uninstaller) { Fail 'The app and the uninstaller are the same file' }
  Write-Output 'The installed app and uninstaller are the signed parts'
}

$uninstall = Start-Process -FilePath (Join-Path $dir 'uninstall.exe') -ArgumentList '/S' -Wait -PassThru
if ($uninstall.ExitCode -ne 0) { Fail "The silent uninstall exited with $($uninstall.ExitCode)" }
# NSIS's uninstaller may go on in a copy of itself under %TEMP%
$deadline = (Get-Date).AddMinutes(2)
while ((Test-Path -LiteralPath $exe) -or (Test-Path -LiteralPath $key)) {
  if ((Get-Date) -gt $deadline) { Fail "The silent uninstall left $exe or its uninstall entry" }
  Start-Sleep -Seconds 2
}
Write-Output 'Uninstalled'

exit 0
