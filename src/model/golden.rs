//! The model against the construct keys the Etchpad showed.
//!
//! `tests/fixtures/etchpad_construct_keys.txt` holds the `data-construct-key`
//! of every Rust construct in the Etchpad's 12 public replays, with the
//! project and commit it was shown on. The test builds the model of those
//! projects and looks each key up. It needs the projects checked out at
//! those commits, so it only runs when asked:
//!
//! ```text
//! SPATIALCODING_FIXTURES=/path/with cargo test --lib model::golden -- --ignored
//! ```
//!
//! where the directory holds one checkout per `<repo>@<commit>`, such as
//! `ripgrep@4649aa970061`, `fd@4f8177877446`, `log@6e1735597bb2` and
//! `ripgrep@9d738ad0c009` (see doc-2, Testing guide).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{ConstructKey, Model};

const KEYS: &str = include_str!("../../tests/fixtures/etchpad_construct_keys.txt");

/// Keys the Etchpad showed that the model does not produce, and why. Each one
/// is a decision about the Etchpad's rules the replays do not reveal.
const KNOWN_GAPS: &[(&str, &str)] = &[];

fn rust_files(root: &Path) -> Vec<(PathBuf, Arc<str>)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(PathBuf, Arc<str>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if name != ".git" && name != "target" {
                    walk(&path, root, out);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                out.push((path.strip_prefix(root).unwrap().to_owned(), Arc::from(text)));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn the_fixture_lists_keys_for_four_checkouts() {
    let groups: BTreeMap<_, usize> = KEYS
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| {
            let mut parts = line.splitn(3, '\t');
            (format!("{}@{}", parts.next().unwrap(), parts.next().unwrap()), 1)
        })
        .fold(BTreeMap::new(), |mut acc, (group, n)| {
            *acc.entry(group).or_insert(0) += n;
            acc
        });
    assert_eq!(
        groups.keys().map(String::as_str).collect::<Vec<_>>(),
        ["fd@4f8177877446", "log@6e1735597bb2", "ripgrep@4649aa970061", "ripgrep@9d738ad0c009"]
    );
    assert!(groups.values().all(|&n| n > 10));
}

#[test]
#[ignore = "needs SPATIALCODING_FIXTURES, a directory of <repo>@<commit> checkouts"]
fn the_model_has_every_key_the_etchpad_showed() {
    let Some(base) = std::env::var_os("SPATIALCODING_FIXTURES") else {
        panic!("set SPATIALCODING_FIXTURES to a directory with <repo>@<commit> checkouts");
    };
    let mut wanted: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for line in KEYS.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let mut parts = line.splitn(3, '\t');
        let (repo, commit, key) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        wanted.entry(format!("{repo}@{commit}")).or_default().push(key);
    }

    let (mut total, mut found) = (0, 0);
    let mut report = String::new();
    for (checkout, keys) in &wanted {
        let root = Path::new(&base).join(checkout);
        assert!(root.is_dir(), "missing checkout {}", root.display());
        let model = Model::build(rust_files(&root), 1);
        let mut missing = Vec::new();
        for key in keys {
            total += 1;
            if model.contains(&ConstructKey::new(*key)) {
                found += 1;
            } else if !KNOWN_GAPS.iter().any(|(gap, _)| gap == key) {
                missing.push(*key);
            } else {
                found += 1;
            }
        }
        report.push_str(&format!("{checkout}: {}/{} keys\n", keys.len() - missing.len(), keys.len()));
        for key in missing {
            report.push_str(&format!("  missing {key}\n"));
        }
    }
    eprintln!("{found}/{total} keys\n{report}");
    assert!(!report.contains("  missing "), "{found}/{total}\n{report}");
}
