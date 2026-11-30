#!/usr/bin/env bash
# The cards and the wires of the semantic levels (TASK-114, TASK-115): titles,
# wells, readable labels, merged and spread wires, focus, hover and the legend.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture rust)
checklist "18 · Cartões e fios dos níveis semânticos" \
  "Ligar Semantic blocks e ir ao nível Code|cada struct, impl, função, campo e variante é um cartão na cor do seu tipo, com título (ícone, nome, tipo, PUBLIC) acima do código e o código num poço escuro; os cartões de dentro ficam dentro do poço do de fora" \
  "Olhar uma função chamada new|só a faixa do título é hachurada e diz 'constructor'; o código não fica coberto" \
  "Olhar o cartão de um struct que tem impl no mesmo arquivo|depois do tipo aparece '+ N impls'; um item sob #[cfg(...)] mostra a condição em amarelo" \
  "Abrir um arquivo TypeScript, Python ou Go em Module|os cartões dizem PUBLIC conforme a regra da linguagem (export, sem sublinhado inicial, inicial maiúscula)" \
  "Olhar o corpo de uma função|as linhas (let, if, return) não têm caixa própria" \
  "Passar por Classic, Architecture, Package, Module e Code|nenhum arquivo muda de lugar; no Classic o arquivo tem a altura do fonte e sobra espaço vazio abaixo dele" \
  "Nos níveis Module, Package e Architecture, afastar o zoom|todo rótulo ou tem tamanho de leitura ou some; nada fica com letra de 5 px" \
  "No nível Package|cada fantasma alto o bastante mostra o nome do seu construct" \
  "No nível Architecture|o nome da pasta e 'N files · collapsed' ficam acima do cartão, sem cobrir os fantasmas dos arquivos" \
  "Em Package, olhar dois arquivos ligados por várias arestas|há um só fio entre eles, mais grosso; todo fio termina numa seta aberta" \
  "Olhar um cartão ou arquivo de onde saem vários fios|eles saem espaçados ao longo do lado, sem se cruzar na saída" \
  "Parar o mouse sobre um cartão|os fios dele acendem e ganham marcas de sentido; os outros continuam mais fracos" \
  "Parar o mouse sobre um fio|ele engrossa, acende e aparece 'origem → destino · N uses'; num bridge o miolo aparece tracejado; clicar seleciona os dois arquivos" \
  "Selecionar um cartão (Module ou Code)|os cartões sem relação com ele ficam apagados e os fios fora da seleção ficam cinza; um fio para fora da tela ganha uma etiqueta com o nome na borda do canvas" \
  "Achar um fio que volta (ciclo)|ele faz um laço e termina em vermelho" \
  "Clicar em Legend no canto inferior esquerdo do canvas|abre a legenda dos fios (Direct, Bridge, Cycle, Traced path) e das cores por tipo; Hide legend fecha; no Classic o botão não existe"
launch "$dir" --open-all --layout
