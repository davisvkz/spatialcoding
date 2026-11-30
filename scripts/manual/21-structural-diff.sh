#!/usr/bin/env bash
# The structural diff (TASK-111): changed scopes, filters, Before, story
# traces and isolate, on the showcase repository with uncommitted edits.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

dir=$(fixture showcase)
checklist "21 · Diff estrutural" \
  "Trilho esquerdo → Changes; clicar em Structure, abaixo da lista de arquivos|a seção abre e mostra 'N changed scopes · M files', depois os escopos por arquivo com um ponto (verde adicionado, ocre modificado) e '+a −r'" \
  "Olhar a contagem de arquivos que não são código|se houver arquivos alterados sem gramática (README, JSON), aparece 'N more changed files are not read as code'" \
  "Clicar num escopo modificado|o arquivo abre, o canvas vai ao escopo e aparece o cartão BEFORE · HEAD com o texto antigo e as linhas removidas marcadas com −" \
  "Kind: Signatures, depois Structures|Signatures deixa os escopos cuja declaração mudou; Structures, os de corpo alterado; um escopo novo aparece nos dois" \
  "Access: Public, depois Package-private|a lista fica só com os públicos, depois só com os demais; '2 of 5 with these filters' diz quantos passam" \
  "Editar só o espaçamento de uma função num editor e salvar; ligar Hide whitespace|sem a opção a função aparece como modificada; com ela, some da lista" \
  "Abrir no canvas dois arquivos alterados em que um usa o outro|em STORY TRACES aparece a cadeia 'a() → b() · 2 steps'; clicar leva ao primeiro passo" \
  "Isolate: With Context|os arquivos sem escopo alterado somem do canvas; os que ficam não mudam de lugar; aparece 'Diff vs HEAD · isolated'" \
  "Isolate: Exact, em Module ou Code|nos arquivos que ficaram, os cartões que não mudaram ficam apagados" \
  "Stop isolating|tudo volta, exatamente onde estava" \
  "Changes → Commits, escolher um commit, com Structure aberta|a seção passa a comparar o commit com o pai; os cartões alterados que ainda existem ganham o ponto no canvas"
launch "$dir" --open-all --layout
