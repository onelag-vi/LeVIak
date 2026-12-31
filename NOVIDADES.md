# Novidades

## v0.2.2 (30 de dezembro de 2026)

**Primeira abertura mais simples**

- O PowerShell 7 não é mais necessário: o launcher abre o motor sozinho. Isso também resolve o bloqueio que o Windows fazia a um arquivo
  baixado da internet.
- O launcher não pede mais um driver que só existe no Linux. O pacote já traz tudo o que o jogo usa.
- Se faltar o Visual C++ no Windows, o launcher avisa.

**PCs com menos memória**

- O aviso de memória estava alto demais. Medido no motor novo, o jogo reserva 14 GB em 1080p e até 24 GB em 4K, somando a RAM e a memória
  virtual. O aviso agora usa esses números, conta o que o Windows pode aumentar sozinho e tem um botão que abre a memória virtual.
- Quem tem 16 GB de RAM, ou uma placa de 8 ou 12 GB, começa com opções mais leves. Todas podem ser mudadas depois.
- A resolução escolhida na primeira abertura agora vale para o jogo.
- Se o jogo fechar por falta de memória, o launcher diz isso.

**Motor**

- Mais quadros por segundo nas placas RX 9000: na nossa, em 4K no Ultra, de 39 para 41 dirigindo pela cidade à noite, e os momentos mais
  lentos ficaram mais leves.
- Água à noite sem o fio claro que contornava a margem.
- Cabos de energia distantes aparecem inteiros, em vez de linhas quebradas.

A primeira abertura depois de atualizar prepara de novo uma parte dos gráficos.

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
