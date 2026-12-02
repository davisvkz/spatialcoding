//! The local import links of the whole loaded folder, kept between frames.
//!
//! The File nodes panel and the command palette ask every frame whether the
//! selection has importers or imports left to open
//! ([`crate::workspace::import_neighbours`]). Working that out reads every
//! file of the folder and parses it, which took a second a frame on this
//! repository. The links are now worked out on a worker thread and kept:
//! again each time the folder's file list is read again
//! ([`crate::workspace::folder_text_files`] hands out a new list after a disk
//! change, a Git refresh or an ignore-list change), with the previous links
//! serving until the worker answers. Only a folder whose links were never
//! worked out has none to serve: [`import_links_if_ready`] (the panel, every
//! frame) says so, and [`import_links`] (an action, once) waits for them
//! (decision-197).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};

use crate::analysis::dependencies::{local, OpenFiles};
use crate::edges::style::RelationshipType;
use crate::fs::loader::read_file_content;
use crate::state::AppState;

/// `(importer, imported)` pairs, sorted and without repeats.
pub type ImportLinks = Rc<Vec<(PathBuf, PathBuf)>>;

/// The links of the loaded folder and the worker working out newer ones.
#[derive(Default)]
pub struct FolderImports {
    root: Option<PathBuf>,
    /// The file list `links` was worked out from.
    list: Option<Rc<Vec<PathBuf>>>,
    links: ImportLinks,
    job: Option<Job>,
}

struct Job {
    root: PathBuf,
    list: Rc<Vec<PathBuf>>,
    receiver: mpsc::Receiver<Vec<(PathBuf, PathBuf)>>,
}

