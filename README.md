# Spatial

Spatial é um aplicativo desktop para explorar código em um canvas: arquivos e pastas aparecem como cartões, com sintaxe destacada, relações entre arquivos e navegação por símbolos. O projeto é desenvolvido em Rust com egui.

**[Assista à demonstração em vídeo](https://x.com/davi_svkz/status/2128298077551554952/video/1).**

## O que há nesta versão

- Canvas com arquivos, pastas, layout por dependências e níveis de detalhe.
- Busca por arquivos, texto e símbolos; navegação pela árvore sintática (CST).
- Símbolos e referências via servidores de linguagem para Rust, TypeScript/JavaScript, Python e Go.
- Painéis de alterações Git, rastreamento de relações e overlays em `.spatial/docs/`.
- Servidor MCP local opcional para integração com agentes.

## Compilar e executar

Requer Rust com suporte à edição 2024 e um ambiente Linux com as bibliotecas de sistema necessárias ao eframe. Para usar recursos de símbolos e referências, instale o servidor de linguagem correspondente ou faça o download pelo diálogo **Language Servers** no aplicativo.

```sh
git clone https://github.com/davisvkz/spatialcoding.git
cd spatialcoding
cargo run --release -- /caminho/do/projeto --open-all --layout
```

O executável compilado se chama `spatial`. Para instalá-lo localmente:

```sh
cargo install --path .
spatial /caminho/do/projeto
```

Sem uma pasta, o aplicativo abre a tela inicial. Use `spatial --help` para ver as opções. Para conectar um cliente MCP, inicie o aplicativo e configure o comando `spatial --mcp` no cliente.

Esta primeira release distribui o código-fonte pelo GitHub; não há binário Linux portátil anexado. O nome interno da biblioteca Rust e as variáveis de ambiente `SPATIALCODING_*` foram preservados. Dados de versões anteriores em diretórios `spatialcoding` não são migrados automaticamente para `spatial`.

## Desenvolvimento

```sh
scripts/test.sh
cargo clippy --all-targets
```

## Licença

Consulte [LICENSE](LICENSE) (Apache 2.0 com Commons Clause). A Commons Clause restringe a venda do software.
