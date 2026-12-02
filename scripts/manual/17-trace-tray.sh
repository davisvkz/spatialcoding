#!/usr/bin/env bash
# The trace tray (TASK-110): callers, dependencies, trail, call sites and
# relative focus under the canvas.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture rust)
checklist "17 · Bandeja de trace" \
  "Com os arquivos abertos, em Module ou Code, parar o mouse sobre um método e clicar em Callers|a bandeja TRACE abre embaixo do canvas e o canvas perde a altura dela; o método vira a coluna principal ('Exploring …') com o caminho acima ('src › arquivo › …') e a coluna de chamadores à esquerda" \
  "Olhar a coluna da esquerda|resume 'N calls from M callers · in the K open files'; agrupa por pasta, arquivo e construto, cada linha com 'nome · N calls'" \
  "Clicar numa linha de chamador (ou J / K)|a linha fica marcada, o cartão do chamador abre com o código realçado e a linha da chamada em destaque; a coluna principal diz 'Showing k of n members: those X touches' e só mostra os membros que X usa" \
  "Entre as colunas, olhar o contador|'Call site 1/N' com ‹ › (ou . e ,): cada passo leva o canvas à ocorrência sem mudar nível nem zoom, e marca a linha" \
  "Esc|solta o foco e voltam os membros conectados; de novo Esc fecha a bandeja e o canvas recupera a altura" \
  "Com a bandeja aberta, L e H|L lê as dependências (coluna à direita), H os chamadores; o botão do lado ativo fica marcado e mostra a contagem de construtos" \
  "Duplo clique numa linha, ou Enter com ela marcada|o construto vira o passo atual da trilha; passos anteriores ficam como colunas estreitas à esquerda ('Step 1: …')" \
  "Shift+H e Shift+L|voltam e avançam pelos passos da trilha sem perdê-los; Alt+← e Alt+→ voltam e avançam pelo histórico ('History 3/3')" \
  "Clicar num nome do caminho acima da coluna principal|a bandeja passa a ler esse contêiner (arquivo, pasta), com o construto de antes em destaque; Alt+← desfaz" \
  "Clicar em 'go to … on the canvas'|o canvas leva ao construto e o seleciona, sem mudar o zoom" \
  "Maximizar, minimizar e fechar (botões do cabeçalho)|maximizar ocupa quase todo o canvas; minimizar deixa só o cabeçalho; fechar devolve a altura e não mexe na câmera" \
  "Opções no cabeçalho (janela larga) ou no menu Options (janela estreita)|Members Connected/All, Order Source/Access, Traced e Connected Open/Folded, Signatures Auto/On/Off mudam o que os cartões mostram; a opção escolhida fica em teal" \
  "Olhar os cartões da bandeja|têm a cor do tipo do construct, as mesmas listras do canvas (dos dois lados em função e método, à esquerda em campo, nenhuma em struct ou impl), título com ícone, nome quase branco, tipo e PUBLIC, e o código num poço escuro, como no canvas; o destaque é teal, nunca âmbar" \
  "Clicar no chevron à direita do título de um cartão|só aquele cartão passa de código para assinatura, depois só título, depois código de novo" \
  "Focar um chamador com várias chamadas (J / K)|há uma faixa teal por call site até o cartão alcançado: a do call site atual é forte, as outras fracas" \
  "Clicar no chevron de uma pasta ou arquivo da coluna de chamadores|os itens abaixo somem e voltam; a contagem na linha continua" \
  "Com a bandeja aberta em Module ou Code, olhar o canvas|o cartão traçado tem anel dourado, os fios até os chamadores ou dependências são dourados e ficam por cima, o item em foco tem anel ciano, a linha do call site tem faixa dourada e os outros cartões ficam apagados; fechar a bandeja limpa tudo" \
  "Logo ao abrir a bandeja num projeto grande (Classic, ~250 arquivos)|há uma pausa de cerca de 0,3 s no primeiro quadro (leitura dos construtos); depois a bandeja não pesa no quadro" \
  "Abrir a bandeja sobre um construto sem relação|diz 'No callers in the N open files' e só mostra 0 depois de os servidores responderem; enquanto esperam, 'Loading…' e '…'"
launch "$dir" --open-all --layout