impl FolderImports {
    /// Takes in the worker's answer. Returns whether a worker is still busy.
    pub fn poll(&mut self) -> bool {
        let Some(job) = &self.job else { return false };
        match job.receiver.try_recv() {
            Ok(links) => {
                let job = self.job.take().expect("checked above");
                self.install(job.root, job.list, links);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => {
                crate::telemetry::worker_lost("folder imports");
                self.job = None;
                false
            }
        }
    }

    fn install(&mut self, root: PathBuf, list: Rc<Vec<PathBuf>>, links: Vec<(PathBuf, PathBuf)>) {
        self.root = Some(root);
        self.list = Some(list);
        self.links = Rc::new(links);
    }

    /// Starts a worker for `list` unless one already works on it.
    fn ensure_job(&mut self, root: &Path, list: &Rc<Vec<PathBuf>>) {
        if !self.job.as_ref().is_some_and(|job| job.root == root && Rc::ptr_eq(&job.list, list)) {
            self.job = Some(spawn(root, list));
        }
    }

    /// The links of `root` for the file list `list`: the kept ones when they
    /// were worked out from that very list, else the kept ones of the same
    /// folder while a worker works out the new ones. For a folder whose links
    /// were never worked out: `None` while a worker does, or with `wait`,
    /// its answer (or the links worked out here when none was running).
    fn links_for(&mut self, root: &Path, list: &Rc<Vec<PathBuf>>, wait: bool) -> Option<ImportLinks> {
        self.poll();
        if self.root.as_deref() == Some(root) {
            if !self.list.as_ref().is_some_and(|kept| Rc::ptr_eq(kept, list)) {
                self.ensure_job(root, list);
            }
            return Some(self.links.clone());
        }
        if !wait {
            self.ensure_job(root, list);
            return None;
        }
        let running = self.job.take().filter(|job| job.root == root && Rc::ptr_eq(&job.list, list));
        let links = match running.map(|job| job.receiver.recv()) {
            Some(Ok(links)) => links,
            _ => work_out(root, list),
        };
        self.install(root.to_path_buf(), list.clone(), links);
        Some(self.links.clone())
    }
}

/// The import links of the loaded folder (empty with no folder). Waits for
/// them when this folder's were never worked out: for actions, run once.
pub fn import_links(state: &AppState) -> ImportLinks {
    let Some(root) = state.loaded_dir.as_deref() else { return ImportLinks::default() };
    let list = crate::workspace::folder_text_files(state);
    state.folder_imports.borrow_mut().links_for(root, &list, true).unwrap_or_default()
}

/// Like [`import_links`] without waiting: `None` while this folder's links
/// are worked out for the first time. For what is drawn every frame.
pub fn import_links_if_ready(state: &AppState) -> Option<ImportLinks> {
    let Some(root) = state.loaded_dir.as_deref() else { return Some(ImportLinks::default()) };
    let list = crate::workspace::folder_text_files(state);
    state.folder_imports.borrow_mut().links_for(root, &list, false)
}

/// Takes in a finished worker's links; true while one is still busy, so the
/// shell keeps repainting until they are in.
pub fn poll(state: &AppState) -> bool {
    state.folder_imports.borrow_mut().poll()
}

fn spawn(root: &Path, list: &Rc<Vec<PathBuf>>) -> Job {
    let (sender, receiver) = mpsc::channel();
    let (worker_root, paths) = (root.to_path_buf(), list.as_ref().clone());
    std::thread::spawn(move || {
        let _ = sender.send(work_out(&worker_root, &paths));
    });
    Job { root: root.to_path_buf(), list: list.clone(), receiver }
}

/// Reads `paths` from disk and keeps the links the local analysis resolves
/// as imports.
fn work_out(root: &Path, paths: &[PathBuf]) -> Vec<(PathBuf, PathBuf)> {
    let span = tracing::info_span!("folder imports", files = paths.len(), links = tracing::field::Empty);
    let _entered = span.enter();
    let files: Vec<(PathBuf, String)> = paths
        .iter()
        .filter_map(|path| read_file_content(path).ok().map(|text| (path.clone(), text)))
        .collect();
    let open = OpenFiles::new(files.iter().map(|(path, text)| (path.as_path(), text.as_str())));
    let mut links: Vec<(PathBuf, PathBuf)> = local::links(root, &open)
        .into_iter()
        .filter(|link| link.relationship == RelationshipType::Imports)
        .map(|link| (link.source, link.target))
        .collect();
    links.sort();
    links.dedup();
    span.record("links", links.len());
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn state_in(root: &Path) -> AppState {
        AppState { loaded_dir: Some(root.to_path_buf()), ..Default::default() }
    }

    /// Polls until the worker's links are in.
    fn settle(state: &AppState) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while poll(state) {
            assert!(std::time::Instant::now() < deadline, "timed out waiting for the folder imports");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn the_same_file_list_does_not_read_the_folder_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let app = write(&root, "web/app.ts", "import { a } from './a';\n");
        let a = write(&root, "web/a.ts", "export const a = 1;\n");
        let b = write(&root, "web/b.ts", "export const b = 1;\n");
        let state = state_in(&root);
        assert_eq!(*import_links(&state), vec![(app.clone(), a.clone())]);

        // Changed on disk, but the file list was not read again: no rereading.
        write(&root, "web/app.ts", "import { b } from './b';\n");
        assert_eq!(*import_links(&state), vec![(app.clone(), a.clone())]);
        assert!(!poll(&state), "no worker for the same list");

        // A new list: the old links serve until the worker's are in.
        state.folder_files_cache.replace(None);
        assert_eq!(*import_links(&state), vec![(app.clone(), a)]);
        settle(&state);
        assert_eq!(*import_links(&state), vec![(app, b)]);
    }

    #[test]
    fn a_folder_never_worked_out_is_not_ready_for_frames_and_waited_for_by_actions() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let app = write(&root, "app.ts", "import { a } from './a';\n");
        let a = write(&root, "a.ts", "export const a = 1;\n");
        let state = state_in(&root);
        assert!(import_links_if_ready(&state).is_none(), "a frame does not wait");
        assert!(poll(&state) || import_links_if_ready(&state).is_some(), "a worker was started");
        // An action waits for that worker's answer.
        assert_eq!(*import_links(&state), vec![(app.clone(), a.clone())]);
        assert!(!poll(&state));
        assert_eq!(*import_links_if_ready(&state).unwrap(), vec![(app, a)]);
    }

    #[test]
    fn another_folder_never_serves_the_links_of_the_last_one() {
        let first_dir = tempfile::tempdir().unwrap();
        let second_dir = tempfile::tempdir().unwrap();
        let first = std::fs::canonicalize(first_dir.path()).unwrap();
        let second = std::fs::canonicalize(second_dir.path()).unwrap();
        write(&first, "app.ts", "import { a } from './a';\n");
        write(&first, "a.ts", "export const a = 1;\n");
        let main = write(&second, "main.ts", "import { u } from './u';\n");
        let u = write(&second, "u.ts", "export const u = 1;\n");
        let mut state = state_in(&first);
        assert_eq!(import_links(&state).len(), 1);

        state.loaded_dir = Some(second.clone());
        state.folder_files_cache.replace(None);
        assert!(import_links_if_ready(&state).is_none(), "no links of the other folder");
        settle(&state);
        assert_eq!(*import_links_if_ready(&state).unwrap(), vec![(main, u)]);
    }
}
