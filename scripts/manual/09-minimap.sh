#!/usr/bin/env bash
# Minimap overview (TASK-9).
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture large)
checklist "09 · Minimap" \
  "No Classic, olhar o canto inferior direito do canvas|minimap 240×160 escuro e sem borda, com cada nó como um bloco cinza na mesma proporção do nó, as molduras de pasta como contornos finos e o conteúdo centralizado (sobra espaço dos lados ou em cima e embaixo, sem esticar)" \
  "No Classic, clicar no minimap em cima do bloco de um arquivo|a vista centraliza nesse arquivo" \
  "Ligar Folders → Hide Folders|os contornos de pasta somem do minimap; desligar traz de volta" \
  "Trocar para Module (G)|o minimap passa a 200×150 com borda, sem contornos de pasta, e o conteúdo esticado no cartão inteiro; voltar ao Classic restaura o anterior" \
  "Dar zoom e pan|o retângulo branco (área visível) acompanha a câmera" \
  "Arrastar um nó para longe|o minimap reenquadra para incluir o nó" \
  "Arrastar o canto superior esquerdo do minimap|ele cresce ou encolhe (120×90 a 520×400) sem mover a câmera; clicar dentro continua centralizando a vista; o tamanho escolhido vale também ao trocar de modo" \
  "Settings → desmarcar Minimap|o minimap some; marcar de novo traz de volta" \
  "Shift+X (limpar canvas)|o minimap some quando não há nós"
launch "$dir" --open-all --layout
