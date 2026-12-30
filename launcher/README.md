<p align="center"><img src="marca/icones/red.png" alt="LeVIak" width="160"></p>

# LeVIak

O launcher do LeVIak para Windows: escolhe a qualidade, os ajustes, os perfis e os jogos salvos, abre o jogo com o
[motor](../engine) e mostra como foi cada partida. Está em português e em inglês, com quatro temas.

Não traz nenhum arquivo do jogo: é preciso ter a sua própria cópia autorizada.

## O que precisa

- Windows 11, um processador com AVX2 e uma placa AMD Radeon RX 6000 ou mais nova.
- O motor já compilado (veja o README dele).

## Compilar

Com [rustup](https://rustup.rs), o Visual Studio Build Tools ("Desenvolvimento para desktop com C++") e o PowerShell 7:

```powershell
pwsh scripts/compilar-windows.ps1
pwsh scripts/montar-windows.ps1 -Folder 'D:\Jogos\LeVIak'
```

O segundo comando junta o launcher e o motor (pasta `engine`, ao lado desta) numa pasta pronta para jogar. Antes, ponha em
`engine-dlls`, também ao lado, as DLL que o motor usa: `D3D12Core.dll`, `SDL3.dll` e as três `amd_fidelityfx_*_dx12.dll`.

## In English

LeVIak's launcher for Windows: quality levels, settings, profiles and saves, and a record of each session; it starts the
title with the [engine](../engine). No game file is included: you need your own authorised copy. Build with the two
commands above.

## Licença e créditos

GPL-3.0-or-later (`LICENSE`). O LeVIak é uma versão modificada de outros programas livres: quem são e o que veio de cada
um está em [`NOTICE.md`](NOTICE.md) e em [`THIRD-PARTY.md`](THIRD-PARTY.md).

O LeVIak não tem ligação com os donos do jogo nem com fabricantes de console, e não é aprovado por eles.
