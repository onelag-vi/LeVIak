<p align="center"><img src="launcher/marca/icones/red.png" alt="LeVIak" width="160"></p>

# LeVIak v0.3.1

Roda, no Windows, o jogo de Xbox Series X|S que você já tem, em placas **AMD Radeon**, com Direct3D 12. São duas partes:

- [`launcher`](launcher): escolhe a qualidade, os ajustes, os perfis e os jogos salvos, abre o jogo e mostra como foi cada partida.
- [`engine`](engine): o motor, o programa que roda o jogo.

Dúvidas, ajuda e novidades: [Discord do LeVIak](https://discord.gg/QxQKeqNNUE).

**Os arquivos do jogo não estão aqui.** É preciso ter a sua própria cópia autorizada; o LeVIak não baixa o jogo nem diz onde encontrá-lo.
Parte dos programas gráficos do motor ([`engine/shaders/replace`](engine/shaders/replace)) foi feita a partir dos programas do próprio jogo,
traduzidos e modificados.

> É uma versão inicial, testada num só computador: Radeon RX 9070 XT, Ryzen 7 5800X, 32 GB de memória, Windows 11, tela 4K.
> Em outras placas pode falhar.

## O que tem

- Níveis de qualidade prontos, até o Ultra em 4K, com sombras das lâmpadas por ray tracing.
- FSR da AMD para ampliar a imagem e para gerar quadros.
- Mapa do mundo com os prédios em 3D, no launcher e dentro do jogo: onde você está, lojas, colecionáveis e segredos.
- Salvamento rápido, conquistas, painel de desempenho e perfis de jogos salvos.
- Menus e launcher em português e em inglês, com quatro temas de cor.

As novidades de cada versão estão em [`NOVIDADES.md`](NOVIDADES.md).

## O que precisa

- Windows 11 de 64 bits, com o driver da AMD atualizado e o Resizable BAR (Smart Access Memory) ligado.
- Uma AMD Radeon com ray tracing (RX 6000 ou mais nova); 16 GB de memória de vídeo para o Ultra em 4K.
- Um processador com AVX2 e 32 GB de memória. Com 16 GB use 1080p: ali o jogo reserva uns 14 GB, somando a RAM e a memória virtual (em 4K, até 24 GB). Deixe a memória virtual do Windows no automático ou em 32 GB.
- O [Visual C++ Redistributable x64](https://aka.ms/vs/17/release/vc_redist.x64.exe).

## Instalar

Baixe o pacote na página de [versões](https://github.com/onelag-vi/LeVIak/releases) e siga o [`LEIA-ME.md`](LEIA-ME.md). Depois disso o
próprio launcher procura as versões novas lá e, se você mandar, atualiza o launcher e o motor juntos. Só instala o que tem a assinatura
do projeto. Se o GitHub não responder, ele usa a [reserva](https://git.gtahub.pk/Onelag/LeVIak), que tem o mesmo código e os mesmos pacotes.

## Como compilar

Com o [rustup](https://rustup.rs), o Visual Studio Build Tools ("Desenvolvimento para desktop com C++") e o Windows SDK instalados:

1. Crie a pasta `engine-dlls` aqui e ponha nela, de quem as faz: `D3D12Core.dll` (DirectX Agility SDK), `SDL3.dll` e as três
   `amd_fidelityfx_*_dx12.dll` (AMD FidelityFX SDK 2.4.0). O último comando confere se são as certas.
2. No PowerShell 7:

```powershell
pwsh engine/scripts/compilar-motor.ps1
pwsh launcher/scripts/compilar-windows.ps1
pwsh launcher/scripts/montar-windows.ps1 -Folder 'D:\Jogos\LeVIak'
```

Depois abra `LeVIak.exe` na pasta escolhida e mostre onde está a sua cópia do jogo. A primeira abertura prepara os gráficos e
demora bastante (cerca de 30 minutos num Ryzen 7 5800X, mais em processadores menores); as seguintes são rápidas.

## Teclas

| Tecla | O que faz |
|---|---|
| F10 | Menu do LeVIak; o mapa fica na página "Jogo" |
| F1 | O mesmo menu, com todas as opções |
| F5 | Salvamento rápido |
| F9 | Painel de desempenho |
| End | Foto da tela |

## In English

LeVIak runs, on Windows and on AMD Radeon cards, the Xbox Series X|S title you already own, with Direct3D 12: a launcher and an
engine. No game file is included and none is offered: you need your own authorised copy. Some of the engine's graphics programs
(`engine/shaders/replace`) were made from the title's own, translated and changed. This is an early version, tested on one PC only (RX 9070 XT, Ryzen 7 5800X, Windows 11). To build it, put the makers' DLLs named above in `engine-dlls` and run the three
commands above.

## Licença e créditos

Software livre, sob a GNU GPL, versão 3 ([`LICENSE`](LICENSE)). O LeVIak é uma versão modificada de outros programas livres: quem são
e o que veio de cada um está em [`NOTICE.md`](NOTICE.md).

O LeVIak não tem ligação com os donos do jogo, com a AMD nem com a Microsoft, e não é aprovado por eles.
