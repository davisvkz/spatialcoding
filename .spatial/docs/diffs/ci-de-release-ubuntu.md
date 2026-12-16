# CI e pacote Ubuntu da release

O workflow valida commits e cria um download Ubuntu x86-64 a partir da tag publicada, sem distribuir o binário gerado no host NixOS. A execução manual permite completar a release v0.1.0 anterior à criação da CI.

## Testes por mudança

O job de testes roda nos pushes e pull requests, com concorrência limitada para os testes de UI sem janela.

- `.github/workflows/ci.yml::jobs.test`

## Fixture de documentação no checkout

O [teste do showcase](spatialcoding://construct?path=tests%2Fe2e%2Fshowcase.rs%3A%3Aevery_language_and_document_has_local_links_without_a_language_server) precisa do destino Markdown no checkout. A regra geral `docs/` ocultava esse arquivo do Git: sem ele, a relação entre o README e as notas de arquitetura não existia no runner.

- `examples/showcase/docs/architecture.md::Architecture`
- `tests/e2e/showcase.rs::every_language_and_document_has_local_links_without_a_language_server()`

## Pacote a partir da tag

O job de release usa a tag da publicação ou a entrada manual, compila o [executável spatial](spatialcoding://construct?path=src%2Fcli.rs%3A%3AUSAGE), arquiva binário e licença, gera SHA-256 e envia os arquivos para a release correspondente.

- `.github/workflows/ci.yml::jobs.release`
- `src/cli.rs::USAGE`

## Download e compatibilidade

O README explica como baixar, verificar e extrair o pacote, com o limite de compatibilidade de Ubuntu 22.04 x86-64 explícito.

- `README.md::Baixar para Linux`
