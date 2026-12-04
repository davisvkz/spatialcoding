#!/usr/bin/env bash
# The trace tray past the open files (TASK-118 to TASK-120): closed callers
# and dependencies, the callout, the keys, the bar and the columns. Only one
# file is opened, so that everything else comes from files that are closed.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture rust)
checklist "22 · Trace além dos arquivos abertos" \
  "Abrir só src/net/server.rs pela árvore; em Module, repousar o ponteiro em Server e clicar em Callers|a bandeja abre flutuando sobre o canvas; por um instante diz 'Loading…', depois lista os chamadores de arquivos que não estão no canvas como cartões, cada um com o selo 'closed' acima; ao lado da contagem: 'in the 1 open file and N closed ones'" \
  "Escolher um chamador fechado (J)|o cartão dele abre no contorno tracejado teal com o código lido do disco e a linha da chamada lavada em teal; ao lado do selo aparece 'Open … on the canvas'; nenhum arquivo novo aparece no canvas" \
  "Passar pelas ocorrências (. e ,, ou os botões redondos da calha)|a posição 'i/N' da calha anda; o canvas não se move e nada é aberto" \
  "Olhar o nome usado na ocorrência atual, no cartão|há uma caixa teal sobre o nome exato e um traço fino dela até a borda da linha, de onde sai a faixa; as outras ocorrências do cartão têm uma caixa branca tênue" \
  "Enter no chamador fechado|ele passa a ser o construto lido (chip 'Exploring …' com o selo 'closed' e o botão 'go to' apagado, que abre o arquivo); o passo anterior vira uma coluna 'TRACE · …' e a caixa da ocorrência agora é azul (lida pelo passo anterior)" \
  "Clicar em 'go to' (dica 'Open … on the canvas')|o arquivo abre no canvas e a câmera vai ao construto; o selo 'closed' some e a contagem de chamadas não dobra" \
  "Com o arquivo aberto e a bandeja numa ocorrência dele, olhar o canvas em Code|a linha da ocorrência tem uma faixa (dourada quando lida pelo passo anterior da trilha, teal quando lida por um chamador escolhido), o nome tem a mesma caixa e um traço até a borda da linha do lado do cartão rastreado" \
  "Fechar o servidor de linguagem (LSP → parar) e explorar de novo|a coluna mostra só os imports dos arquivos fechados e avisa 'Closed files: imports only. No language server answers for .rs'" \
  "Apertar Space|aparece 'Keys: canvas' no cabeçalho e J/K/H/L deixam de mover a bandeja; Shift+Space (ou um clique no aviso) devolve as teclas" \
  "Duplo clique na alça do topo da bandeja|a bandeja fica da altura da coluna mais alta; um clique na alça e depois ↑ / ↓ aumentam e diminuem 40 pontos" \
  "Arrastar a borda direita de uma coluna da exploração|as duas colunas alargam ou estreitam juntas, entre 240 e 720 pontos, e a bandeja acompanha a largura" \
  "Changes → Structure, com dois arquivos alterados em que um usa o outro; em STORY TRACES clicar 'Open in trace'|a bandeja abre com a trilha inteira, um passo por coluna ligados por faixas douradas, e o último passo como o construto lido; no canvas os fios entre os passos são dourados" \
  "Fechar a bandeja|os fios e os cartões do canvas estão como antes; nada do que foi lido de arquivos fechados ficou no canvas"
launch "$dir" --open src/net/server.rs
