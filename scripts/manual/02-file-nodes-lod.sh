#!/usr/bin/env bash
# File nodes and level of detail (TASK-2, File nodes panel TASK-44.4).
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture large)
checklist "02 · Nós de arquivo e LOD" \
  "Abre com ~150 arquivos enquadrados (zoom bem baixo)|cada nó é um bloco com o nome do arquivo e a tinta da CST (L3-L5, zoom < 0,10); abaixo de 0,01 o nome some e o nó selecionado ou alterado é preenchido (L5)" \
  "Abrir o painel Search, buscar um texto que exista em poucos arquivos e afastar o zoom abaixo de 0,01x|os arquivos com resultado ficam preenchidos em âmbar; fechar o painel Search tira o preenchimento" \
  "Ctrl+roda até ~0,2x|o código vira retângulos coloridos por token, estilo minimap, com alpha 0,4 (L2, 0,10–0,30), mais a tinta da CST em alpha 0,04: a tinta é um véu bem fraco atrás das barras, não um bloco de cor; as barras quase encostam uma na outra (a folga entre linhas diminui com o zoom)" \
  "No Classic, selecionar um nó|a borda fica azul clara e discreta (#AED6FF a 50% sobre o fundo escuro), com 2 px" \
  "Ctrl+roda acima de 0,30x|texto real com syntax highlighting, sem tinta base da CST (L1); o zoom máximo é 100%" \
  "Pressionar F com o mouse sobre um nó|o zoom vai a 60% e o ponto sob o mouse fica no centro" \
  "Ctrl+roda de 0,04 até 0,01|o nome do arquivo some aos poucos (fade) e some de vez abaixo de 0,01" \
  "Entre os níveis, observar a borda e posição dos nós|a geometria não muda: só o conteúdo desenhado troca" \
  "Abrir um nó com mais de 50 linhas (ex.: m002.rs) e navegar até o final|o bloco inclui todas as linhas do arquivo; pan/zoom apenas recorta o que está fora da tela, sem truncar o conteúdo" \
  "Em zoom intermediário, olhar o título|se o título no header ficar ilegível, aparece um rótulo flutuando acima do nó" \
  "No Classic, comparar o nome de um arquivo em zoom 100%, 60% e 13%|o nome tem sempre 12 px, cinza e centralizado: em 100% e 60% fica dentro do nó, na faixa acima do código; em 13% fica sobre a borda de cima do nó e pode ser mais largo que o nó, sem encolher" \
  "Com o topo de um nó fora da tela (pan para baixo)|o nome do arquivo fica no topo do canvas enquanto o nó ainda aparece: no Classic, numa caixinha quase preta de cantos pouco arredondados e borda escura; nos níveis, numa pílula" \
  "Em zoom 1x, passar o mouse sobre uma linha de código|uma faixa clara cobre a linha sob o cursor, incluindo a calha dos números (no clássico); nos níveis a faixa cobre a linha dentro do poço do cartão" \
  "No modo clássico, olhar o fundo e um nó sem seleção|o fundo do canvas é quase preto (#090909) e o nó tem a mesma cor, visto só pela borda cinza de 1 px com cantos retos, como no Code Canvas" \
  "No modo clássico a 60% de zoom, olhar o código de um arquivo TypeScript ou Rust|as cores são as do GitHub Dark (palavra-chave vermelha, nome de função e tipo lilás, string azul-clara, comentário cinza) e a fonte é a monoespaçada do egui (Hack), também nos números de linha" \
  "Ligar Semantic blocks no nível Code com o mesmo arquivo; abrir a bandeja Trace e voltar ao clássico|nos níveis o código usa a paleta e a fonte do Etchpad (JetBrains Mono); a troca é imediata; o código dos cartões da bandeja Trace não muda de cor nem de fonte com o modo" \
  "Clicar num nó|a borda fica azul-clara e com 2 px, ainda de cantos retos; Shift+clique adiciona/remove outros nós" \
  "Com um nó selecionado, arrastar com o botão esquerdo|o nó selecionado acompanha o mouse" \
  "Abrir um arquivo Rust/TypeScript e habilitar Semantic blocks; girar Ctrl+roda para afastar e aproximar|o nível NÃO muda com o zoom: o botão ativo da barra continua o mesmo e só o tamanho do desenho muda" \
  "Clicar em Architecture, Package, Module e Code na barra|cada botão aplica o zoom do nível ao redor do centro (ou do cartão selecionado, se visível); um bloco selecionado fica no mesmo lugar da tela, mesmo ao passar de Package para Module, quando os arquivos são rearranjados" \
  "Com Semantic blocks ligado, olhar as duas pontas da barra de níveis|à esquerda há uma tecla pequena '‹ Shift+G' e à direita 'G ›'; são as teclas que mudam o nível (F continua sendo o zoom de 60% no mouse)" \
  "Pressionar G e depois Shift+G (também na paleta: viewport:detailMore / detailLess)|G vai ao nível com mais detalhe e Shift+G ao com menos; em Classic, G só liga os níveis no nível do zoom atual" \
  "Em Architecture, olhar uma pasta|a pasta é um cartão com o nome no topo e, dentro, um retângulo por arquivo na posição dele, com o nome cortado em 10 caracteres + …" \
  "Em Package, olhar um arquivo Rust|o cartão do arquivo tem no topo o ícone de arquivo, o nome e a palavra 'file'; abaixo há um retângulo na cor do tipo para cada cartão que o Module mostra, no mesmo lugar e largura, com os métodos dentro do impl e os campos dentro da struct; nenhum retângulo tem texto" \
  "Em Package, olhar as linhas de import e as constantes do arquivo|são faixas cinza de 1 a 2 px de altura, mais estreitas que um cartão" \
  "Alternar entre Package e Module no mesmo arquivo|os retângulos do Package são o mapa do Module em miniatura, com as mesmas colunas e faixas, encaixado no cartão do arquivo" \
  "Em Module, olhar uma struct com impl|cada cartão mostra ícone, nome, o tipo em maiúsculas pequenas (STRUCT, METHOD…) e PUBLIC ou CRATE PUBLIC quando houver; os cartões têm o mesmo tamanho e lugar do Code, com o corpo vazio" \
  "Em Module, comparar um método curto e um longo|sob o título há uma barra escura tão alta quanto o código do cartão; a struct, o impl e o trait têm uma barra de cabeçalho em cima e uma de rodapé embaixo, com os cartões no meio" \
  "Comparar o mesmo construto em Package, Module e Code|a cor do tipo é a mesma nos três; Code mostra as linhas originais do arquivo" \
  "Em Module ou Code, parar o mouse ~0,4 s sobre um método|aparece uma barra acima do cartão com Explore, Callers e Dependencies; ela some ao tirar o mouse e continua ao ir até ela" \
  "Na barra do método, clicar em Callers e depois em Dependencies|o método fica selecionado e a bandeja Trace abre embaixo do canvas lendo quem o usa e depois o que ele usa; Explore também abre a bandeja, sem mudar o zoom (veja 17-trace-tray.sh)" \
  "Em Module, seguir uma referência (clicar num link do painel LSP ou do Trace)|o canvas vai ao nível Code, com zoom 100%, e leva ao cartão certo" \
  "Em Code, abrir um arquivo com dois métodos curtos na mesma classe ou impl|os dois corpos aparecem dentro de cartões irmãos; não há números de linha nem linha em branco entre os cartões" \
  "Em Code, olhar um impl com métodos curtos e um método de linhas longas|os métodos ficam um embaixo do outro, cada um na largura do seu código; o impl tem a largura do mais largo" \
  "Em Code ou Module, olhar um arquivo cujas funções se chamam (ex.: main → run → …)|as funções que se chamam ficam numa faixa com moldura, em colunas da esquerda (quem chama) para a direita (quem é chamado), alinhadas pelo topo, sem fios entre elas dentro do arquivo; os use, mod e tipos sem relação ficam empilhados no alto à esquerda" \
  "Alternar entre Module e Code no mesmo arquivo|a caixa do arquivo não muda de lugar nem de tamanho; Package ↔ Module rearranja os arquivos (a caixa cresce até caber as colunas) sem sobrepor nenhum, e voltar ao Package os põe onde estavam" \
  "Em Code, afastar o zoom abaixo de 30%|cada linha vira barras coloridas dentro do seu cartão (não em cima dos títulos nem fora dos cartões)" \
  "Ligar e desligar Semantic blocks olhando o fundo e a borda dos arquivos|nos níveis o fundo é cinza-escuro e o arquivo é um cartão de cantos arredondados; ao desligar volta o visual do modo clássico, sem mexer na câmera; barra, trilhos e painéis não mudam" \
  "Painel File nodes → passar o mouse nos ícones de Actions sem seleção|ações que dependem de seleção ou de Git ficam cinza com tooltip explicando o motivo" \
  "Select all nodes, Unselect all, Remove selected nodes, Fit to nodes, Clear all nodes|cada ação faz o que diz; Fit enquadra todos os nós" \
  "Selecionar um arquivo e clicar Highlight top-level symbols|faixas amarelas marcam as declarações de topo; clicar de novo limpa; Skip imports tira os imports" \
  "Long Files: Max lines 20, abrir um arquivo maior pela árvore|abre mostrando as 20 primeiras linhas e uma linha 'Long file · N more lines · click to expand'; clicar nela expande só esse arquivo; Expand all 1 collapsed files expande todos" \
  "Com arquivos longos abertos, baixar Max lines ou ligar Collapse long files|os arquivos abertos maiores que Max lines encolhem na hora para as primeiras linhas e a linha 'Long file'; subir Max lines ou desligar a chave expande os que deixaram de exceder" \
  "File Names desligado e ligado, com zoom baixo|os nomes dos nós somem com File Names desligado e voltam ligado; a seção File Names não tem slider Min Size; no Classic o nome tem tamanho único de 12 px" \
  "Numa pasta com git: editar um arquivo e esperar ~10 s; Open all changed files / Close files without changes|abre os arquivos alterados; fecha os que não mudaram; Details mostra Changed (Git)"
launch "$dir" --open-all --layout
