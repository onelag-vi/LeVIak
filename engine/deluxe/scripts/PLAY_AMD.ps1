#requires -Version 7
<#
.SYNOPSIS
Starts the engine for the LeVIak launcher, or by hand, and stays until the title is closed.

.DESCRIPTION
Everything of the player's is in the folders given: the settings and saves in DataDirectory, what is prepared once in CacheDirectory, the logs
in LogDirectory\engine\logs. Nothing goes anywhere else. After LeVIak's own start script (GPL-3.0-or-later, see NOTICE.md).

A LEVIAK_* variable that is set already stays as it is. `Log: <file>` on the output names the run's log.
#>
[CmdletBinding()]
param(
    [string]$GameDirectory = $env:LEVIAK_GAME_DIR,
    [string]$DataDirectory,
    [string]$CacheDirectory,
    [string]$LogDirectory,
    [ValidateSet('', 'series-x', 'series-s')][string]$Console = '')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path $PSScriptRoot -Parent
$beside = Split-Path $root -Parent

function Stop-Start([string]$Why, [int]$Code) {
    Write-Host $Why
    exit $Code
}
function Set-Unset([string]$Name, [string]$Value) {
    if (-not [Environment]::GetEnvironmentVariable($Name)) { [Environment]::SetEnvironmentVariable($Name, $Value) }
}

$program = Join-Path $root 'leviak-engine.exe'
if (-not (Test-Path -LiteralPath $program -PathType Leaf)) { Stop-Start 'leviak-engine.exe is missing.' 30 }
if (-not $GameDirectory -or -not (Test-Path -LiteralPath (Join-Path $GameDirectory 'game_scarlett_master.exe') -PathType Leaf)) {
    Stop-Start 'game_scarlett_master.exe is not in the title folder.' 31
}
if (-not $DataDirectory) { $DataDirectory = Join-Path $beside 'saves' }
if (-not $CacheDirectory) { $CacheDirectory = Join-Path $beside 'cache\engine' }
if (-not $LogDirectory) { $LogDirectory = Join-Path $beside 'state\runs' }
$homeFolder = Join-Path $LogDirectory 'engine'
$logs = Join-Path $homeFolder 'logs'
$title = Join-Path $DataDirectory '7952987A'
try {
    foreach ($folder in $title, $CacheDirectory, $logs) { [void](New-Item -ItemType Directory -Force -Path $folder) }
    # A first start has the shipped settings; a file that is there is never changed.
    $settings = Join-Path $title 'settings.ini'
    # A power cut can leave nothing but noughts in it, which the engine neither reads nor changes: no setting would ever be kept again.
    if (Test-Path -LiteralPath $settings -PathType Leaf) {
        $bytes = [IO.File]::ReadAllBytes($settings)
        if ($bytes.Length -gt 0 -and -not ($bytes -ne 0)) { Move-Item -LiteralPath $settings -Destination "$settings.damaged" -Force }
    }
    if (-not (Test-Path -LiteralPath $settings -PathType Leaf)) { Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'default-settings.ini') -Destination $settings }
} catch { Stop-Start "The folders cannot be written: $_" 32 }

$env:LEVIAK_HOME = $homeFolder
$env:LEVIAK_DATA_DIR = $DataDirectory
$env:LEVIAK_CACHE_DIR = $CacheDirectory
$env:LEVIAK_GAME_DIR = $GameDirectory
if ($Console) { $env:LEVIAK_CONSOLE = $Console }
Set-Unset LEVIAK_ENGINE native
Set-Unset LEVIAK_FSR_PATH (Join-Path $root 'fsr')
Set-Unset LEVIAK_XESS_PATH (Join-Path $root 'xess')
Set-Unset LEVIAK_UPDATE_CHECK 0
# The launcher's page of keys writes bindings.ini, which this layout of the controls reads.
Set-Unset LEVIAK_PC_CONTROLS leviak
# The game's own photos, and the key's, go where the launcher shows them.
if ($env:LEVIAK_PHOTOS_DIR) { Set-Unset LEVIAK_SCREENSHOT_DIR $env:LEVIAK_PHOTOS_DIR }
# Without a mod that is turned on, no folder of mods is read, another program's neither.
$mods = $env:LEVIAK_MODS_DIR
$some = $mods -and (Test-Path -LiteralPath $mods -PathType Container) -and @(Get-ChildItem -LiteralPath $mods -File | Where-Object Extension -in '.dll', '.asi').Count
Set-Unset LEVIAK_NO_MODS $(if ($some) { '0' } else { '1' })

$began = Get-Date
Push-Location $root
try { & $program; $code = $LASTEXITCODE } finally { Pop-Location }

# The run's log: the title's own, or the start's where it did not come to one.
function Find-Log {
    $all = @(Get-ChildItem -LiteralPath $logs -Filter 'leviak-play-*.log' -File | Where-Object LastWriteTime -ge $began | Sort-Object LastWriteTime -Descending)
    $own = @($all | Where-Object Name -like '*-native.log')
    if ($own) { $own[0].FullName } elseif ($all) { $all[0].FullName }
}
$log = Find-Log
if ($log) { Write-Host "Log: $log" }

# The program goes once the title has begun, which runs on by itself from the folder `native` (one asked for in its menu starts another). This
# script stays until the last of them is closed: the launcher takes its end for the title's.
$folder = (Join-Path $root 'native') + '\'
function Get-Title { @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($folder, [StringComparison]::OrdinalIgnoreCase) -and $_.MainWindowHandle -ne 0 }) }
while ($code -eq 0) {
    $running = Get-Title
    # (Between one that restarts and the next there is none for some seconds.)
    if (-not $running) { Start-Sleep -Seconds 4; $running = Get-Title }
    if (-not $running) { break }
    foreach ($one in $running) {
        [void]$one.Handle
        $one.WaitForExit()
        if ($null -ne $one.ExitCode -and $one.ExitCode -ne 0) { $code = $one.ExitCode }
    }
}
Write-Host "exit $code"
exit $code
