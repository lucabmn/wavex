param(
    [Parameter(Mandatory)][string]$ReleasesUrl,
    [string]$ZgxVersion,
    [string]$ZgxEngine,
    [string]$SigningCertificateThumbprint,
    [string]$TimestampUrl
)
$ErrorActionPreference = 'Stop'
if (-not $ReleasesUrl.StartsWith('https://')) { throw 'Release feed must use HTTPS' }
if ($ZgxVersion -and -not (Test-Path -LiteralPath $ZgxEngine -PathType Leaf)) {
    throw "-ZgxEngine: the engine's wavex.exe"
}
$beta = $ZgxVersion -match '-beta\.\d+$'

$root = Split-Path $PSScriptRoot -Parent

# Only staged copies are signed. Select an existing certificate in the current user's
# store explicitly. /sha1 selects the certificate, /fd selects the file digest.
function Invoke-WavexSignature([string]$Path, [string]$Thumbprint, [string]$Timestamp, [string]$Tool = 'signtool.exe') {
    if (-not $Thumbprint) {
        if ($Timestamp) { throw 'A timestamp requires -SigningCertificateThumbprint' }
        return
    }
    if ($Thumbprint -notmatch '\A[0-9a-fA-F]{40}\z') { throw 'Expected a 40-digit certificate thumbprint' }
    $options = @('sign', '/sha1', $Thumbprint, '/fd', 'SHA256')
    if ($Timestamp) {
        if ($Timestamp -notmatch '^https?://' -or -not [Uri]::IsWellFormedUriString($Timestamp, [UriKind]::Absolute)) {
            throw 'Expected an HTTP or HTTPS timestamp URL'
        }
        $options += @('/tr', $Timestamp, '/td', 'SHA256')
    }
    & $Tool @options $Path
    if ($LASTEXITCODE -ne 0) { throw "Authenticode signing failed for $Path" }
    & $Tool verify /pa $Path
    if ($LASTEXITCODE -ne 0) { throw "Authenticode verification failed for $Path" }
}

function Find-InnoSetupCompiler {
    $command = Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    $bases = @(${env:ProgramFiles(x86)}, $env:ProgramFiles, "$env:LOCALAPPDATA/Programs") |
        Where-Object { $_ }
    foreach ($base in $bases) {
        $candidate = Join-Path $base 'Inno Setup 6/ISCC.exe'
        if (Test-Path -LiteralPath $candidate) { return $candidate }
    }
    throw 'Inno Setup 6 (ISCC.exe) is required to build the installer: winget install JRSoftware.InnoSetup'
}

function Get-WindowsPackageArch([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        $reader = [IO.BinaryReader]::new($stream)
        $stream.Position = 0x3C
        $stream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550) { throw "Not a PE executable: $Path" }
        $machine = $reader.ReadUInt16()
    } finally { $stream.Dispose() }
    switch ($machine) {
        0x8664 { 'x86_64' }
        0xAA64 { 'aarch64' }
        default { throw ('Unsupported Windows executable machine type: 0x{0:X4}' -f $machine) }
    }
}

function Get-WavexVersion([string]$Path) {
    $probe = [Diagnostics.ProcessStartInfo]::new()
    $probe.FileName = $Path
    $probe.Arguments = '--version'
    $probe.UseShellExecute = $false
    $probe.CreateNoWindow = $true
    $probe.RedirectStandardOutput = $true
    $probe.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($probe)
    try {
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(10000)) {
            $process.Kill()
            throw 'Executable version probe timed out'
        }
        $versionMatch = [regex]::Match($stdout.Result.Trim(), '\Awavex (\d+\.\d+\.\d+(?:-beta\.\d+)?)\z')
        if ($process.ExitCode -ne 0 -or -not $versionMatch.Success) {
            throw "Cannot read executable version: $($stderr.Result)"
        }
        $versionMatch.Groups[1].Value
    } finally { $process.Dispose() }
}

function Copy-Scripts([string]$From, [string]$To) {
    robocopy $From $To /E /NFL /NDL /NJH /NJS /NP /XD .zgx /XF .lock .DS_Store | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "Copying $From failed ($LASTEXITCODE)" }
    $global:LASTEXITCODE = 0
}

