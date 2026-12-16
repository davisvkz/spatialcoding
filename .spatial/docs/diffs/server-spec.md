# Describe each language server in one ServerSpec table

What the app knows about a language server (rust-analyzer,
typescript-language-server, pyright, gopls) used to be spread over ten
`match` blocks on `ServerId` in three files, so adding a server took about
eleven edits. This round gathers each server into one `ServerSpec` constant and
turns the install method into a closed `Install` kind. Behavior does not change
(TASK-152, decision-212). Read the tests first, because they pin what the old
code did. Then read the table, then the installer that now follows the kind.

## The tests that pin each server

Both tests were written against the old code and seen failing with a value
broken on purpose. They then passed unchanged through the refactor.
[every_server_keeps_its_name_key_env_var_and_commands](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Fmod.rs%3A%3Atests%3A%3Aevery_server_keeps_its_name_key_env_var_and_commands)
covers the name, key, override variable and default commands.
[managed_commands_point_at_each_servers_entry](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Finstall.rs%3A%3Atests%3A%3Amanaged_commands_point_at_each_servers_entry)
covers the command that starts each installed copy.

- `src/analysis/lsp/mod.rs::tests::every_server_keeps_its_name_key_env_var_and_commands()`
- `src/analysis/lsp/install.rs::tests::managed_commands_point_at_each_servers_entry()`

## One table of servers

[ServerSpec](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Fmod.rs%3A%3AServerSpec)
holds everything about one server. Each server is one `const`, and
[spec](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Fmod.rs%3A%3AServerId%3A%3Aspec)
is the only match on `ServerId`. The old methods delegate to it, so no caller
changed. The bodies of the old `settings` arms became one function per server,
with their comments kept. `language_key` and the installer's old `slug` were
always equal, so both are now the spec's `key`.

- `src/analysis/lsp/mod.rs::ServerSpec`
- `src/analysis/lsp/mod.rs::RUST`
- `src/analysis/lsp/mod.rs::TYPESCRIPT`
- `src/analysis/lsp/mod.rs::PYTHON`
- `src/analysis/lsp/mod.rs::GO`
- `src/analysis/lsp/mod.rs::impl ServerId::spec()`
- `src/analysis/lsp/mod.rs::rust_settings()`
- `src/analysis/lsp/mod.rs::python_settings()`
- `src/analysis/lsp/mod.rs::typescript_settings()`
- `src/analysis/lsp/mod.rs::no_settings()`
- `src/analysis/lsp/project_config.rs::language_key()`

## Install follows the kind, not the server

[Install](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Finstall.rs%3A%3AInstall)
says how a server is installed: rust-analyzer's release, npm packages, or
`go install`. `managed_command`, `blocker` and `run_install` match on the kind.
For TypeScript, the two npm installs that were chained by hand now go through
[install_npm_packages](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Finstall.rs%3A%3Ainstall_npm_packages),
which records the first package's version as before. The Go module and binary
come from the spec, and the messages keep their text ("gopls" is now filled in
from `binary`).

- `src/analysis/lsp/install.rs::Install`
- `src/analysis/lsp/install.rs::managed_command()`
- `src/analysis/lsp/install.rs::blocker()`
- `src/analysis/lsp/install.rs::run_install()`
- `src/analysis/lsp/install.rs::install_npm_packages()`
- `src/analysis/lsp/install.rs::install_go()`
