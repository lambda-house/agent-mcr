<#
.SYNOPSIS
Signs the Windows release's files with Azure Artifact Signing (MCR-78).

.DESCRIPTION
The release workflow runs it twice, each time in a job of the environment
`release`, after the owner's approval, on the standard Windows runner:

  -Kind parts      The app's exe, the uninstaller and the installer's plugin
                   DLLs that the first bundle set aside (sign-command.ps1
                   collect). <In> holds PARTS and one file per line of it,
                   named <SHA-256>.exe or .dll. <Out> gets the signed files
                   under the same names.
  -Kind installer  The installer the second bundle made from the signed
                   parts. <In> holds Agent-MCR_<version>_x64-setup.exe and
                   its one-line SHA256SUMS. <Out> gets the signed installer
                   and its SHA256SUMS.

What runs here: this script, SignTool from the runner's Windows SDK, and
Microsoft's signing client (the NuGet package Microsoft.ArtifactSigning.Client,
fetched from nuget.org and refused unless its SHA-256 is the one below). No
npm, no cargo, no bundler, and no file from <In> is ever run: they are read,
copied, signed and checked.

There is no certificate and no secret to hold. Azure gives this job a token
in exchange for GitHub's OIDC token, which only a job of the environment
`release` of this repository can get (a federated credential on the Azure
side names that environment). The five values below are identifiers, set as
variables of the environment:

  AZURE_TENANT_ID            the Microsoft Entra tenant
  AZURE_CLIENT_ID            the app registration that may sign
  ARTIFACT_SIGNING_ENDPOINT  https://<region>.codesigning.azure.net
  ARTIFACT_SIGNING_ACCOUNT   the Artifact Signing account
  ARTIFACT_SIGNING_PROFILE   its Public Trust certificate profile

All files are signed in one SignTool call, right after the OIDC token is
fetched: that token lives a few minutes. Each signature gets a timestamp from
Microsoft's server, because the certificates last three days.

-Test signs with a certificate made on the spot and removed afterwards, which
nothing trusts. .github/workflows/windows-installer.yml uses it on pull
requests, so the two bundles and this script's checks run before a release
does. It is refused in a run from a tag.

.PARAMETER Version
The version the app's exe (parts) or the installer's name (installer) must
carry: the tag's.
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [ValidateSet('parts', 'installer')] [string] $Kind,
  [Parameter(Mandatory)] [string] $In,
  [Parameter(Mandatory)] [string] $Out,
  [Parameter(Mandatory)] [string] $Version,
  [switch] $Test
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

# Microsoft.ArtifactSigning.Client, owned by Microsoft on nuget.org. A new
# version needs its SHA-256 here, and .NET's runtime of the major version its
# bin\x64\Azure.CodeSigning.Dlib.runtimeconfig.json names on the runner.
$clientVersion = '1.0.151'
$clientSha256 = '35375a4bc4e1102da729fc3d8d9925f774c3baae6b8b7ff6398d948ca9ab0d8a'
$clientRuntime = 10
$timestampServer = 'http://timestamp.acs.microsoft.com'

function Fail([string] $Message) {
  Write-Output "::error::$Message"
  exit 1
}

