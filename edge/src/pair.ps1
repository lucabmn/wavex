# Pair a personal Windows x64 runner. Run as the user who will use Wavex.
# The one-time code goes directly to the CLI prompt, never to this script.
& {
    $ErrorActionPreference = 'Stop'
    if ($env:OS -ne 'Windows_NT' -or ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -and $env:PROCESSOR_ARCHITEW6432 -ne 'AMD64')) {
        throw 'This installer requires Windows x64.'
    }
    $base = 'https://wavex.codes/releases'
    $release = Invoke-RestMethod -Uri "$base/manifest.json" -ErrorAction Stop
    $version = [string]$release.version
    if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+\z' -or [version]$version -lt [version]'4.0.0') {
        throw 'A stable Wavex release with Windows pairing (4.0.0 or newer) is required.'
    }
    $name = "wavex-$version-windows-x86_64.zip"
    $expected = [string]$release.files.$name.sha256
    if ($expected -notmatch '^[a-fA-F0-9]{64}\z') { throw 'No Windows archive checksum in release manifest.' }
    $dir = Join-Path $env:LOCALAPPDATA "Wavex\server\$version"
    $exe = Join-Path $dir 'wavex.exe'
    $tmp = [IO.Path]::GetTempFileName()
    try {
        Write-Host "Downloading Wavex $version for Windows..."
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest -Uri "$base/$name" -UseBasicParsing -OutFile $tmp
        if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $expected) {
            throw 'Windows archive checksum mismatch. No program was started.'
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $archive = [IO.Compression.ZipFile]::OpenRead($tmp)
        try {
            # Extract only the console engine. Never launch the GUI or unpack
            # arbitrary archive paths into an existing installation.
            $entry = @($archive.Entries | Where-Object { $_.FullName.Replace('\', '/') -ceq "beta/$version/engine/wavex.exe" })
            if ($entry.Count -ne 1 -or $entry[0].Length -eq 0) { throw 'Expected one Wavex engine in the Windows release.' }
            [void][IO.Directory]::CreateDirectory($dir)
            if (Test-Path -LiteralPath $exe) {
                $stream = $entry[0].Open()
                try { $digest = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
                finally { $stream.Dispose() }
                if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $digest) {
                    throw "A different file already exists at $exe. It was left untouched."
                }
            } else {
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry[0], $exe, $false)
            }
        } finally { $archive.Dispose() }
    } finally { Remove-Item -LiteralPath $tmp -Force }
    & $exe pair
    if ($LASTEXITCODE -ne 0) { throw 'Pairing failed. No server was started.' }
    Write-Host "Keep this terminal open. To start it again, run:"
    Write-Host ('& "$env:LOCALAPPDATA\Wavex\server\' + $version + '\wavex.exe" headless')
    & $exe headless
    if ($LASTEXITCODE -ne 0) { throw 'The Wavex engine exited with an error.' }
}
