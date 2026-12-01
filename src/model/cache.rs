//! The constructs of the files that are open, found once and kept while the
//! text does not change.
//!
//! A relation between two constructs is built from what the canvas knows of a
//! link: a file and a line (or a name on a line). [`FileConstructs`] answers
//! "which construct is on this line?" for one file.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use rayon::prelude::*;

use super::{Construct, ConstructKey, ConstructKind};
use crate::analysis::scopes;

/// A file's constructs (the file itself first) and where its lines start.
#[derive(Debug, Clone)]
pub struct FileConstructs {
    constructs: Vec<Construct>,
    /// Where each construct is in `constructs`, by its key.
    by_key: HashMap<ConstructKey, u32>,
    line_starts: Vec<usize>,
    len: usize,
}

impl FileConstructs {
    /// Reads `text`, the contents of the file at `relative` (its path from the
    /// project root, which its keys start with).
    pub fn new(relative: &Path, text: &str) -> Self {
        let mut line_starts = vec![0];
        line_starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        let constructs = scopes::extract(relative, text);
        let mut by_key = HashMap::with_capacity(constructs.len());
        for (at, construct) in constructs.iter().enumerate() {
            // The first with a key is the one a scan would find.
            by_key.entry(construct.key.clone()).or_insert(at as u32);
        }
        Self { constructs, by_key, line_starts, len: text.len() }
    }

    /// The construct of the file itself.
    pub fn file(&self) -> &Construct {
        &self.constructs[0]
    }

    /// Every construct, the file first, then in source order.
    pub fn all(&self) -> &[Construct] {
        &self.constructs
    }

    pub fn get(&self, key: &ConstructKey) -> Option<&Construct> {
        self.by_key.get(key).map(|&at| &self.constructs[at as usize])
    }

    /// The innermost construct whose lines include `line` (0-based). The
    /// `{header}` and `{footer}` rows of a container belong to the container.
    /// A line that belongs to no construct (a blank line, a comment) belongs
    /// to the file.
    pub fn innermost_at_line(&self, line: usize) -> &Construct {
        self.constructs[1..]
            .iter()
            .rev()
            .find(|construct| {
                !matches!(construct.kind, ConstructKind::Header | ConstructKind::Footer)
                    && (construct.lines.start..=construct.lines.end).contains(&line)
            })
            .unwrap_or_else(|| self.file())
    }

    /// The construct declared on `line`: the one whose declaration (after its
    /// doc comments and attributes) starts there. Containers' rows do not count.
    pub fn declared_at_line(&self, line: usize) -> Option<&Construct> {
        self.constructs[1..].iter().find(|construct| {
            construct.decl_line == line
                && !matches!(construct.kind, ConstructKind::Header | ConstructKind::Footer)
        })
    }

    /// The bytes of the file at `column` bytes into `line`, kept inside the line.
    pub fn byte_of(&self, line: usize, column: usize) -> usize {
        let range = self.line_bytes(line);
        (range.start + column).min(range.end)
    }

    /// The bytes of `line`, without its line break.
    pub fn line_bytes(&self, line: usize) -> Range<usize> {
        let start = self.line_starts.get(line).copied().unwrap_or(self.len);
        let next = self.line_starts.get(line + 1).copied().unwrap_or(self.len);
        // A line that is followed by another loses its `\n`.
        let end = if self.line_starts.get(line + 1).is_some() { next - 1 } else { next };
        start..end.max(start)
    }
}

/// A file to read the constructs of, for [`ConstructCache::fill`].
#[derive(Debug, Clone, Copy)]
pub struct Job<'a> {
    pub id: u64,
    /// The hash of `text`.
    pub hash: u64,
    pub path: &'a Path,
    pub text: &'a str,
}

/// [`FileConstructs`] per open file, kept while the file's text is the same.
#[derive(Debug, Default)]
pub struct ConstructCache {
    files: HashMap<u64, (u64, Arc<FileConstructs>)>,
    /// Grows whenever a file is read, read again or forgotten.
    revision: u64,
}