function Sha256([string] $Path) {
  (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}

function IsExecutable([string] $Path) {
  $stream = [IO.File]::OpenRead($Path)
  try { return $stream.ReadByte() -eq 0x4D -and $stream.ReadByte() -eq 0x5A } finally { $stream.Dispose() }
}

if ($Version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+$') { Fail "The version '$Version' is not MAJOR.MINOR.PATCH" }
if ($Test -and "$env:GITHUB_REF" -like 'refs/tags/*') { Fail 'A test signature is never made in a run from a tag' }
if (-not (Test-Path -LiteralPath $In -PathType Container)) { Fail "$In is not a folder" }
if (Test-Path -LiteralPath $Out) { Fail "$Out exists already" }
$inDir = (Resolve-Path -LiteralPath $In).Path

# 1. What is to be signed is exactly what the job before said it made.
$entries = @(Get-ChildItem -Force -LiteralPath $inDir)
if (@($entries | Where-Object { $_.PSIsContainer }).Count -gt 0) { Fail "$In holds a folder" }
$names = @($entries | ForEach-Object { $_.Name } | Sort-Object)
$targets = @()
if ($Kind -eq 'parts') {
  if ($names -cnotcontains 'PARTS') { Fail "$In holds no PARTS" }
  $files = @($names | Where-Object { $_ -cne 'PARTS' })
  if ($files.Count -lt 2 -or $files.Count -gt 16) { Fail "$In holds $($files.Count) files to sign, not 2 to 16" }
  $listed = @{}
  foreach ($line in [IO.File]::ReadAllLines((Join-Path $inDir 'PARTS'))) {
    if ($line -cnotmatch '^([0-9a-f]{64})  (\S.*)$') { Fail "A line of PARTS is not '<SHA-256>  <name>'" }
    if ($listed.ContainsKey($Matches[1])) { Fail "PARTS names $($Matches[1]) twice" }
    $listed[$Matches[1]] = $Matches[2]
  }
  if ($listed.Count -ne $files.Count) { Fail "PARTS has $($listed.Count) lines for $($files.Count) files" }
  foreach ($file in $files) {
    if ($file -cnotmatch '^([0-9a-f]{64})\.(exe|dll)$') { Fail "$file is not named <SHA-256>.exe or .dll" }
    $hash = $Matches[1]
    $path = Join-Path $inDir $file
    if (-not $listed.ContainsKey($hash)) { Fail "PARTS does not name $file" }
    if ((Sha256 $path) -cne $hash) { Fail "$file is not the file its name says" }
    if (-not (IsExecutable $path)) { Fail "$file is not a Windows executable" }
  }
  $apps = @($listed.Keys | Where-Object { $listed[$_] -ceq 'agent-mcr.exe' })
  if ($apps.Count -ne 1) { Fail "PARTS names agent-mcr.exe $($apps.Count) times, not once" }
  $app = Join-Path $inDir "$($apps[0]).exe"
  if (-not (Test-Path -LiteralPath $app -PathType Leaf)) { Fail 'The app is not an .exe file' }
  $said = (Get-Item -LiteralPath $app).VersionInfo.ProductVersion
  if ($said -ne $Version) { Fail "The app says version '$said', not $Version" }
  $targets = $files
} else {
  $setup = "Agent-MCR_${Version}_x64-setup.exe"
  if (($names -join ' ') -cne "$setup SHA256SUMS") { Fail "$In holds '$($names -join ' ')', not $setup and SHA256SUMS" }
  $path = Join-Path $inDir $setup
  $sums = [IO.File]::ReadAllText((Join-Path $inDir 'SHA256SUMS'))
  if ($sums -cne "$(Sha256 $path)  $setup`n") { Fail "SHA256SUMS is not one line for this $setup" }
  if (-not (IsExecutable $path)) { Fail "$setup is not a Windows executable" }
  $targets = @($setup)
}

# 2. SignTool, from the newest Windows SDK on the runner.
$kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$signtool = $null
if (Test-Path -LiteralPath $kits) {
  $signtool = Get-ChildItem -Directory -LiteralPath $kits |
    Where-Object { $_.Name -match '^10\.0\.[0-9]+\.[0-9]+$' -and (Test-Path -LiteralPath (Join-Path $_.FullName 'x64\signtool.exe')) } |
    Sort-Object { [version] $_.Name } -Descending |
    Select-Object -First 1
}
if (-not $signtool) { Fail "No signtool.exe below $kits" }
# Microsoft's client wants 10.0.22621.755 or later
if ([version] $signtool.Name -lt [version] '10.0.22621.755') { Fail "SignTool $($signtool.Name) is older than 10.0.22621.755" }
$signtool = Join-Path $signtool.FullName 'x64\signtool.exe'

$outDir = (New-Item -ItemType Directory -Path $Out).FullName
$signing = @()
foreach ($file in $targets) {
  Copy-Item -LiteralPath (Join-Path $inDir $file) -Destination (Join-Path $outDir $file)
  $signing += Join-Path $outDir $file
}

$temp = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$work = Join-Path $temp "agent-mcr-signing-$PID"
New-Item -ItemType Directory -Path $work | Out-Null
$certificate = $null
try {
  # 3. Sign, all files in one call.
  if ($Test) {
    $certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=Agent MCR pull request test (not a release)' `
      -CertStoreLocation 'Cert:\CurrentUser\My' -NotAfter (Get-Date).AddDays(1)
    $arguments = @('sign', '/v', '/fd', 'SHA256', '/sha1', $certificate.Thumbprint)
  } else {
    $missing = @('AZURE_TENANT_ID', 'AZURE_CLIENT_ID', 'ARTIFACT_SIGNING_ENDPOINT', 'ARTIFACT_SIGNING_ACCOUNT', 'ARTIFACT_SIGNING_PROFILE' |
      Where-Object { -not [Environment]::GetEnvironmentVariable($_) })
    if ($missing.Count -gt 0) {
      Fail "Release refused: the environment release has no variable $($missing -join ', ') (see the README's Releases section). Nothing was published."
    }
    if ($env:ARTIFACT_SIGNING_ENDPOINT -cnotmatch '^https://[a-z0-9]+\.codesigning\.azure\.net/?$') {
      Fail 'Release refused: ARTIFACT_SIGNING_ENDPOINT is not https://<region>.codesigning.azure.net. Nothing was published.'
    }
    if (-not $env:ACTIONS_ID_TOKEN_REQUEST_URL -or -not $env:ACTIONS_ID_TOKEN_REQUEST_TOKEN) {
      Fail 'This job cannot ask GitHub for an OIDC token: it needs the permission id-token: write'
    }
    $runtimes = @(& dotnet --list-runtimes | Where-Object { $_ -match '^Microsoft\.NETCore\.App ([0-9]+)\.' -and [int] $Matches[1] -ge $clientRuntime })
    if ($runtimes.Count -eq 0) { Fail "Microsoft's signing client $clientVersion needs .NET $clientRuntime or later, and this runner has none" }

    $package = Join-Path $work 'client.zip'
    $id = 'microsoft.artifactsigning.client'
    Invoke-WebRequest -Uri "https://api.nuget.org/v3-flatcontainer/$id/$clientVersion/$id.$clientVersion.nupkg" -OutFile $package
    if ((Sha256 $package) -cne $clientSha256) { Fail "Microsoft.ArtifactSigning.Client $clientVersion from nuget.org is not the package this script names" }
    Expand-Archive -LiteralPath $package -DestinationPath (Join-Path $work 'client')
    $dlib = Join-Path $work 'client\bin\x64\Azure.CodeSigning.Dlib.dll'
    if (-not (Test-Path -LiteralPath $dlib -PathType Leaf)) { Fail 'The signing client holds no bin\x64\Azure.CodeSigning.Dlib.dll' }

    # Only the federated token signs in: every other way Azure's client
    # library would try by itself is off
    $metadata = Join-Path $work 'metadata.json'
    [IO.File]::WriteAllText($metadata, (@{
          Endpoint               = $env:ARTIFACT_SIGNING_ENDPOINT
          CodeSigningAccountName = $env:ARTIFACT_SIGNING_ACCOUNT
          CertificateProfileName = $env:ARTIFACT_SIGNING_PROFILE
          ExcludeCredentials     = @(
            'EnvironmentCredential', 'ManagedIdentityCredential', 'SharedTokenCacheCredential',
            'VisualStudioCredential', 'VisualStudioCodeCredential', 'AzureCliCredential',
            'AzurePowerShellCredential', 'AzureDeveloperCliCredential', 'InteractiveBrowserCredential')
        } | ConvertTo-Json))

    $answer = Invoke-RestMethod -Uri "$($env:ACTIONS_ID_TOKEN_REQUEST_URL)&audience=api%3A%2F%2FAzureADTokenExchange" `
      -Headers @{ Authorization = "bearer $($env:ACTIONS_ID_TOKEN_REQUEST_TOKEN)" }
    if (-not $answer.value) { Fail 'GitHub gave no OIDC token' }
    Write-Output "::add-mask::$($answer.value)"
    $token = Join-Path $work 'federated-token'
    [IO.File]::WriteAllText($token, $answer.value)
    $env:AZURE_FEDERATED_TOKEN_FILE = $token

    $arguments = @('sign', '/v', '/debug', '/fd', 'SHA256', '/tr', $timestampServer, '/td', 'SHA256', '/dlib', $dlib, '/dmdf', $metadata)
  }
  & $signtool @arguments @signing
  if ($LASTEXITCODE -ne 0) { Fail "SignTool exited with $LASTEXITCODE. Nothing was published." }

  # 4. Every file carries one signer's signature, valid and timestamped.
  $signers = @{}
  foreach ($path in $signing) {
    $name = [IO.Path]::GetFileName($path)
    $signature = Get-AuthenticodeSignature -LiteralPath $path
    if (-not $signature.SignerCertificate) { Fail "$name carries no signature" }
    if ($Test) {
      if ($signature.SignerCertificate.Thumbprint -ne $certificate.Thumbprint) { Fail "$name is not signed with the test certificate" }
    } else {
      if ($signature.Status -ne 'Valid') { Fail "Windows does not accept the signature of ${name}: $($signature.Status), $($signature.StatusMessage)" }
      if (-not $signature.TimeStamperCertificate) { Fail "The signature of $name has no timestamp" }
      & $signtool verify /pa /q $path
      if ($LASTEXITCODE -ne 0) { Fail "signtool verify /pa does not accept $name" }
    }
    $signers[$signature.SignerCertificate.Subject] = $true
  }
  if ($signers.Count -ne 1) { Fail "The files are signed by $($signers.Count) signers, not one" }
  $signer = @($signers.Keys)[0]
} finally {
  if ($certificate) { Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($certificate.Thumbprint)" -ErrorAction SilentlyContinue }
  Remove-Item -Recurse -Force -LiteralPath $work -ErrorAction SilentlyContinue
}

if ($Kind -eq 'installer') {
  $line = "$(Sha256 $signing[0])  $($targets[0])`n"
  [IO.File]::WriteAllText((Join-Path $outDir 'SHA256SUMS'), $line)
  Write-Output $line.TrimEnd()
}
$summary = "Signed $($signing.Count) file(s) of the Windows $Kind as ``$signer``$(if ($Test) { ' (a test certificate)' })."
Write-Output $summary
if ($env:GITHUB_STEP_SUMMARY) { Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $summary }
exit 0
