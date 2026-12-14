param(
    [string]$Setup,
    [switch]$Force
)
$ErrorActionPreference = 'Stop'
if (-not $env:CI -and -not $Force) {
    throw 'This test installs and uninstalls Wavex for the current user; pass -Force to run it outside CI'
}
if (-not $Setup) {
    $Setup = Get-ChildItem (Join-Path $PSScriptRoot '../target/package') -Filter 'wavex-*-windows-*-setup.exe' |
        Select-Object -First 1 -ExpandProperty FullName
}
if (-not $Setup) { throw 'No wavex-*-setup.exe under target/package' }
$Setup = (Resolve-Path -LiteralPath $Setup).Path
$match = [regex]::Match((Split-Path $Setup -Leaf), '\Awavex-(\d+\.\d+\.\d+)-windows-[a-z0-9_]+-setup\.exe\z')
if (-not $match.Success) { throw "Unexpected installer name: $Setup" }
$version = $match.Groups[1].Value
# The AppId of dist/windows/wavex.iss.
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{42D40DA0-832C-4E90-9AA4-FE1FB6682BDF}_is1'
$protocolKey = 'HKCU:\Software\Classes\wavex'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Wavex.lnk'
# What the desktop app's installer adds: the start at sign-in, and who its toasts are from.
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runApprovedKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$appId = 'codes.wavex.app'
$toastKey = "HKCU:\Software\Classes\AppUserModelId\$appId"

function Get-Value([string]$Key, [string]$Name) {
    if (-not (Test-Path -LiteralPath $Key)) { return $null }
    (Get-Item -LiteralPath $Key).GetValue($Name, $null)
}

# This installs over, and then removes, whatever Wavex this user has: never on a profile that has one.
if (Test-Path -LiteralPath $uninstallKey) { throw 'Wavex is installed for this user; this test would replace it and then remove it' }
if ($null -ne (Get-Value $runKey 'Wavex')) { throw 'Wavex already starts at sign-in for this user; this test would remove that' }
$root = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
$dir = Join-Path $root "wavex installer test $([guid]::NewGuid().ToString('N'))"

function Invoke-Checked([string]$File, [string[]]$Arguments, [string]$What) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "$What exited with $($process.ExitCode)" }
}

function Wait-Until([scriptblock]$Condition, [string]$What) {
    $deadline = (Get-Date).AddSeconds(90)
    while (-not (& $Condition)) {
        if ((Get-Date) -gt $deadline) { throw "Timed out waiting for $What" }
        Start-Sleep -Milliseconds 250
    }
}

$log = Join-Path $root 'wavex-setup.log'
Invoke-Checked $Setup @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=`"$dir`"", "/LOG=`"$log`"") 'Setup'
$exe = Join-Path $dir 'wavex.exe'
foreach ($file in @('wavex.exe', 'wavex-update.json', 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'licenses/fonts', 'unins000.exe')) {
    if (-not (Test-Path -LiteralPath (Join-Path $dir $file))) { throw "Installed file missing: $file" }
}
Write-Output 'PASS: installed files'

$config = Get-Content -Raw -LiteralPath (Join-Path $dir 'wavex-update.json') | ConvertFrom-Json
if (-not $config.releases_url.StartsWith('https://')) { throw "Unexpected update feed: $($config.releases_url)" }
Write-Output 'PASS: update-managed install'

$info = New-Object Diagnostics.ProcessStartInfo
$info.FileName = $exe
$info.Arguments = '--version'
$info.UseShellExecute = $false
$info.CreateNoWindow = $true
$info.RedirectStandardOutput = $true
$info.RedirectStandardError = $true
$process = [Diagnostics.Process]::Start($info)
try {
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $null = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(10000)) { $process.Kill(); throw 'Installed version probe timed out' }
    if ($process.ExitCode -ne 0 -or $stdout.Result.Trim() -ne "wavex $version") {
        throw "Installed executable reports '$($stdout.Result.Trim())', expected 'wavex $version'"
    }
} finally { $process.Dispose() }
Write-Output "PASS: installed executable is $version"

$entry = Get-ItemProperty -LiteralPath $uninstallKey
if ($entry.DisplayVersion -ne $version) { throw "DisplayVersion is '$($entry.DisplayVersion)', expected '$version'" }
if ($entry.DisplayName -ne 'Wavex') { throw "DisplayName is '$($entry.DisplayName)'" }
$installed = [IO.Path]::GetFullPath($entry.InstallLocation).TrimEnd('\')
if ($installed -ne [IO.Path]::GetFullPath($dir).TrimEnd('\')) { throw "InstallLocation is '$installed'" }
$command = (Get-ItemProperty -LiteralPath "$protocolKey\shell\open\command").'(default)'
if ($command -ne "`"$exe`" `"%1`"") { throw "wavex:// handler is '$command'" }
if (-not (Test-Path -LiteralPath $shortcut)) { throw "Start menu shortcut missing: $shortcut" }
Write-Output 'PASS: uninstall entry, wavex:// handler, Start menu shortcut'

