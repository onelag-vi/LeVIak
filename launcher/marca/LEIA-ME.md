# LeVIak: a marca do projeto

O nome vem de Leviatã, com o "VI" do jogo em destaque. A cena é uma lua grande no mar, com fragmentos em volta, e o
LeVIatan saindo da água na frente dela, com linhas de luz pelo corpo.

São quatro temas, com o mesmo desenho e cores próprias: **vermelho** (o padrão), **neon**, **ciano** e **Brasil**
(verde e amarelo). O tema escolhido no
launcher vale também para os menus do jogo (F10, F9 e a tela de carregamento).

## O que há aqui

- `marca.json`: a versão, a página de onde vêm as atualizações e a chave pública que confere a assinatura delas, o nome, o título da janela do jogo, o aplicativo e a imagem do Discord (um endereço público; vazio não
  mostra imagem) e as cores da interface em cada tema.
- `leviata.json`: o desenho do LeVIatan e da cena, forma por forma, e as cores e os brilhos dele em cada tema.
- `icones/`: o ícone de cada tema (`red`, `neon`, `cyan`, `brazil`) e a versão simplificada (`-pequeno`), para 32 pixels ou menos.
- `abertura/`: a cena inteira de cada tema numa imagem só. O jogo a mostra enquanto abre.
- `folha.png`: a marca toda numa imagem.

| Cor | Vermelho | Neon | Ciano | Brasil | Onde aparece |
|---|---|---|---|---|---|
| `destaque` | `#ff1c42` | `#ff2b79` | `#01ecfa` | `#23c55e` | botões e o que está escolhido |
| `destaque_em_texto` | `#ff7088` | `#ff7fb0` | `#5ce9f4` | `#ffe15c` | texto na cor do tema |
| `segunda` | `#ff1c42` | `#26d4ec` | `#01ecfa` | `#ffdb1f` | a segunda cor de linhas e brilhos |
| `fundo` | `#0a0d13` | `#0d0e22` | `#07130d` | fundo das páginas |
| `cartao` | `#10171e` | `#15162e` | `#0d1d15` | cartões |
| `titulo` | `#f3fbff` | `#f3f8ff` | `#f4fff7` | textos |

O nome se escreve **LeVIak**: só o L, o V e o I são maiúsculos.

## Como mudar

1. Nome ou cores da interface: edite `marca.json`. Cores do desenho: edite `leviata.json`. Depois rode
   `python scripts/desenhar-cena.py`, que redesenha a cena, o nome, os ícones e a abertura dos quatro temas.
2. `python scripts/aplicar-marca.py ..\leviak-engine` leva tudo para os dois projetos.
3. Compile o motor (`scripts\BUILD_AMD.ps1`, na pasta dele) e o launcher (`cargo build --profile quick -p leviak`).
4. `pwsh scripts\montar-windows.ps1 -Folder ..\LeVIak` monta a pasta de jogar.

A cena fica em `crates/leviak-gui/assets/brand`, uma pasta por tema e um arquivo por camada (lua, fragmentos, LeVIatan,
linhas de luz, olho, rochas): é o que permite ao launcher acender o olho e as linhas na abertura. A abertura em si está em
`crates/leviak-gui/ui/app.slint` (`HomePage`), com os tempos em `kit.slint` (`Motion`).

O ícone do programa, na barra de tarefas e no Explorador, é sempre o do tema vermelho; o da janela aberta segue o tema.

Os créditos dos projetos de origem (`NOTICE.md`, `LICENSE`, `THIRD-PARTY.md`) não fazem parte da marca e ficam como estão:
a GPL-3.0, sob a qual os dois são distribuídos, exige que continuem ali. Pelo mesmo motivo, os textos que dizem para quem
os dados vão e quem cuida do catálogo de mods continuam citando o LeVIak.
