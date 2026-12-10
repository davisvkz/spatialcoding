#!/usr/bin/env bash
# The trace tray (TASK-110, TASK-143): callers, dependencies, trail, call
# sites and relative focus, in a card that floats over the canvas.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture rust)
checklist "17 · Bandeja de trace" \
  "Com os arquivos abertos, em Module ou Code, parar o mouse sobre um método e clicar em Callers|a bandeja TRACE abre como um cartão flutuante sobre o canvas: a 12 px das bordas, centralizada, da largura do que mostra e com no máximo um terço da altura; o canvas não muda de tamanho nem de câmera" \
  "Olhar o cabeçalho|'TRACE', botões de voltar e avançar com borda, a posição do histórico ('1/1') e, à direita, três pílulas: maximizar, minimizar, fechar. Logo abaixo, sempre visível, a linha de opções em letra miúda: Members, Order, Traced, Connected, Signatures, com a escolhida em ciano (começa em Connected, Access, Open, Folded, Auto)" \
  "Olhar as colunas|uma moldura ciano de cantos arredondados envolve a coluna de chamadores, a calha e a coluna do método; a barra do método tem o chip 'Exploring …', o botão 'Explore dependencies · N  l' e 'go to' com uma seta que aponta para onde o método está no canvas" \
  "Olhar a coluna da esquerda|título 'CALLERS · N' fixo no topo; abaixo 'N calls from M callers' e 'in the K open files'; pasta e arquivo são molduras aninhadas com cabeçalho de cartão ('src/ directory', 'main.rs file') e cada chamador é um cartão dobrado com 'N calls' no título" \
  "Clicar num cartão de chamador (ou J / K)|ele abre com o código dentro de um contorno tracejado teal, com a aba 'filters <método> ×' e o botão 'Explore <chamador> h'; a coluna principal diz 'Showing k of n members: those X touches' em teal, com o botão Filter, e só mostra os membros que X usa" \
  "Clicar em Filter|todos os membros voltam ('Showing n of n members') e o chamador continua escolhido; clicar de novo estreita outra vez; escolher outro chamador liga o filtro de novo" \
  "Entre as colunas, olhar a calha|uma seta →, dois botões redondos e a posição '1/N' (ou . e ,): cada passo leva o canvas à ocorrência sem mudar nível nem zoom, e marca a linha; sem ocorrências mostra '–'" \
  "Clicar na caixa sobre o nome de outra ocorrência, no cartão do chamador|a caixa clareia sob o ponteiro e o clique faz dela a ocorrência atual (a posição da calha acompanha)" \
  "Clicar no × da aba 'filters …' (ou Esc)|solta o foco e voltam os membros conectados; de novo Esc fecha a bandeja" \
  "Com a bandeja aberta, L e H|L lê as dependências (coluna à direita do método), H os chamadores (à esquerda); o botão da barra passa a oferecer o outro lado, com a contagem" \
  "Duplo clique num cartão, Enter com ele escolhido, ou o botão 'Explore <nome>'|o construto vira o passo atual da trilha; cada passo anterior é uma coluna própria: 'TRACE · UPSTREAM' (ou DOWNSTREAM), 'go to', e sobre uma superfície hachurada o caminho do arquivo e o cartão do passo com a linha que leva ao passo seguinte lavada em dourado" \
  "Olhar entre as colunas dos passos|uma faixa dourada com setas sai da linha marcada e chega ao cartão do passo seguinte" \
  "Clicar em 'TRACE · UPSTREAM' de um passo anterior; depois Shift+H e Shift+L|a bandeja lê aquele passo sem perder os outros (os de depois ficam à direita, 'DOWNSTREAM' quando são dependências); Alt+← e Alt+→ voltam e avançam pelo histórico ('3/3')" \
  "Com vários passos, a moldura da exploração não cabe|a bandeja rola para os lados sozinha até mostrar a exploração; a barra de rolagem embaixo mostra os passos anteriores" \
  "Clicar num nome do caminho acima dos cartões ('src / arquivo')|a bandeja passa a ler esse contêiner (arquivo, pasta), com o construto de antes em destaque; Alt+← desfaz" \
  "Clicar em 'go to'|o canvas leva ao construto e o seleciona, sem mudar o zoom, e ele fica centralizado na parte do canvas acima da bandeja" \
  "Arrastar a alça no topo da bandeja; duplo clique nela; clicar nela e usar ↑ / ↓|arrastar redimensiona; o duplo clique ajusta à coluna mais alta; as setas mudam 40 pontos" \
  "Maximizar, minimizar e fechar (pílulas do cabeçalho)|maximizar cobre o canvas inteiro com fundo opaco; minimizar deixa só o cabeçalho flutuando; fechar não mexe na câmera" \
  "Estreitar a janela|a linha de opções quebra em duas e continua toda visível; não há menu Options" \
  "Rolar a roda, clicar e arrastar com o ponteiro sobre a bandeja|o canvas embaixo não dá zoom, não desloca, não seleciona nem realça nada; acima da bandeja o canvas responde normalmente" \
  "Olhar o minimapa, a legenda e as dicas do rodapé com a bandeja aberta|ficam acima da bandeja onde ela passa por baixo deles, e voltam ao lugar quando ela fecha ou é minimizada" \
  "Olhar os cartões da bandeja|têm a cor do tipo do construct, as mesmas listras do canvas, título de uma linha com chevron de dobra à esquerda, ícone, nome, tipo e PUBLIC, e o código num poço escuro, sem números de linha; o cartão do método rastreado tem anel ciano com halo" \
  "Clicar no chevron à esquerda do título de um cartão|só aquele cartão passa de código para assinatura, depois só título, depois código de novo" \
  "Focar um chamador com várias chamadas (J / K)|há uma faixa por call site até o cartão alcançado: a do call site atual é teal forte, as outras cinza bem fracas; a linha de cada uma é lavada na cor da sua faixa e o nome usado é sublinhado" \
  "Sem nenhum chamador escolhido, clicar em 'Connected: Open'|os cartões dos chamadores abrem e cada chamada ganha uma faixa azul-arroxeada até o membro que alcança" \
  "Clicar no chevron de uma pasta ou arquivo da coluna de chamadores|os cartões abaixo somem e voltam" \
  "Com a bandeja aberta em Module ou Code e nenhum chamador escolhido, olhar o canvas|o cartão rastreado tem anel dourado; os fios dele até todos os chamadores e todas as dependências estão acesos nas cores normais (azul → roxo), os outros fios ficam cinza e os cartões sem relação ficam velados; nenhum fio é dourado" \
  "Escolher um chamador (J)|só os fios entre ele e o construto rastreado continuam acesos, terminando nos membros que ele usa; os outros membros, os outros chamadores e as dependências ficam velados; a linha da ocorrência atual tem faixa teal. Esc devolve exatamente o estado de antes" \
  "Seguir o chamador (Enter)|no mesmo instante o canvas passa a marcar o novo passo: os fios entre os dois passos da trilha ficam dourados, por cima dos outros, e nada do que só o passo anterior alcançava continua aceso" \
  "Selecionar outro arquivo no canvas com a bandeja aberta; passar o ponteiro sobre um fio apagado|a seleção não acende fios; só o fio sob o ponteiro acende enquanto o ponteiro está nele" \
  "Ir a Package e a Architecture com a bandeja aberta|os arquivos (ou pastas recolhidas) sem nada do trace ficam velados" \
  "Fechar a bandeja|fios, cartões e arquivos do canvas voltam ao normal no mesmo quadro" \
  "Logo ao abrir a bandeja num projeto grande (Code, ~250 arquivos)|o primeiro quadro pode ler os construtos; depois a bandeja não pesa no quadro" \
  "Explorar os chamadores de uma função chamada por outra do mesmo arquivo (TASK-146)|o chamador do mesmo arquivo aparece na coluna, e em Module e Code um fio liga os dois cartões do arquivo; em Package e Architecture não há fio de um arquivo para ele mesmo" \
  "Abrir a bandeja sobre um construto sem relação|diz 'No callers in the N open files' e só mostra 0 depois de os servidores responderem; enquanto esperam, 'Loading…' e '…'"
launch "$dir" --open-all --layout
