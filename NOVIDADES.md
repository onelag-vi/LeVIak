# Novidades

## v0.3.1 (2 de janeiro de 2027)

**Quem está na v0.3 deve atualizar.** Ela podia travar a placa de vídeo ao sair do carro ou ao chegar perto de pessoas.

**Atenção:** na primeira abertura depois de atualizar, o jogo prepara os gráficos de novo. São cerca de 30 minutos num Ryzen 7 5800X, e
mais em processadores menores. Quem não quiser esperar pode clicar em "Jogar agora": o jogo pode engasgar nessa primeira vez, e o resto é
preparado depois que ele fecha.

**Correções**

- **A placa não trava mais ao sair do carro.** O defeito estava no programa que ilumina o cabelo das pessoas, na base nova da v0.3. Numa
  RX 9070 XT foram 4 travamentos em cerca de 12 saídas do carro; com a correção, 42 saídas em 95 minutos, sem nenhum. Em outras placas
  da AMD ainda não foi testado.
- Luzes distantes, sombras de cabos, prateleiras de lojas e reflexos com falhas na imagem (dos projetos MANDY e Clancy).

**Mapa**

- Uma página nova no launcher, e a primeira linha da página "Jogo" do menu F10, mostram o mundo todo com os prédios em 3D. O desenho é
  feito no seu PC, a partir da sua cópia do jogo.
- Tem mais de 7 mil locais, entre lojas, colecionáveis e segredos, reunidos por projetos da comunidade. "Marcar no jogo" põe a marca no
  mapa do próprio jogo, com a rota, e "Ir até lá" leva você.
- Com o mapa do F10 aberto, o jogo continua rodando. Salve antes de usar "Ir até lá" a pé: nos testes, o jogo fechou duas vezes depois
  disso.

**Desempenho**

- Nas placas RX 7000 e RX 9000, os programas gráficos ficaram mais curtos: cerca de 2% mais quadros por segundo.
- O Ultra usa uma distância de detalhe dos objetos um pouco menor: cerca de 5% mais quadros em 4K, sem diferença vista com a câmera parada.
  Quem já usava o Ultra precisa escolhê-lo de novo para receber a mudança.

**Launcher**

- O botão "Compartilhar meu resultado", na página Desempenho, monta um resumo da partida para colar no Discord. O launcher não envia nada
  sozinho.

## v0.3 (1 de janeiro de 2027)

O motor passa a ter como base o **VIctory Bogdy 3.5**, com todas as nossas melhorias por cima. A média de quadros por segundo é a mesma da
v0.2.3; o que muda é a imagem, a estabilidade e a primeira partida de quem acabou de instalar.

**Atenção:** na primeira abertura depois de atualizar, o jogo prepara os gráficos de novo. São cerca de 30 minutos num Ryzen 7 5800X, e
mais em processadores menores. Quem não quiser esperar pode clicar em "Jogar agora": o jogo pode engasgar nessa primeira vez, e o resto é
preparado depois que ele fecha.

**Do VIctory Bogdy 3.5**

- Imagem: sem o rastro escuro atrás de um carro em movimento, e correções no brilho, na água, nas árvores distantes, no relevo das ruas e na
  sombra do cabelo.
- Estabilidade: correções para o jogo que fechava ao pausar ou ao abrir o mapa, e o ray tracing não lê mais dados que já foram trocados.

**Nosso**

- **A primeira partida não engasga mais enquanto o jogo descobre os efeitos gráficos.** Até a v0.2.3, quem acabava de instalar jogava a
  primeira vez com eles sendo preparados no meio do jogo. Agora o motor já vem com a lista de todos os que conhecemos, mais de 114 mil, e
  prepara tudo antes de abrir.
- As conquistas não se perdem mais se duas forem gravadas ao mesmo tempo.
- As fotos da tecla End aparecem na página Fotos, também quando o nome delas é mudado no menu do jogo.
- O menu "Arquivos" não corta mais os textos em português.

## v0.2.3 (31 de dezembro de 2026)

Esta versão mexe só no motor: o jogo trava menos ao dirigir pela cidade. Os quadros por segundo, em média, são os mesmos.

- **As texturas ficam guardadas na placa** mesmo com ela cheia, em vez de serem feitas de novo a toda hora. No nosso PC, as pausas de mais
  de 0,1 segundo caíram de 3,9 para 1,3 por minuto.
- **As tarefas que desenham não perdem mais a vez** para as outras do jogo. No nosso PC, os quadros que demoram mais de 0,05 segundo caíram
  de 26 para 10 por minuto. Liga sozinho em processadores com mais de 12 threads; nos menores ainda não foi medido e fica desligado. É a
  opção "Prioridade máxima de render" do menu F1: se o som estalar, desligue e abra o jogo de novo.
- O motor não limpa mais à toa a memória em que lê as texturas.
- 33 falhas conhecidas do próprio jogo, que podiam fechá-lo, agora são contornadas (do projeto MANDY).

Medido dirigindo pelo centro, em 4K no Ultra, com uma RX 9070 XT e um Ryzen 7 5800X. A primeira abertura depois de atualizar não prepara os
gráficos de novo.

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