# The desktop app's package has its version folder beside the executable; the command-line package has none.
$desktop = Test-Path -LiteralPath (Join-Path $dir 'beta')
$starts = Get-Value $runKey 'Wavex'
if ($desktop) {
    # A first install has the start at sign-in checked, and a silent one takes the defaults.
    if ($starts -ne "`"$exe`" --background") { throw "The start at sign-in is '$starts'" }
    $picture = Join-Path $dir 'wavex.png'
    if (-not (Test-Path -LiteralPath $picture)) { throw 'The toast picture is missing: wavex.png' }
    if ((Get-Value $toastKey 'DisplayName') -ne 'Wavex') { throw "Toasts are from '$(Get-Value $toastKey 'DisplayName')'" }
    if ((Get-Value $toastKey 'IconUri') -ne $picture) { throw "The toast picture is '$(Get-Value $toastKey 'IconUri')'" }
    $shell = New-Object -ComObject Shell.Application
    $link = $shell.Namespace((Split-Path $shortcut)).ParseName((Split-Path $shortcut -Leaf))
    $linkId = $link.ExtendedProperty('System.AppUserModel.ID')
    if ($linkId -ne $appId) { throw "The Start menu shortcut's AppUserModelID is '$linkId', expected '$appId'" }
    Write-Output 'PASS: start at sign-in, toast identity on the shortcut and in the registry'

    # The uninstaller takes the start at sign-in away by name, so one the person turned off in Windows' own list, or
    # on again in Wavex after the install, goes too. Both are written here as Windows and Wavex write them.
    if (-not (Test-Path -LiteralPath $runApprovedKey)) { New-Item -Path $runApprovedKey -Force | Out-Null }
    Set-ItemProperty -LiteralPath $runApprovedKey -Name 'Wavex' -Type Binary -Value ([byte[]](3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))
    Set-ItemProperty -LiteralPath $runKey -Name 'Wavex' -Type String -Value "`"$exe`" --background"
} else {
    if ($null -ne $starts) { throw "The command-line package starts at sign-in: '$starts'" }
    Write-Output 'PASS: the command-line package starts nothing at sign-in'
}

Set-Content -LiteralPath (Join-Path $dir 'wavex.exe.old') -Value 'previous image'
New-Item -ItemType Directory -Path (Join-Path $dir '.wavex-update-test') | Out-Null
Set-Content -LiteralPath (Join-Path $dir '.wavex-update-test/wavex.exe') -Value 'staged'

Invoke-Checked (Join-Path $dir 'unins000.exe') @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') 'Uninstall'
Wait-Until { -not (Test-Path -LiteralPath $uninstallKey) } 'the uninstall entry to disappear'
Wait-Until { -not (Test-Path -LiteralPath $exe) } 'wavex.exe to be removed'
foreach ($leftover in @('wavex.exe.old', '.wavex-update-test', 'wavex-update.json', 'licenses')) {
    Wait-Until { -not (Test-Path -LiteralPath (Join-Path $dir $leftover)) } "$leftover to be removed"
}
if (Test-Path -LiteralPath $protocolKey) { throw 'wavex:// handler survived uninstall' }
if (Test-Path -LiteralPath $shortcut) { throw 'Start menu shortcut survived uninstall' }
if ($null -ne (Get-Value $runKey 'Wavex')) { throw 'The start at sign-in survived uninstall' }
if ($null -ne (Get-Value $runApprovedKey 'Wavex')) { throw "Windows' mark for the start at sign-in survived uninstall" }
if ($desktop -and (Test-Path -LiteralPath $toastKey)) { throw 'The toast identity survived uninstall' }
Write-Output 'PASS: uninstall removes the install, update leftovers, and registrations'
