#requires -Version 7
<#
.SYNOPSIS
Builds LeVIak's engine: first the title's library (native\), then the program that carries it.

.DESCRIPTION
The program is build\programa\x86_64-pc-windows-msvc\release\leviak.exe, where the launcher's montar-windows.ps1 looks for it. It
names no folder of the PC it was built on. -Dlls is the folder with Microsoft's D3D12Core.dll (DirectX Agility SDK).

.EXAMPLE
pwsh engine\scripts\compilar-motor.ps1
#>
param(
    [string]$Dlls = (Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) 'engine-dlls'),
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path $PSScriptRoot -Parent
if (!(Test-Path -LiteralPath (Join-Path $Dlls 'D3D12Core.dll') -PathType Leaf)) { throw "D3D12Core.dll is not in $Dlls" }
$dxc = $env:DXC
if (!$dxc) {
    $dxc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\dxc.exe" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName
}
if (!$dxc) { throw 'dxc.exe was not found: install the Windows SDK.' }

$user = [Environment]::GetFolderPath('UserProfile')
$cargo = $env:CARGO_HOME ? $env:CARGO_HOME : (Join-Path $user '.cargo')
$rustup = $env:RUSTUP_HOME ? $env:RUSTUP_HOME : (Join-Path $user '.rustup')
# The last that fits a path wins: the most particular folder goes last.
$flags = @('-C', 'target-cpu=x86-64-v3') + ("$user=/home", "$rustup=/rustup", "$cargo=/cargo", "$root=/source" | ForEach-Object { "--remap-path-prefix=$_" })
$target = 'x86_64-pc-windows-msvc'
$set = @{
    # Encoded, not RUSTFLAGS: a folder may have spaces in its name.
    CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    DXC = $dxc
    LEVIAK_NATIVE_DIR = Join-Path $root "build\native\$target\release"
    LEVIAK_D3D12_DIR = $Dlls
}
if (!$env:LEVIAK_COMMIT) {
    $brand = Get-Content -LiteralPath (Join-Path (Split-Path $root -Parent) 'launcher\marca\marca.json') -Raw | ConvertFrom-Json
    $set.LEVIAK_COMMIT = 'v' + ($brand.versao -replace '^(\d+\.\d+)\.0$', '$1')
}
$before = @{}
foreach ($name in $set.Keys) { $before[$name] = [Environment]::GetEnvironmentVariable($name); [Environment]::SetEnvironmentVariable($name, $set[$name]) }
try {
    foreach ($part in @{ at = "$root\native"; package = 'leviak-native'; to = 'native' }, @{ at = $root; package = 'leviak'; to = 'programa' }) {
        Push-Location -LiteralPath $part.at
        try {
            $options = @('build', '--release', '--locked', '-p', $part.package, '--target', $target, '--target-dir', (Join-Path $root "build\$($part.to)"))
            if ($Offline) { $options += '--offline' }
            & cargo @options
            if ($LASTEXITCODE) { throw "cargo ended with $LASTEXITCODE" }
        }
        finally { Pop-Location }
    }
}
finally { foreach ($name in $set.Keys) { [Environment]::SetEnvironmentVariable($name, $before[$name]) } }
Get-Item -LiteralPath (Join-Path $root "build\programa\$target\release\leviak.exe")
