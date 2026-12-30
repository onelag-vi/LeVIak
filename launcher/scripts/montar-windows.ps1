#requires -Version 7
<#
.SYNOPSIS
Puts the launcher and its engine together in one folder, ready to play.

.DESCRIPTION
The folder holds the launcher (LeVIak.exe: the name is marca\marca.json's), engine\ (leviak-engine, built from source, with the DLLs of its makers) and everything the
player owns: config\, saves\, cache\, state\, mods\ and photos\. A folder that is there already keeps all of that: only
the launcher and engine\ are replaced. What the engine made on this PC (engine\native) stays too: it makes anew by itself what a new one needs.

.EXAMPLE
pwsh scripts\montar-windows.ps1 -Folder 'D:\Jogos\LeVIak'
#>
param(
    [Parameter(Mandatory)][string]$Folder,
    # victory-bogdy's source.
    [string]$EngineSource = (Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) 'engine'),
    # The program built from it: its native library first (native\, package leviak-native), then package leviak, which carries that one inside.
    [string]$EngineProgram = (Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) 'engine\build\programa\x86_64-pc-windows-msvc\release\leviak.exe'),
    # D3D12Core.dll, SDL3.dll and AMD's FidelityFX DLLs, each checked against the hashes the engine's source pins.
    [string]$EngineDlls = (Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) 'engine-dlls'),
    [string]$Launcher = (Join-Path (Split-Path $PSScriptRoot -Parent) 'target\quick\leviak.exe')
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$brand = Get-Content -LiteralPath (Join-Path (Split-Path $PSScriptRoot -Parent) 'marca\marca.json') -Raw | ConvertFrom-Json
$name = $brand.nome
# What the launcher was called before: it leaves the folder when the new one comes in.
$before = @('LeVIak') | Where-Object { $_ -ne $name }

$running = Get-Process -Name (@('leviak-engine', $name) + $before) -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($Folder, [StringComparison]::OrdinalIgnoreCase) }
if ($running) { throw "Close $name and the title first: $($running.Name -join ', ')" }
if (!(Test-Path -LiteralPath $Launcher -PathType Leaf)) { throw "The launcher is not built: $Launcher" }
if (!(Test-Path -LiteralPath $EngineProgram -PathType Leaf)) { throw "The engine is not built: $EngineProgram" }
# The makers' own files, as they came (victory-bogdy's scripts\CHECK_DEPS_AMD.ps1 pins the same).
$made = [ordered]@{
    'SDL3.dll' = '6CFFCF8ABEA2D0368AC7685E1E9BDF02A4F8D02BC33F623801F5898DE70C9AA1'
    'D3D12\D3D12Core.dll' = '70A6D47D335B4A15180544C01A35B84474522A369DC582D85FE057313A3AEAA0'
    'fsr\amd_fidelityfx_loader_dx12.dll' = 'E2191D3C0828BE45EB8AFFD4E3EC0378F2293ADC345B772A7170EDCF3B021ECB'
    'fsr\amd_fidelityfx_upscaler_dx12.dll' = 'AAD4FCCCCB29084A655F9A4F9F613BD22C8C03FB4A0F8840148CC6543B4CCACE'
    'fsr\amd_fidelityfx_framegeneration_dx12.dll' = 'E6843252F58B0341A0D80F6A20BC0D840643EE95BC48C22CAC08745344577BB6'
}
foreach ($file in $made.Keys) {
    if ((Get-FileHash -LiteralPath (Join-Path $EngineDlls (Split-Path $file -Leaf)) -Algorithm SHA256).Hash -ne $made[$file]) { throw "Not the file the engine was made for: $file" }
}

# The engine goes together beside the old one and takes its place only when it is whole.
$new = Join-Path $Folder 'engine.new'
$engine = Join-Path $Folder 'engine'
if (Test-Path -LiteralPath $new) { Remove-Item -LiteralPath $new -Recurse -Force }
New-Item -ItemType Directory -Force $new, "$new\scripts", "$new\D3D12", "$new\fsr" | Out-Null
Copy-Item -LiteralPath $EngineProgram "$new\leviak-engine.exe"
foreach ($file in $made.Keys) { Copy-Item -LiteralPath (Join-Path $EngineDlls (Split-Path $file -Leaf)) (Join-Path $new $file) }
foreach ($script in 'PLAY_AMD.ps1', 'default-settings.ini', 'settings.schema.json') { Copy-Item -LiteralPath "$EngineSource\deluxe\scripts\$script" "$new\scripts" }
foreach ($text in 'LICENSE', 'NOTICE.md', 'THIRD_PARTY_NOTICES.txt') { Copy-Item -LiteralPath "$EngineSource\deluxe\$text" $new }
Copy-Item -LiteralPath "$EngineSource\deluxe\licenses" "$new\licenses" -Recurse
[ordered]@{
    commit = if ($at = git -C $EngineSource rev-parse --short HEAD 2>$null) { $at } else { "v$($brand.versao)" }
    sha256 = (Get-FileHash -LiteralPath $EngineProgram -Algorithm SHA256).Hash.ToLowerInvariant()
    built  = (Get-Item -LiteralPath $EngineProgram).LastWriteTime.ToString('o')
} | ConvertTo-Json | Set-Content -LiteralPath "$new\build-info.json"

if (Test-Path -LiteralPath "$engine\native") { Move-Item -LiteralPath "$engine\native" "$new\native" }
if (Test-Path -LiteralPath $engine) { Remove-Item -LiteralPath $engine -Recurse -Force }
Move-Item -LiteralPath $new $engine
Copy-Item -LiteralPath $Launcher (Join-Path $Folder "$name.exe") -Force
foreach ($old in $before) { Remove-Item -LiteralPath (Join-Path $Folder "$old.exe") -Force -ErrorAction SilentlyContinue }
Copy-Item -LiteralPath (Join-Path (Split-Path $PSScriptRoot -Parent) 'LICENSE') $Folder -Force
"${name}: $Folder"
"Engine:  $((Get-Content -LiteralPath "$engine\build-info.json" -Raw | ConvertFrom-Json).commit)"
