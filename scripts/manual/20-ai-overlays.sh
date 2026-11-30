#!/usr/bin/env bash
# AI overlays (TASK-112): documents under .spatialcoding/docs read over the
# map, construct links and walkthrough hulls.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture rust)
mkdir -p "$dir/.spatialcoding/docs/explain" "$dir/.spatialcoding/docs/architecture"
cat > "$dir/.spatialcoding/docs/explain/how-it-starts.md" <<'DOC'
# How it starts

The program begins in [main](spatialcoding://construct?path=src%2Fmain.rs%3A%3Amain).
This one is gone: [old](spatialcoding://construct?path=src%2Fmain.rs%3A%3Aremoved_long_ago).
DOC
cat > "$dir/.spatialcoding/docs/architecture/tour.md" <<'DOC'
---
kind: walkthrough
title: A tour of the demo
---

## Entry
Where it starts.

- `src/main.rs::main()`

## The rest
- `src/main.rs`
DOC
checklist "20 · Overlays de IA" \
  "Trilho direito → AI overlays|lista DOCUMENTS (2) com um interruptor e o título de cada documento; um chip diz se o AGENTS.md tem a seção Review guide" \
  "Clicar em 'How it starts'|o leitor mostra o texto renderizado, com Read / Raw e Copy path" \
  "Clicar no link 'main'|o arquivo abre se não estava aberto, o canvas vai até a função main e o documento continua aberto" \
  "Clicar no link 'old'|aparece o aviso de que o construct não está nesta revisão e o canvas mostra o arquivo" \
  "Clicar em 'A tour of the demo'|o leitor mostra '2 groups · 2 steps' e os grupos com as chaves em monoespaçado" \
  "Clicar no grupo Entry, em Module ou Code|o canvas vai ao construct e um contorno colorido com o título do grupo envolve os constructs do grupo" \
  "Desligar o interruptor do documento|o leitor e o contorno somem; ligar de novo traz os dois de volta" \
  "Apagar o arquivo tour.md no disco|em cerca de um segundo ele some da lista e o contorno some; as arestas do canvas não mudam em nenhum momento"
launch "$dir" --open-all --layout
