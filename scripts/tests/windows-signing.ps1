# Extract the signer from the AST. Never load the packaging script or invoke a real signing tool.
$ErrorActionPreference = 'Stop'
$source = [IO.File]::ReadAllText((Join-Path $PSScriptRoot '../package-windows.ps1'))
$parseErrors = $null
$ast = [Management.Automation.Language.Parser]::ParseInput($source, [ref]$null, [ref]$parseErrors)
if ($parseErrors) { throw $parseErrors[0] }
$definition = $ast.Find({
    param($item)
    $item -is [Management.Automation.Language.FunctionDefinitionAst] -and $item.Name -eq 'Invoke-WavexSignature'
}, $true)
if (-not $definition) { throw 'Missing opt-in signer' }
. ([scriptblock]::Create($definition.Extent.Text))
$script:calls = @()
$script:fail = ''
function Invoke-SyntheticTool {
    $script:calls += ,$args
    $script:LASTEXITCODE = [int]($args[0] -eq $script:fail)
}
$path = 'staged folder [test] & more/wavex.exe'
$thumbprint = 'A' * 40
Invoke-WavexSignature $path '' '' 'Invoke-SyntheticTool'
if ($script:calls.Count) { throw 'Default signed something' }
Invoke-WavexSignature $path $thumbprint 'https://timestamp.invalid' 'Invoke-SyntheticTool'
if ($script:calls.Count -ne 2 -or
    ($script:calls[0] -join '|') -ne "sign|/sha1|$thumbprint|/fd|SHA256|/tr|https://timestamp.invalid|/td|SHA256|$path" -or
    ($script:calls[1] -join '|') -ne "verify|/pa|$path") { throw 'Unexpected signer arguments' }
$script:calls = @()
Invoke-WavexSignature $path $thumbprint '' 'Invoke-SyntheticTool'
if (($script:calls[0] -join '|') -ne "sign|/sha1|$thumbprint|/fd|SHA256|$path") { throw 'Unrequested timestamp' }
foreach ($failure in @('sign','verify','thumbprint','timestamp','missing')) {
    $script:fail = $failure
    $cert = if ($failure -eq 'thumbprint') { 'oops' } elseif ($failure -eq 'missing') { '' } else { $thumbprint }
    $url = if ($failure -eq 'timestamp') { 'bad' } else { 'https://timestamp.invalid' }
    $refused = $false
    try { Invoke-WavexSignature $path $cert $url 'Invoke-SyntheticTool' } catch { $refused = $true }
    if (-not $refused) { throw "Did not reject $failure" }
}
$position = 0
foreach ($part in @(
    'Copy-Item -LiteralPath $built -Destination',
    'Invoke-WavexSignature $stagedApp $SigningCertificateThumbprint $TimestampUrl',
    'Copy-Item -LiteralPath $ZgxEngine -Destination',
    'Invoke-WavexSignature $stagedEngine $SigningCertificateThumbprint $TimestampUrl',
    'Compress-Archive -Path',
    'Copy-Item -LiteralPath $stagedApp -Destination "$stage.exe"',
    '& $iscc',
    'Invoke-WavexSignature $setup $SigningCertificateThumbprint $TimestampUrl',
    'Get-FileHash -LiteralPath "$stage.exe"'
)) {
    $position = $source.IndexOf($part, $position, [StringComparison]::Ordinal)
    if ($position -lt 0) { throw "Missing or out of order: $part" }
}

# The desktop updater requires the zip's own checksum. Exercise only the
# manifest statement, substituting both hashing and the output sink.
$statement = $ast.Find({
    param($item)
    $item -is [Management.Automation.Language.IfStatementAst] -and $item.Extent.Text.Contains("'manifest.json'")
}, $true)
if (-not $statement) { throw 'Missing Windows manifest' }
& {
    $beta = $false
    $out = 'synthetic'
    $version = '9.8.7'
    $stage = "$out/wavex-$version-windows-x86_64"
    $setup = "$stage-setup.exe"
    $digests = @{ "$stage.exe" = 'A' * 64; "$stage.zip" = 'B' * 64; "$setup" = 'C' * 64 }
    function Get-FileHash($LiteralPath, $Algorithm) {
        if ($Algorithm -ne 'SHA256' -or -not $digests.ContainsKey($LiteralPath)) { throw "Unexpected hash request for $LiteralPath" }
        [pscustomobject]@{ Hash = $digests[$LiteralPath] }
    }
    function Set-Content($Encoding, $LiteralPath) {
        $script:manifest = $input | ConvertFrom-Json
    }
    . ([scriptblock]::Create($statement.Extent.Text))
    if ($script:manifest.version -ne $version) { throw 'Wrong manifest version' }
    foreach ($path in @("$stage.exe", "$stage.zip", $setup)) {
        $file = Split-Path $path -Leaf
        if ($script:manifest.files.$file.sha256 -cne $digests[$path].ToLowerInvariant()) {
            throw "Missing or incorrect SHA256 for $file"
        }
    }
}
Write-Output 'OK - unsigned, signed, optional timestamp, five refusal cases, package ordering and three manifest digests'
