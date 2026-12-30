#requires -Version 7
<#
.SYNOPSIS
Builds the launcher for others: the program names no folder of the PC it was built on.

.DESCRIPTION
A plain `cargo build` leaves in the program the full path of each source file, the Windows user's folder included. Here they
become /source, /cargo and /rustup, as the engine's scripts\BUILD_AMD.ps1 does. The program is target\quick\leviak.exe,
where montar-windows.ps1 looks for it.

.EXAMPLE
pwsh scripts\compilar-windows.ps1
#>
param([string]$TargetDir, [switch]$Offline)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path $PSScriptRoot -Parent
$user = [Environment]::GetFolderPath('UserProfile')
$cargo = $env:CARGO_HOME ? $env:CARGO_HOME : (Join-Path $user '.cargo')
$rustup = $env:RUSTUP_HOME ? $env:RUSTUP_HOME : (Join-Path $user '.rustup')
# The last that fits a path wins: the most particular folder goes last.
$flags = "$user=/home", "$rustup=/rustup", "$cargo=/cargo", "$root=/source" | ForEach-Object { "--remap-path-prefix=$_" }
# Encoded, not RUSTFLAGS: a folder may have spaces in its name.
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
$env:LEVIAK_NEUTRAL = '1'
$options = @('build', '--profile', 'quick', '-p', 'leviak', '--manifest-path', (Join-Path $root 'Cargo.toml'))
if ($TargetDir) { $options += '--target-dir', $TargetDir }
if ($Offline) { $options += '--offline' }
Push-Location $root
try { & cargo @options; if ($LASTEXITCODE) { throw "cargo ended with $LASTEXITCODE" } }
finally { Pop-Location; Remove-Item Env:CARGO_ENCODED_RUSTFLAGS, Env:LEVIAK_NEUTRAL }
