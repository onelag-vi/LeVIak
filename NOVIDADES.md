# Novidades

## v0.2.1 (30 de dezembro de 2026)

- **As versões novas agora vêm do GitHub.** Se ele não responder, o launcher usa a página de reserva, com os mesmos pacotes. Nos dois
  lugares, só instala o que tem a assinatura do projeto.

O motor é o mesmo da v0.2, com o número novo.

## v0.2 (30 de dezembro de 2026)

Esta versão mexe só no launcher. O motor é o mesmo da v0.1, com o número novo.

- **Ficha da versão** no canto da janela: mostra a versão instalada, avisa quando sai uma nova e abre a página das novidades.
- **Botão do Discord** na tela inicial, ao lado de "Arquivos".
- **Telas alinhadas:** a mesma margem dos dois lados e embaixo em todas elas.
- **Ajustes em tela cheia** usam a largura da tela, em vez de ficar no meio.
- **Janela pequena:** a linha de baixo da tela inicial cabe inteira.
- **Atualização** também funciona quando o launcher é aberto por outro programa. Antes, em alguns casos, o pacote não chegava a ser baixado.

## v0.1 (30 de dezembro de 2026)

A primeira versão. Sobre os programas de que o LeVIak parte (veja [`NOTICE.md`](NOTICE.md)), ela traz:

**Imagem**

- Sombras das lâmpadas por ray tracing, sem dentes nem blocos.
- Faróis e lanternas dos carros lisos em placas AMD, sem granulado.
- Árvores distantes com as cores certas.

**Desempenho e memória da placa**

- Os cálculos de ray tracing usam uma só área de trabalho, e o que não é mais usado sai da placa mais cedo.
- As texturas distantes voltam à qualidade cheia assim que há espaço.

**Estabilidade**

- O jogo não pede mais ossos que um personagem não tem, uma causa de fechamento.
- Os cronômetros do jogo não perdem mais a fração de milissegundo.

**Launcher e menus**

- Tela inicial própria, quatro temas, português e inglês.
- Atualização pelo próprio launcher: avisa quando sai uma versão nova e troca o launcher e o motor juntos, só com a assinatura do projeto.
- Salvamento rápido (F5), conquistas com aviso na tela, saída pelo menu de pausa e pelo F10.
- Registro de cada partida, com quadros por segundo e uso da placa.

**O que falta**

- Só foi testada numa RX 9070 XT.
- Em áreas densas da cidade, depois de horas de jogo, as texturas distantes podem perder detalhe por um tempo.
