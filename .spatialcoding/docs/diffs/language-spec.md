# Describe each grammar in one LanguageSpec table, and fix Java statements

This round applies the `ServerSpec` refactor to `CstLanguage`, in a narrower
form. A language's name, extensions, grammar and highlight queries come from
its grammar crate, so they now live in one `LanguageSpec` constant per
language. What each subsystem does with a language (taxonomy, statements,
server, imports) stays an exhaustive `match` in that subsystem, and the two
checks that would have failed silently for a new language are now exhaustive
(TASK-153, decision-213). Pinning the old Java behavior turned up a bug, which
a separate commit fixes (TASK-154). Read the tests first, then the table, then
the silent checks, then the fix.

## The tests that pin each language

These tests were written against the old code and seen failing with a value
broken on purpose. They then passed unchanged through the refactor.
[each_language_tries_its_queries_best_first](spatialcoding://construct?path=src%2Fhighlight%2Ftreesitter_hl.rs%3A%3Atests%3A%3Aeach_language_tries_its_queries_best_first)
pins the exact query texts, including the JavaScript + JSX and
JavaScript + TypeScript combinations.

- `src/analysis/cst.rs::tests::every_extension_names_its_language()`
- `src/analysis/cst.rs::tests::all_lists_every_language_once_in_declaration_order()`
- `src/highlight/treesitter_hl.rs::tests::each_language_tries_its_queries_best_first()`
- `src/highlight/treesitter_hl.rs::tests::every_bundled_grammar_has_a_working_query()`
- `src/analysis/dependencies/local.rs::tests::config_paths_name_the_cargo_toml_above_a_rust_file_and_nothing_for_python_or_java()`

## One table of grammars

[LanguageSpec](spatialcoding://construct?path=src%2Fanalysis%2Fcst.rs%3A%3ALanguageSpec)
holds what a grammar crate gives the app.
[spec](spatialcoding://construct?path=src%2Fanalysis%2Fcst.rs%3A%3ACstLanguage%3A%3Aspec)
is the only match in `cst.rs`. `from_path` looks the extension up in the specs.
`query_sources` joins the parts of each query alternative, which gives the same
text the old `format!` built. TypeScript and TSX share their query list.

- `src/analysis/cst.rs::LanguageSpec`
- `src/analysis/cst.rs::TYPESCRIPT_HIGHLIGHTS`
- `src/analysis/cst.rs::JAVASCRIPT`
- `src/analysis/cst.rs::impl CstLanguage::spec()`
- `src/analysis/cst.rs::impl CstLanguage::from_path()`
- `src/highlight/treesitter_hl.rs::query_sources()`

## No silent fallback for a new language

`config_paths` names Python and Java in its own arm, where it used to have a
wildcard. [roles](spatialcoding://construct?path=src%2Fanalysis%2Fcst_style.rs%3A%3Aroles)
indexes its tables by the language. Before, it looked the language up by
position with a fallback to Rust's table. A test now checks that `ALL` holds
every language in declaration order.

- `src/analysis/dependencies/local.rs::config_paths()`
- `src/analysis/cst_style.rs::roles()`

## Java statements end at Java's blocks (separate commit)

Java used the Go statement family, whose block names Java does not have, so a
reference grew to the whole class or file. Java now has its own family. The
test that pinned the bug moved to the right lines in the same commit, and it
fails with the old mapping.

- `src/analysis/dependencies/statements.rs::Family`
- `src/analysis/dependencies/statements.rs::tests::java_statements_end_at_their_own_blocks()`
