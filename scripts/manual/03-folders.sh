#!/usr/bin/env bash
# Folder container nodes (TASK-3, collapse TASK-44.5, display options TASK-44.6).
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture nested)
checklist "03 · Pastas no canvas" \
  "Com uma configuração nova (sem settings.json), observar o canvas ao abrir no Classic|cada pasta com arquivos abertos tem uma moldura cinza de 1 px, sem preenchimento e de cantos retos, igual em qualquer profundidade, com o nome acima em cinza discreto e fonte proporcional (como nas capturas do v2)" \
  "Painel Folders → ligar e desligar Hide Folders|ligado, somem as molduras e os nomes (cartões de pasta recolhida continuam); desligado, voltam. O mesmo botão vale para o Classic e para os níveis" \
  "No Classic, afastar o zoom ao mínimo com Min Size em 0% e depois em 100%|o nome da pasta nunca some: fica com 10 px em 0% e 16 px em 100%" \
  "No Classic, recolher uma pasta (duplo clique na faixa do nome)|vira um cartão neutro quase preto, de borda cinza e cantos arredondados, com o nome claro e 'N files · collapsed' em cinza; nada em cáqui" \
  "Ligar Semantic blocks (Module ou Code) e olhar uma pasta|a pasta é uma caixa de fundo escuro com contorno cáqui; o título fica DENTRO do topo da caixa, numa faixa mais clara: ícone de pasta, 'nome/' em branco e a palavra 'directory'" \
  "Nos níveis, abrir um arquivo em a/b/c (pastas só com uma subpasta) com Merge Empty Folders|o título aparece uma vez como 'a/ › b/ › c/'" \
  "Em Architecture, abrir arquivos de tamanhos bem diferentes em subpastas de uma mesma pasta|a pasta de topo é uma caixa com 'nome/ directory N files' dentro; as subpastas aparecem dentro dela como caixas com título próprio; cada arquivo é um retângulo da mesma altura com o nome, no lugar onde o arquivo está" \
  "Abrir um arquivo em a/b/c (pastas só com uma subpasta)|com Merge Empty Folders o nome aparece uma vez como a/b/c; desligado, cada nível tem seu quadro" \
  "Diminuir o zoom até os nomes se sobreporem; alternar Merge Overlapping Labels e Min Size|nomes sobrepostos viram 'pai / filho' (nos níveis, 'pai/ › filho/'); no Classic, Min Size alto só aumenta os nomes distantes, nunca os esconde" \
  "Comparar frontend/src e backend/src|são dois quadros distintos, cada um só com os arquivos da própria pasta" \
  "Selecionar um nó e arrastá-lo para longe|o quadro da pasta cresce para continuar envolvendo o nó" \
  "Clicar no nome, margem vazia ou cartão de uma pasta; Shift+clique; Esc|a pasta fica com contorno destacado; Shift alterna a seleção e Esc limpa" \
  "Sem selecionar antes, clicar e segurar uma pasta e arrastar (expandida e recolhida, em diferentes zooms)|a pasta e todo seu conteúdo se movem juntos; arquivos de outras pastas ficam parados; ao expandir, a posição relativa do conteúdo é preservada" \
  "Arrastar um arquivo dentro de uma pasta, depois arrastar uma área vazia fora dos quadros|só o arquivo sob o cursor se move; arrastar o fundo não move a seleção antiga" \
  "Arrastar sobre uma pasta com botão direito ou Space+botão esquerdo|a câmera se move sem deslocar a pasta nem seu conteúdo" \
  "Layout (painel direito) → mudar Folder Padding|a margem entre os nós e o quadro da pasta muda" \
  "Clicar num nó e usar Clear Selected na toolbar|o nó some e o contador da pasta diminui; pasta que fica vazia desaparece" \
  "Dar duplo clique na faixa do nome de uma pasta|a pasta vira um cartão compacto com o nome e 'N files · collapsed' (no Classic, nome e contagem em duas linhas; nos níveis, no título da caixa); as arestas dos arquivos escondidos chegam na lateral do cartão; duplo clique no cartão expande" \
  "Painel Folders → Collapse deepest level várias vezes, depois Expand shallowest level|recolhe do nível mais fundo para cima; expande o nível mais raso recolhido" \
  "Collapse leaf folders, Expand topmost collapsed folders, Collapse all folders, Expand all folders|cada ação recolhe/expande as pastas descritas; botões sem efeito ficam cinza com tooltip" \
  "Selecionar um arquivo; Select folder scope e Open folder scope|seleciona os arquivos abertos da pasta dele; abre todos os arquivos da pasta (o botão mostra N arquivos em M pastas)" \
  "Opening com Auto: fechar tudo e usar Open All no Workspace|pastas a partir do nível indicado ('Folders from level N open collapsed') já abrem recolhidas" \
  "Reveal Through Collapse → Selected; selecionar um arquivo e recolher a pasta dele|o arquivo continua visível embaixo do cartão da pasta, com suas arestas" \
  "Advanced → Collapse: Edges Only; recolher uma pasta|os arquivos continuam visíveis, mas as arestas deles saem da moldura da pasta" \
  "Advanced → Auto-Collapse on Zoom; afastar bastante o zoom|pastas pequenas na tela viram blocos sólidos com o nome; aproximar volta ao normal sem mudar posições" \
  "Advanced → Zoom Fog; afastar o zoom com Hide Folders desligado|pastas mais profundas esmaecem" \
  "Numa pasta com git e um arquivo editado: Diff Folder Highlight|quadros/cartões das pastas com mudanças ficam amarelos" \
  "Numa pasta com git e um arquivo editado: Collapse all folders without changes / Expand all folders with changes / Close folders without changes / Open all folders with changes|agem só nas pastas com/sem mudanças"
launch "$dir" --open-all --layout
