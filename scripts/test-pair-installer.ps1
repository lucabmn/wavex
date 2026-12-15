# Windows PowerShell smoke test. Use a disposable CLI double and no network,
# signed-in account, real pairing code, or installed copy of Wavex.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('wavex-pair-' + [guid]::NewGuid().ToString('N'))
$oldLocal = $env:LOCALAPPDATA
$installer = Join-Path $PSScriptRoot '..\edge\src\pair.ps1'
try {
    $env:LOCALAPPDATA = $root
    $assets = Join-Path $root 'assets'
    $bin = Join-Path $assets 'beta\4.0.0\engine'
    [void][IO.Directory]::CreateDirectory($bin)
    $log = Join-Path $root 'calls'
    $target = Join-Path $root 'Wavex\server\4.0.0\wavex.exe'
    Add-Type -TypeDefinition @'
using System;
using System.IO;
public static class PairStub {
    public static int Main(string[] args) {
        string path = Environment.GetEnvironmentVariable("LOCALAPPDATA");
        File.AppendAllText(Path.Combine(path, "calls"), String.Join(" ", args) + ";");
        return File.Exists(Path.Combine(path, "refuse")) ? 1 : 0;
    }
}
'@ -OutputAssembly (Join-Path $bin 'wavex.exe') -OutputType ConsoleApplication
    $zip = Join-Path $root 'windows.zip'
    Compress-Archive -LiteralPath (Join-Path $assets 'beta') -DestinationPath $zip
    $sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    $manifest = @{ version = '4.0.0'; files = @{ 'wavex-4.0.0-windows-x86_64.zip' = @{ sha256 = $sha } } }
    function Invoke-RestMethod($Uri) {
        if ($Uri -ne 'https://wavex.codes/releases/manifest.json') { throw "Unexpected URL $Uri" }
        return $manifest
    }
    function Invoke-WebRequest($Uri, [switch]$UseBasicParsing, $OutFile) {
        if ($Uri -ne 'https://wavex.codes/releases/wavex-4.0.0-windows-x86_64.zip') { throw "Unexpected URL $Uri" }
        Copy-Item -LiteralPath $zip -Destination $OutFile -Force
    }
    function Assert-WavexRefusal([string]$Reason) {
        try { & $installer }
        catch {
            if ($_.Exception.Message -like "*$Reason*") { return }
            throw
        }
        throw "Expected installer failure for $Reason"
    }
    $manifest.version = '3.0.1'
    Assert-WavexRefusal 'stable Wavex release'
    $manifest.version = '4.0.0'
    $manifest.files.'wavex-4.0.0-windows-x86_64.zip'.sha256 = '0' * 64
    Assert-WavexRefusal 'checksum mismatch'
    if (Test-Path -LiteralPath $target) { throw 'Installed unverified bytes' }
    $manifest.files.'wavex-4.0.0-windows-x86_64.zip'.sha256 = $sha
    [IO.File]::WriteAllText((Join-Path $root 'refuse'), '')
    Assert-WavexRefusal 'Pairing failed'
    if ([IO.File]::ReadAllText($log) -ne 'pair;') { throw 'Started a server before pairing' }
    Remove-Item -LiteralPath (Join-Path $root 'refuse')
    & $installer
    if ([IO.File]::ReadAllText($log) -ne 'pair;pair;headless;') { throw 'Wrong CLI calls' }
    [IO.File]::WriteAllText($target, 'existing file')
    Assert-WavexRefusal 'left untouched'
    if ([IO.File]::ReadAllText($target) -ne 'existing file') { throw 'Overwrote a different file' }
    Write-Host 'Windows installer tests passed.'
} finally {
    $env:LOCALAPPDATA = $oldLocal
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $resolved = (Resolve-Path -LiteralPath $root).Path
    if ((Split-Path $resolved -Parent) -eq $tempRoot -and (Split-Path $resolved -Leaf) -match '^wavex-pair-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