impl ConstructCache {
    /// The constructs of file `id`, read again when `hash` (of its text) is not
    /// the one they were read from. `root` is the project root the keys are
    /// relative to; a file outside it keeps its whole path.
    pub fn get(&mut self, id: u64, hash: u64, path: &Path, root: Option<&Path>, text: &str) -> Arc<FileConstructs> {
        if let Some((known, constructs)) = self.files.get(&id)
            && *known == hash
        {
            return constructs.clone();
        }
        let relative = root.and_then(|root| path.strip_prefix(root).ok()).unwrap_or(path);
        let constructs = Arc::new(FileConstructs::new(relative, text));
        self.files.insert(id, (hash, constructs.clone()));
        self.revision += 1;
        constructs
    }

    /// A number that is the same while the cache holds the same constructs.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Reads the files of `jobs` that are not known yet (or whose text has
    /// changed), several at a time: reading the constructs of a project of
    /// hundreds of files takes most of a second on one thread.
    pub fn fill(&mut self, jobs: &[Job<'_>], root: Option<&Path>) {
        let missing: Vec<&Job<'_>> = jobs
            .iter()
            .filter(|job| self.files.get(&job.id).is_none_or(|(hash, _)| *hash != job.hash))
            .collect();
        let _span = (!missing.is_empty()).then(|| tracing::debug_span!("read constructs", files = missing.len()).entered());
        let read: Vec<(u64, u64, Arc<FileConstructs>)> = missing
            .par_iter()
            .map(|job| {
                let relative = root.and_then(|root| job.path.strip_prefix(root).ok()).unwrap_or(job.path);
                (job.id, job.hash, Arc::new(FileConstructs::new(relative, job.text)))
            })
            .collect();
        self.revision += u64::from(!read.is_empty());
        for (id, hash, constructs) in read {
            self.files.insert(id, (hash, constructs));
        }
    }

    /// The constructs of file `id` if they were read from the text whose hash
    /// is `hash`.
    pub fn current(&self, id: u64, hash: u64) -> Option<Arc<FileConstructs>> {
        self.files.get(&id).filter(|(known, _)| *known == hash).map(|(_, constructs)| constructs.clone())
    }

    /// Keeps constructs read elsewhere (on a worker thread) for file `id`,
    /// whose text has the hash `hash`.
    pub fn insert(&mut self, id: u64, hash: u64, constructs: Arc<FileConstructs>) {
        self.files.insert(id, (hash, constructs));
        self.revision += 1;
    }

    /// The constructs of file `id`, if they have been read.
    pub fn read(&self, id: u64) -> Option<Arc<FileConstructs>> {
        self.files.get(&id).map(|(_, constructs)| constructs.clone())
    }

    /// Forgets the files `keep` says are gone.
    pub fn retain(&mut self, mut keep: impl FnMut(u64) -> bool) {
        let before = self.files.len();
        self.files.retain(|&id, _| keep(id));
        self.revision += u64::from(self.files.len() != before);
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "use std::fmt;\n\n/// A counter.\npub struct Counter {\n    n: u8,\n}\n\nimpl Counter {\n    pub fn read(&self) -> u8 {\n        self.n\n    }\n}\n";

    fn constructs() -> FileConstructs {
        FileConstructs::new(Path::new("src/lib.rs"), SOURCE)
    }

    fn key_at(file: &FileConstructs, line: usize) -> String {
        file.innermost_at_line(line).key.to_string()
    }

    #[test]
    fn a_construct_is_found_by_its_key_and_an_unknown_key_by_none() {
        let file = constructs();
        for construct in file.all() {
            assert_eq!(file.get(&construct.key).map(|found| &found.key), Some(&construct.key));
        }
        assert_eq!(file.get(&file.file().key).map(|found| found.kind), Some(ConstructKind::File));
        assert!(file.get(&ConstructKey::new("src/lib.rs::Missing")).is_none());
    }

    #[test]
    fn a_line_belongs_to_the_innermost_construct_that_covers_it() {
        let file = constructs();
        assert_eq!(key_at(&file, 0), "src/lib.rs::import.1");
        assert_eq!(key_at(&file, 2), "src/lib.rs::Counter", "the doc comment is the struct's");
        assert_eq!(key_at(&file, 4), "src/lib.rs::Counter::n", "a field is inside its struct");
        assert_eq!(key_at(&file, 9), "src/lib.rs::impl Counter::read()", "the body of a method");
        assert_eq!(key_at(&file, 8), "src/lib.rs::impl Counter::read()");
    }

    #[test]
    fn a_container_row_belongs_to_the_container_and_a_blank_line_to_the_file() {
        let file = constructs();
        assert_eq!(key_at(&file, 3), "src/lib.rs::Counter", "the `pub struct` line is the header row");
        assert_eq!(key_at(&file, 5), "src/lib.rs::Counter", "the closing brace is the footer row");
        assert_eq!(key_at(&file, 7), "src/lib.rs::impl Counter");
        assert_eq!(key_at(&file, 1), "src/lib.rs", "a blank line");
        assert_eq!(key_at(&file, 99), "src/lib.rs", "past the end");
    }

    #[test]
    fn a_name_on_a_line_is_found_by_the_line_it_is_declared_on() {
        let file = constructs();
        assert_eq!(file.declared_at_line(3).unwrap().key.as_str(), "src/lib.rs::Counter");
        assert_eq!(file.declared_at_line(8).unwrap().key.as_str(), "src/lib.rs::impl Counter::read()");
        assert!(file.declared_at_line(2).is_none(), "the doc comment is not the declaration");
        assert!(file.declared_at_line(1).is_none());
    }

    #[test]
    fn columns_become_bytes_of_the_file() {
        let file = constructs();
        let at = file.byte_of(8, 11);
        assert_eq!(&SOURCE[at..at + 4], "read");
        assert_eq!(&SOURCE[file.line_bytes(0)], "use std::fmt;");
        assert_eq!(file.byte_of(0, 999), file.line_bytes(0).end, "kept inside the line");
        let last = file.line_bytes(11);
        assert_eq!(&SOURCE[last.clone()], "}");
        assert_eq!(file.line_bytes(99), SOURCE.len()..SOURCE.len());
    }

    #[test]
    fn the_cache_keeps_a_file_until_its_text_changes_and_makes_keys_relative() {
        let mut cache = ConstructCache::default();
        let root = Path::new("/work/project");
        let path = Path::new("/work/project/src/lib.rs");
        let first = cache.get(1, 10, path, Some(root), SOURCE);
        assert_eq!(first.file().key.as_str(), "src/lib.rs");
        let again = cache.get(1, 10, path, Some(root), "ignored: same hash");
        assert!(Arc::ptr_eq(&first, &again));
        let changed = cache.get(1, 11, path, Some(root), "fn a() {}\n");
        assert!(!Arc::ptr_eq(&first, &changed));
        assert!(changed.get(&ConstructKey::new("src/lib.rs::a()")).is_some());
        let outside = cache.get(2, 1, Path::new("/elsewhere/x.rs"), Some(root), "fn b() {}\n");
        // A file outside the root keeps the rest of its path (a key has no leading `/`).
        assert_eq!(outside.file().key.file_part(), "elsewhere/x.rs");
        assert_eq!(cache.len(), 2);
        cache.retain(|id| id == 2);
        assert_eq!(cache.len(), 1);
        assert!(!cache.is_empty());
    }

    #[test]
    fn many_files_are_read_at_once_and_only_the_ones_that_changed_are_read_again() {
        let texts: Vec<String> = (0..40).map(|n| format!("pub fn f{n}() {{}}\n")).collect();
        let paths: Vec<std::path::PathBuf> = (0..40).map(|n| std::path::PathBuf::from(format!("/p/src/m{n}.rs"))).collect();
        let jobs: Vec<Job<'_>> = (0..40)
            .map(|n| Job { id: n as u64, hash: 1, path: &paths[n], text: &texts[n] })
            .collect();
        let mut cache = ConstructCache::default();
        cache.fill(&jobs, Some(Path::new("/p")));
        assert_eq!(cache.len(), 40);
        let third = cache.read(3).unwrap();
        assert!(third.get(&ConstructKey::new("src/m3.rs::f3()")).is_some());
        // The same jobs read nothing again; one changed text reads that file only.
        cache.fill(&jobs, Some(Path::new("/p")));
        assert!(Arc::ptr_eq(&third, &cache.read(3).unwrap()));
        let mut changed = jobs.clone();
        changed[3].hash = 2;
        cache.fill(&changed, Some(Path::new("/p")));
        assert!(!Arc::ptr_eq(&third, &cache.read(3).unwrap()));
        assert!(Arc::ptr_eq(&cache.read(4).unwrap(), &cache.read(4).unwrap()));
        assert!(cache.read(99).is_none());
    }
}
