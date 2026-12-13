#!/usr/bin/env bash
# The cards and the wires of the semantic levels (TASK-114, TASK-115): titles,
# wells, readable labels, merged and spread wires, focus, hover and the legend.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture rust)
checklist "18 · Cartões e fios dos níveis semânticos" \
  "Ligar Semantic blocks e ir ao nível Code|cada struct, impl, função, campo e variante é um cartão na cor do seu tipo, com título (ícone, nome, tipo, PUBLIC) acima do código; não há números de linha" \
  "Olhar um struct ou impl com membros|em cima há um poço escuro com os doc comments, os atributos e a linha de abertura; os cartões dos membros ficam sobre o fundo do cartão, não sobre um poço; embaixo há outro poço com a chave que fecha" \
  "Olhar uma função com /// e #[...] acima dela|os comentários e os atributos estão dentro do cartão, no mesmo poço da assinatura e do corpo; uma linha em branco dentro do corpo continua lá" \
  "Olhar as linhas use, um const e um static no topo do arquivo|as linhas use formam um poço cinza do arquivo; const e static são poços sem título; passar o mouse num const acende o contorno e mostra a barra de ações" \
  "Olhar o espaço entre dois cartões separados por linhas em branco no fonte|as linhas em branco não ocupam espaço: os cartões ficam a um quarto de linha um do outro" \
  "Olhar o título de qualquer cartão|o nome é quase branco; o ícone e a palavra do tipo (struct, method…) têm a cor do tipo" \
  "Comparar as bordas de uma função ou método, de um campo e de um struct ou impl|função e método têm listra dos dois lados; campo e variante só à esquerda, mais larga; struct, impl, trait e módulo não têm listra" \
  "Olhar uma função chamada new|o cartão inteiro é hachurado em diagonal, bem de leve, com o poço do código por cima (o código não fica coberto); o título diz 'constructor' e o ícone é um martelo" \
  "Olhar um 'impl Trait for Tipo'|o título diz 'trait impl' (um impl do próprio tipo diz 'impl')" \
  "Olhar o cartão de um struct que tem impl no mesmo arquivo|depois do tipo aparece '+ N impls'; um item sob #[cfg(...)] mostra a condição em amarelo" \
  "Abrir um arquivo TypeScript, Python ou Go em Module|os cartões dizem PUBLIC conforme a regra da linguagem (export, sem sublinhado inicial, inicial maiúscula)" \
  "Olhar o corpo de uma função|as linhas (let, if, return) não têm caixa própria" \
  "Passar por Architecture, Package, Module e Code|os cartões e as relações seguem o nível escolhido" \
  "Nos níveis Module, Package e Architecture, afastar o zoom|todo rótulo ou tem tamanho de leitura ou some; nada fica com letra de 5 px; em Module o nome de um cartão tem 9 px até o zoom 100% e só cresce acima disso" \
  "No nível Package|nenhum fantasma tem nome; só o cabeçalho do arquivo é escrito (ícone, nome e 'file')" \
  "No nível Architecture|o nome da pasta e 'N files · collapsed' ficam numa faixa dentro do topo da caixa, sem cobrir os fantasmas dos arquivos" \
  "Em Package, olhar dois arquivos ligados por várias arestas|há um só fio entre eles, mais grosso; todo fio termina numa seta aberta" \
  "Olhar um cartão ou arquivo de onde saem vários fios|eles saem espaçados ao longo do lado, sem se cruzar na saída" \
  "Parar o mouse sobre um cartão|os fios dele acendem e ganham marcas de sentido: setas abertas de braço largo (10 px, 40 graus), uma a cada 30 px; os outros continuam mais fracos" \
  "Parar o mouse sobre um fio|ele engrossa, acende e aparece 'origem → destino · N uses'; clicar seleciona os dois arquivos" \
  "Afastar dois arquivos ligados até o fio virar bridge (só as duas pontas) e aproximar o mouse do trecho escondido|o miolo aparece tracejado e bem fraco, mais visível quanto mais perto o mouse (some a 60 px); com o mouse numa das pontas o miolo fica no máximo, ainda fraco" \
  "Selecionar um cartão (Module ou Code)|os cartões sem relação com ele ficam apagados e os fios fora da seleção ficam cinza; um fio para fora da tela ganha uma etiqueta com o nome na borda do canvas" \
  "Achar um fio que volta (o alvo à esquerda da origem)|é um fio direct comum em S: sai pela direita da origem e entra pela esquerda do alvo, em azul→roxo, sem laço nem ponta vermelha (vira bridge se for longo ou cruzar um cartão)" \
  "Em Code, clicar num nome para fixar o símbolo|os fios do token até os usos e a definição são fios como os outros: 2 px, seta aberta, na cor do papel; com o mouse sobre um deles ele engrossa e mostra 'origem → destino · 1 use'" \
  "Clicar em Legend no canto inferior esquerdo do canvas|abre a legenda dos fios (Direct, Bridge, Pinned symbol, Traced path) e das cores por tipo, sem Cycle; Hide legend fecha"
launch "$dir" --open-all --layout
