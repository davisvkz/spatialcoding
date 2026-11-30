//! What a `Cargo.toml` says about where a crate starts.
//!
//! A `mod name;` in a crate root is looked for beside the root (`name.rs`,
//! `name/mod.rs`), and in any other file under a folder named after the
//! file. Cargo decides which files are roots: the targets a manifest names
//! (`[lib] path`, `[[bin]] path` and the like) and the ones it finds by
//! convention (`src/lib.rs`, `src/main.rs`, `src/bin/*.rs`, …). Only that is
//! read here, with a reader for the few lines it needs, not a TOML parser:
//! tables, arrays of tables and a `path = "…"` key.

use std::path::{Path, PathBuf};

use super::normalize;

/// The tables whose `path` is the root of a target.
const TARGET_TABLES: [&str; 5] = ["lib", "bin", "example", "test", "bench"];
/// The folders whose files are each a target, by convention.
const TARGET_DIRS: [&str; 4] = ["src/bin", "examples", "tests", "benches"];

/// The crate roots a manifest names: the `path` of `[lib]`, of every
/// `[[bin]]`, `[[example]]`, `[[test]]` and `[[bench]]`, and of a build
/// script, resolved against the manifest's folder. Paths that leave it by
/// `..` beyond the file system root are dropped.
pub(super) fn named_roots(manifest: &Path, text: &str) -> Vec<PathBuf> {
    let Some(dir) = manifest.parent() else { return Vec::new() };
    let mut roots = Vec::new();
    let mut table = String::new();
    for line in text.lines() {
        let line = strip_comment(line).trim();
        if let Some(header) = line.strip_prefix('[') {
            // `[lib]`, `[[bin]]`, `[package]`; spaces inside are allowed.
            table = header.trim_matches(|c| c == '[' || c == ']').trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let wanted = match (table.as_str(), key.trim()) {
            (target, "path") => TARGET_TABLES.contains(&target),
            ("package", "build") => true,
            _ => false,
        };
        if wanted
            && let Some(path) = string_value(value)
            && let Some(path) = normalize(&dir.join(path))
        {
            roots.push(path);
        }
    }
    roots
}

/// Whether `file` is the root of a crate of the package whose manifest is
/// `manifest`: named by it, or found by Cargo's conventions.
pub(super) fn is_crate_root(manifest: &Path, text: &str, file: &Path) -> bool {
    if named_roots(manifest, text).iter().any(|root| root == file) {
        return true;
    }
    let Some(relative) = manifest.parent().and_then(|dir| file.strip_prefix(dir).ok()) else { return false };
    let relative: Vec<&str> = relative.iter().filter_map(|part| part.to_str()).collect();
    match relative.as_slice() {
        ["src", "lib.rs"] | ["src", "main.rs"] | ["build.rs"] => true,
        // `src/bin/tool.rs`, `examples/demo.rs`, …
        [.., name] if relative.len() >= 2 && TARGET_DIRS.contains(&relative[..relative.len() - 1].join("/").as_str()) => {
            name.ends_with(".rs")
        }
        // `src/bin/tool/main.rs`, `examples/demo/main.rs`, …
        [.., _, "main.rs"] if relative.len() >= 3 => TARGET_DIRS.contains(&relative[..relative.len() - 2].join("/").as_str()),
        _ => false,
    }
}

/// The line without a `#` comment, minding that a `#` inside a string is not one.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => return &line[..at],
            None => {}
        }
    }
    line
}

/// A basic (`"…"`) or literal (`'…'`) string; `None` for anything else.
fn string_value(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(literal) = value.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')) {
        return Some(literal.to_owned());
    }
    let basic = value.strip_prefix('"')?.strip_suffix('"')?;
    // The escapes a path can hold; any other one is kept as it is written.
    Some(basic.replace("\\\\", "\u{0}").replace("\\\"", "\"").replace('\u{0}', "\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"
[package]
name = "demo" # path = "not/this.rs"
build = "tools/build.rs"

[lib]
name = "demo"
path = "src/core.rs"   # the library starts here

[[bin]]
name = "cli"
path = 'src/cli/entry.rs'

[[bin]]
name = "other"

[ dependencies ]
serde = { version = "1", path = "../serde" }

[[example]]
path = "demos/first.rs"
"#;

    fn p(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    #[test]
    fn the_roots_a_manifest_names_are_the_paths_of_its_targets_and_its_build_script() {
        let roots = named_roots(Path::new("/p/crates/demo/Cargo.toml"), MANIFEST);
        assert_eq!(
            roots,
            [p("/p/crates/demo/tools/build.rs"), p("/p/crates/demo/src/core.rs"), p("/p/crates/demo/src/cli/entry.rs"), p("/p/crates/demo/demos/first.rs")]
        );
        // A dependency's `path` is not a target, and a comment is not read.
        assert!(!roots.iter().any(|root| root.ends_with("serde") || root.ends_with("this.rs")));
        assert!(named_roots(Path::new("/p/Cargo.toml"), "").is_empty());
    }

    #[test]
    fn a_crate_root_is_named_by_the_manifest_or_found_by_convention() {
        let manifest = Path::new("/p/Cargo.toml");
        let root = |file: &str, text: &str| is_crate_root(manifest, text, Path::new(file));
        // Named.
        assert!(root("/p/src/core.rs", "[lib]\npath = \"src/core.rs\"\n"));
        assert!(!root("/p/src/core.rs", ""), "not a root unless the manifest says so");
        // By convention, with any manifest.
        for file in ["/p/src/lib.rs", "/p/src/main.rs", "/p/build.rs", "/p/src/bin/tool.rs", "/p/src/bin/tool/main.rs", "/p/examples/demo.rs", "/p/tests/it.rs", "/p/benches/speed/main.rs"] {
            assert!(root(file, ""), "{file}");
        }
        // Not roots: a module beside a target, a file deeper, another package.
        for file in ["/p/src/walk.rs", "/p/src/bin/tool/args.rs", "/p/tests/common/mod.rs", "/p/src/nested/main.rs", "/other/src/lib.rs"] {
            assert!(!root(file, ""), "{file}");
        }
    }

    #[test]
    fn strings_and_comments_are_read_as_toml_writes_them() {
        assert_eq!(string_value(" \"a/b.rs\" "), Some("a/b.rs".into()));
        assert_eq!(string_value("'a\\b.rs'"), Some("a\\b.rs".into()), "a literal string keeps its backslash");
        assert_eq!(string_value("\"a\\\\b.rs\""), Some("a\\b.rs".into()));
        assert_eq!(string_value("true"), None);
        assert_eq!(strip_comment("path = \"a#b.rs\" # note"), "path = \"a#b.rs\" ");
        assert_eq!(strip_comment("# all of it"), "");
    }
}
