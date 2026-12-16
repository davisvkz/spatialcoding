# Primeira release do Spatial

O README apresenta o aplicativo, a demonstração em vídeo e como compilar a versão 0.1.0. O comando e os diretórios do aplicativo foram abreviados para `spatial`, preservando os identificadores internos usados por integrações.

## Entrada e integração

Leia [USAGE](spatialcoding://construct?path=src%2Fcli.rs%3A%3AUSAGE) para as opções do executável e [socket_dir](spatialcoding://construct?path=src%2Fserver%2Fbridge.rs%3A%3Asocket_dir) para o endereço da ponte MCP.

- `src/cli.rs::USAGE`
- `src/server/bridge.rs::socket_dir()`

## Diretórios e overlays

As configurações agora usam o diretório `spatial`; documentos de agentes ficam em `.spatial/docs/`. Os caminhos anteriores não são migrados automaticamente.

- `src/settings_store.rs::default_path()`
- `src/overlays.rs::DOCS_DIR`
