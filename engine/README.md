# LeVIak: o motor

O programa que roda o jogo no Windows, em placas AMD Radeon, com Direct3D 12. O [launcher](../launcher) é quem o abre.
Não traz nenhum arquivo do jogo: é preciso ter a sua própria cópia autorizada. Parte dos programas de `shaders/replace` foi feita a
partir da tradução dos programas gráficos do próprio jogo, modificada.

## O que precisa

- Windows 11 de 64 bits e uma AMD Radeon com ray tracing (RX 6000 ou mais nova), com o Resizable BAR ligado.
- Um processador com AVX2, BMI1/2 e FMA.

## Compilar

Com [rustup](https://rustup.rs), o Visual Studio Build Tools ("Desenvolvimento para desktop com C++"), o Windows SDK e o
PowerShell 7:

```powershell
pwsh scripts/compilar-motor.ps1
```

São duas partes: a biblioteca que roda o jogo (`native`) e o programa que a leva dentro. O programa sai em `build/programa`. As DLL de
terceiros que ele usa (DirectX Agility SDK, AMD FidelityFX, SDL3) não estão aqui: baixe de quem as faz e ponha na pasta `engine-dlls`,
ao lado desta. Os testes: `cargo test --workspace`, aqui e em `native`. `docs/environment-variables.md` lista as opções.

## In English

The program that runs the title on Windows, on AMD Radeon cards, with Direct3D 12; the [launcher](../launcher) starts it.
No game file is included: you need your own authorised copy. Some of the programs in `shaders/replace` were made from the
translation of the title's own, changed. Build with the commands above; the third-party DLLs come from
their makers.

## Licença e créditos

GPL-3.0-only (`LICENSE`). O motor é uma versão modificada de outros programas livres: quem são e o que veio de cada um, arquivo
por arquivo, está em [`NOTICE.md`](NOTICE.md) e em [`CREDITS.md`](CREDITS.md). As licenças do código ligado a ele estão em
[`deluxe/THIRD_PARTY_NOTICES.txt`](deluxe/THIRD_PARTY_NOTICES.txt) e em `deluxe/licenses/`.

O LeVIak não tem ligação com os donos do jogo nem com fabricantes de console, e não é aprovado por eles.