Push-Location $root
try {
    if ($ZgxVersion) {
        $env:WAVEX_BETA_VERSION = $ZgxVersion
        Push-Location (Join-Path $root 'apps/zgx')
        try {
            cargo build --release --locked --features beta --manifest-path Cargo.toml --target-dir target
        } finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) { throw 'Windows build failed' }
        $built = (Resolve-Path -LiteralPath './apps/zgx/target/release/wavex-zgx.exe').Path
    } else {
        $env:LUAU_CXXFLAGS = '-DNDEBUG'
        cargo build --release --locked -p wavex
        if ($LASTEXITCODE -ne 0) { throw 'Windows build failed' }
        $built = (Resolve-Path -LiteralPath './target/release/wavex.exe').Path
    }
    $version = Get-WavexVersion $built
    if ($ZgxVersion) {
        if ($version -ne $ZgxVersion) { throw "$built isn't the $ZgxVersion app (it says $version)" }
        $stagingMarks = 'staging\.wavex\.sh|wavex-edge-staging|client_01M98DYBK2Z1JT0M79PYMM7EM1'
        foreach ($binary in @($built, $ZgxEngine)) {
            $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($binary))
            if ($text -match $stagingMarks) { throw "$binary carries staging's edge or sign-in client: $($Matches[0])" }
            if ($binary -eq $built -and $text.Contains('Luau was built with its asserts')) {
                throw "$built was built with Luau's asserts: LUAU_CXXFLAGS=-DNDEBUG (apps/zgx/.cargo/config.toml) didn't reach it"
            }
            if ($binary -eq $ZgxEngine -and -not $text.Contains('Multi-device controller for coding agents')) {
                throw 'The engine predates the shared command line'
            }
        }
        $text = $null
    }
    $engine = if ($ZgxVersion) { $ZgxEngine } else { $built }
    $engineText = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($engine))
    if ($engineText -match 'VM[\\/]src[\\/]l[a-z]+\.cpp') {
        throw "$engine was built with Luau's asserts: build it with LUAU_CXXFLAGS=-DNDEBUG"
    }
    $engineText = $null
    $out = Join-Path $root 'target/package'
    $arch = Get-WindowsPackageArch $built
    $stage = Join-Path $out "wavex-$version-windows-$arch"
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    $stagedApp = Join-Path $stage 'wavex.exe'
    Copy-Item -LiteralPath $built -Destination $stagedApp
    Invoke-WavexSignature $stagedApp $SigningCertificateThumbprint $TimestampUrl
    @{ releases_url = $ReleasesUrl } | ConvertTo-Json | Set-Content -Encoding utf8NoBOM -LiteralPath (Join-Path $stage 'wavex-update.json')
    Copy-Item -LiteralPath 'LICENSE','THIRD_PARTY_NOTICES.md' -Destination $stage
    $licenses = Join-Path $stage 'licenses/fonts'
    New-Item -ItemType Directory -Force -Path $licenses | Out-Null
    Copy-Item -Path 'assets/fonts/licenses/*' -Destination $licenses
    Copy-Item -LiteralPath 'crates/voice/NOTICE.md' -Destination (Join-Path $stage 'licenses/speech-models.txt')
    if ($ZgxVersion) {
        $files = Join-Path $stage "beta/$version"
        Copy-Scripts 'apps/zgx/ui' (Join-Path $files 'ui')
        Remove-Item -LiteralPath (Join-Path $files 'ui/tests') -Recurse -Force
        Copy-Scripts 'apps/zgx/plugins-builtin' (Join-Path $files 'plugins-builtin')
        foreach ($dir in Get-ChildItem -Directory -LiteralPath (Join-Path $files 'plugins-builtin')) {
            Copy-Item -LiteralPath 'apps/zgx/plugins-sdk/wavex.luau' -Destination (Join-Path $dir.FullName 'wavex.luau') -Force
        }
        New-Item -ItemType Directory -Force -Path (Join-Path $files 'engine') | Out-Null
        $stagedEngine = Join-Path $files 'engine/wavex.exe'
        Copy-Item -LiteralPath $ZgxEngine -Destination $stagedEngine
        Invoke-WavexSignature $stagedEngine $SigningCertificateThumbprint $TimestampUrl
        Copy-Item -Path 'apps/zgx/fonts/*-OFL.txt' -Destination $licenses
    }
    Compress-Archive -Path "$stage/*" -DestinationPath "$stage.zip" -Force
    if (-not $beta) {
        Copy-Item -LiteralPath $stagedApp -Destination "$stage.exe"
    }
    $iscc = Find-InnoSetupCompiler
    $zgxDefines = if ($ZgxVersion) { @('/DZgx=1', "/DFileVersion=$(($version -split '-')[0])") } else { @() }
    & $iscc /Qp "/DAppVersion=$version" "/DArch=$arch" @zgxDefines `
        "/DPackageDir=$([IO.Path]::GetFullPath($stage))" `
        "/DOutputDir=$([IO.Path]::GetFullPath($out))" `
        ([IO.Path]::GetFullPath((Join-Path $root 'dist/windows/wavex.iss')))
    if ($LASTEXITCODE -ne 0) { throw 'Installer build failed' }
    $setup = Join-Path $out "wavex-$version-windows-$arch-setup.exe"
    if (-not (Test-Path -LiteralPath $setup)) { throw "Installer not produced: $setup" }
    Invoke-WavexSignature $setup $SigningCertificateThumbprint $TimestampUrl
    if (-not $beta) {
        $file = Split-Path "$stage.exe" -Leaf
        $hash = (Get-FileHash -LiteralPath "$stage.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
        # Legacy updaters fetch the standalone exe. The desktop app needs
        # the versioned zip, including when completing a legacy upgrade.
        $artifacts = @{ $file = @{ sha256 = $hash } }
        foreach ($artifact in @("$stage.zip", $setup)) {
            $artifacts[(Split-Path $artifact -Leaf)] = @{
                sha256 = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
            }
        }
        @{ version = $version; files = $artifacts } |
            ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8NoBOM -LiteralPath (Join-Path $out 'manifest.json')
    }
    Write-Host "Packaged $stage.zip and $setup"
} finally { Pop-Location }
