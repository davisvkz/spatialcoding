#!/usr/bin/env bash
# A public repository opened from GitHub without a clone (TASK-15). This one
# uses the network: the automated tests use a local server instead.
source "$(dirname -- "${BASH_SOURCE[0]}")/lib.sh"

checklist "19 · Repositório do GitHub sem clone" \
  "Ctrl+K → Open GitHub repository…|abre um diálogo com um campo; o botão Open repository fica desabilitado com o campo vazio" \
  "Escrever só 'ripgrep' e confirmar|o diálogo diz para escrever owner/repo e nada é pedido à rede" \
  "Escrever BurntSushi/ripgrep e Enter|aparece 'Reading the file tree…'; em seguida o diálogo fecha, a árvore do repositório vira o Workspace e um aviso diz o branch e quantos arquivos" \
  "Abrir crates/globset/src/lib.rs pela árvore|o nó aparece vazio por um instante e recebe o texto; só esse arquivo foi buscado" \
  "Abrir crates/globset/src/glob.rs|o texto chega e as arestas entre os dois arquivos aparecem" \
  "Fechar o app, abrir de novo e repetir BurntSushi/ripgrep|os dois arquivos já abertos antes têm texto na hora (ficaram em ~/.config/spatialcoding/github)" \
  "Escrever um repositório que não existe (ex.: nobody/nothing-here)|o diálogo continua aberto e diz que não foi encontrado, que pode ser privado ou o nome estar errado" \
  "Abrir outra pasta local com Open folder…|o app volta a ler do disco; nada mais é pedido ao GitHub"
# An empty folder: the repository comes from the dialog.
dir=$(mktemp -d)
launch "$dir"
