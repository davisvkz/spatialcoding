//! The positions the user gave to files, remembered for the project.
//!
//! Dragging a file (or a folder, which drags its files) **pins** it where it
//! was dropped. The layout computes the rest and puts the pinned files back,
//! so a position survives opening and closing other files, and, when the app
//! keeps its settings, it survives a restart: the pins of a project are in a
//! file of their own, `layouts/<16 hex of the root's SHA-256>.json` next to
//! the settings, so that positions, which change all the time, do not make
//! `settings.json` change.
//!
//! Module and Code lay the files out as their cards, the other levels as
//! their source (see [`Shape`]), so a file has two places, and its pins are
//! kept apart: a pin made at one shape is used at that shape only.
//!
//! A pin is keyed by the file's path from the project root, with `/`, the
//! same text a [`ConstructKey`](crate::model::ConstructKey) of a file starts
//! with, so it does not depend on where the project is on disk or on the ids
//! the files got when they were opened.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::nodes::file_node::Shape;

/// The version of the pins file. Version 2 added the session; a version 1
/// file is read as one without a session. Version 3 added the pins of the
/// files drawn as their cards; an older file has only the others.
pub const VERSION: u32 = 3;

/// What was on the canvas when the project was last used: the files that
/// were open, where the camera was and the detail level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Paths from the project root, with `/`, sorted.
    pub open: Vec<String>,
    /// The camera: its offset and its zoom.
    pub offset: [f32; 2],
    pub zoom: f32,
    /// The detail level by its name. Old sessions may contain `classic`.
    pub level: String,
}

/// A file's path from `root`, with `/` on every platform; `None` for a path
/// outside the root.
pub fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[derive(Serialize, Deserialize)]
struct PinsFile {
    version: u32,
    /// Where the project was when the file was written; for a person reading it.
    root: String,
    files: BTreeMap<String, [f32; 2]>,
    /// The pins made while the files were drawn as their cards.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    cards: BTreeMap<String, [f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<Session>,
}

#[derive(Debug, Default, Clone)]
pub struct PinStore {
    root: Option<PathBuf>,
    /// The pins of the files drawn as their source.
    pins: BTreeMap<String, [f32; 2]>,
    /// The pins of the files drawn as their cards.
    cards: BTreeMap<String, [f32; 2]>,
    /// The shape the pins are read and made at now.
    shape: Shape,
    /// The directory the pins file goes in; `None` keeps them in memory only.
    directory: Option<PathBuf>,
    changed: bool,
    session: Option<Session>,
}

impl PinStore {
    /// The pins of the project at `root`, read from `directory` when there is
    /// one. A file that is missing or unreadable gives no pins; pins of files
    /// that are no longer in the project are dropped.
    pub fn for_root(root: &Path, directory: Option<PathBuf>) -> Self {
        let mut store = Self { root: Some(root.to_owned()), directory, ..Self::default() };
        if let Some(file) = store.file() {
            match std::fs::read_to_string(&file) {
                Ok(text) => match serde_json::from_str::<PinsFile>(&text) {
                    Ok(read) if read.version <= VERSION => {
                        store.pins = read.files.into_iter().filter(|(relative, _)| root.join(relative).exists()).collect();
                        store.cards = read.cards.into_iter().filter(|(relative, _)| root.join(relative).exists()).collect();
                        store.session = read.session.map(|mut session| {
                            session.open.retain(|relative| root.join(relative).is_file());
                            session
                        });
                    }
                    Ok(read) => tracing::warn!(file = %file.display(), version = read.version, "the pins file is of a newer version"),
                    Err(error) => tracing::warn!(file = %file.display(), %error, "the pins file is not readable"),
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => tracing::warn!(file = %file.display(), %error, "the pins file could not be read"),
            }
        }
        store
    }

    /// The pins file of the project at `root` in `directory`.
    pub fn file_for(directory: &Path, root: &Path) -> PathBuf {
        let digest = Sha256::digest(root.to_string_lossy().as_bytes());
        let name: String = digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
        directory.join(format!("{name}.json"))
    }

    fn file(&self) -> Option<PathBuf> {
        Some(Self::file_for(self.directory.as_ref()?, self.root.as_ref()?))
    }

    /// What was on the canvas when the project was last used, if it was kept.
    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// Remembers what is on the canvas; written with the pins when it differs
    /// from what was remembered. `None` forgets it.
    pub fn set_session(&mut self, session: Option<Session>) {
        if self.session != session {
            self.session = session;
            self.changed = true;
        }
    }

    /// The path of a file of the project from its relative path.
    pub fn absolute(&self, relative: &str) -> Option<PathBuf> {
        Some(self.root.as_ref()?.join(relative))
    }

    /// The shape the pins are for now.
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// Reads and makes the pins of `shape` from now on.
    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
    }

    fn active(&self) -> &BTreeMap<String, [f32; 2]> {
        match self.shape {
            Shape::Source => &self.pins,
            Shape::Cards => &self.cards,
        }
    }

    fn active_mut(&mut self) -> &mut BTreeMap<String, [f32; 2]> {
        match self.shape {
            Shape::Source => &mut self.pins,
            Shape::Cards => &mut self.cards,
        }
    }

    /// The pinned position of the file at `path` at the current shape, if
    /// it is pinned there.
    pub fn get(&self, path: &Path) -> Option<egui::Pos2> {
        let key = relative_to(self.root.as_ref()?, path)?;
        self.active().get(&key).map(|[x, y]| egui::pos2(*x, *y))
    }

    /// Pins the file at `path` at `position`, at the current shape. A file
    /// outside the project is not pinned.
    pub fn pin(&mut self, path: &Path, position: egui::Pos2) {
        let Some(key) = self.root.as_ref().and_then(|root| relative_to(root, path)) else { return };
        let value = [position.x, position.y];
        if self.active_mut().insert(key, value) != Some(value) {
            self.changed = true;
        }
    }

    pub fn unpin(&mut self, path: &Path) {
        if let Some(key) = self.root.as_ref().and_then(|root| relative_to(root, path))
            && self.active_mut().remove(&key).is_some()
        {
            self.changed = true;
        }
    }

    /// Forgets every pin of the project, at both shapes.
    pub fn clear(&mut self) {
        if !self.pins.is_empty() || !self.cards.is_empty() {
            self.pins.clear();
            self.cards.clear();
            self.changed = true;
        }
    }

    /// The pins at the current shape.
    pub fn len(&self) -> usize {
        self.active().len()
    }

    pub fn is_empty(&self) -> bool {
        self.active().is_empty()
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Whether the pins differ from what was last written.
    pub fn is_changed(&self) -> bool {
        self.changed
    }

    /// Writes the pins when they changed and there is somewhere to write them:
    /// to a temporary file first, then over the real one, so a crash does not
    /// leave half a file. A failure is logged and tried again later.
    pub fn save_if_changed(&mut self) {
        if !self.changed {
            return;
        }
        let (Some(file), Some(root)) = (self.file(), self.root.as_ref()) else {
            self.changed = false;
            return;
        };
        let text = serde_json::to_string_pretty(&PinsFile {
            version: VERSION,
            root: root.to_string_lossy().into_owned(),
            files: self.pins.clone(),
            cards: self.cards.clone(),
            session: self.session.clone(),
        })
        .unwrap_or_default();
        let result = (|| {
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let temporary = file.with_extension("json.tmp");
            std::fs::write(&temporary, text)?;
            std::fs::rename(&temporary, &file)
        })();
        match result {
            Ok(()) => self.changed = false,
            Err(error) => tracing::warn!(file = %file.display(), %error, "could not write the pins file"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("project");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(root.join("src/b.rs"), "fn b() {}\n").unwrap();
        (dir, root)
    }

    #[test]
    fn the_session_is_written_with_the_pins_and_a_version_1_file_has_none() {
        let (dir, root) = project();
        let layouts = dir.path().join("layouts");
        let mut pins = PinStore::for_root(&root, Some(layouts.clone()));
        assert_eq!(pins.session(), None);
        let session = Session { open: vec!["src/a.rs".into(), "src/gone.rs".into()], offset: [12.0, -3.5], zoom: 0.65, level: "module".into() };
        pins.set_session(Some(session.clone()));
        assert!(pins.is_changed());
        pins.save_if_changed();
        assert!(!pins.is_changed());
        // The same session again changes nothing.
        pins.set_session(Some(session.clone()));
        assert!(!pins.is_changed());

        // Read back: the file that is gone is not opened again.
        let again = PinStore::for_root(&root, Some(layouts.clone()));
        let read = again.session().expect("the session is kept");
        assert_eq!(read.open, ["src/a.rs"]);
        assert_eq!((read.offset, read.zoom, read.level.as_str()), ([12.0, -3.5], 0.65, "module"));
        assert_eq!(again.absolute("src/a.rs"), Some(root.join("src/a.rs")));

        // A file written before sessions existed is still read.
        let file = PinStore::file_for(&layouts, &root);
        std::fs::write(&file, r#"{"version": 1, "root": "x", "files": {"src/a.rs": [1.0, 2.0]}}"#).unwrap();
        let old = PinStore::for_root(&root, Some(layouts));
        assert_eq!((old.len(), old.session()), (1, None));
        // Forgetting it is a change too.
        let mut pins = again;
        pins.set_session(None);
        assert!(pins.is_changed() && pins.session().is_none());
    }

    #[test]
    fn each_shape_has_its_own_pins_and_a_version_2_file_has_only_the_source_ones() {
        let (dir, root) = project();
        let layouts = dir.path().join("layouts");
        let a = root.join("src/a.rs");
        let mut pins = PinStore::for_root(&root, Some(layouts.clone()));
        pins.pin(&a, egui::pos2(1.0, 2.0));
        pins.set_shape(Shape::Cards);
        assert_eq!(pins.get(&a), None, "a pin made at the source shape is not one at the cards shape");
        pins.pin(&a, egui::pos2(300.0, 400.0));
        assert_eq!(pins.get(&a), Some(egui::pos2(300.0, 400.0)));
        pins.save_if_changed();

        let mut again = PinStore::for_root(&root, Some(layouts.clone()));
        assert_eq!(again.shape(), Shape::Source);
        assert_eq!(again.get(&a), Some(egui::pos2(1.0, 2.0)));
        again.set_shape(Shape::Cards);
        assert_eq!(again.get(&a), Some(egui::pos2(300.0, 400.0)));
        again.clear();
        assert!(again.is_empty());
        again.set_shape(Shape::Source);
        assert!(again.is_empty(), "forgetting the pins forgets both shapes");

        let file = PinStore::file_for(&layouts, &root);
        std::fs::write(&file, r#"{"version": 2, "root": "x", "files": {"src/a.rs": [5.0, 6.0]}}"#).unwrap();
        let mut old = PinStore::for_root(&root, Some(layouts));
        assert_eq!(old.get(&a), Some(egui::pos2(5.0, 6.0)));
        old.set_shape(Shape::Cards);
        assert_eq!(old.get(&a), None);
    }

    #[test]
    fn a_path_is_relative_to_the_root_with_slashes() {
        let root = Path::new("/work/project");
        assert_eq!(relative_to(root, Path::new("/work/project/src/a.rs")).as_deref(), Some("src/a.rs"));
        assert_eq!(relative_to(root, Path::new("/work/project/Cargo.toml")).as_deref(), Some("Cargo.toml"));
        assert_eq!(relative_to(root, Path::new("/work/other/a.rs")), None);
        assert_eq!(relative_to(root, Path::new("/work/project")), None, "the root is not a file");
    }

    #[test]
    fn a_pin_is_found_by_path_and_changes_only_when_it_moves() {
        let (_dir, root) = project();
        let mut pins = PinStore::for_root(&root, None);
        assert!(pins.is_empty() && !pins.is_changed());
        let a = root.join("src/a.rs");
        pins.pin(&a, egui::pos2(10.0, 20.0));
        assert_eq!(pins.get(&a), Some(egui::pos2(10.0, 20.0)));
        assert!(pins.is_changed());
        pins.save_if_changed();
        assert!(!pins.is_changed(), "nothing to write to: forgotten");
        pins.pin(&a, egui::pos2(10.0, 20.0));
        assert!(!pins.is_changed(), "the same place is not a change");
        pins.pin(&a, egui::pos2(11.0, 20.0));
        assert!(pins.is_changed());
        assert_eq!(pins.get(&root.join("src/b.rs")), None);
        pins.pin(Path::new("/elsewhere/c.rs"), egui::pos2(1.0, 1.0));
        assert_eq!(pins.len(), 1, "a file outside the project is not pinned");
        pins.unpin(&a);
        assert!(pins.is_empty());
    }

    #[test]
    fn pins_survive_a_restart_and_the_ones_of_vanished_files_do_not() {
        let (dir, root) = project();
        let layouts = dir.path().join("layouts");
        let mut pins = PinStore::for_root(&root, Some(layouts.clone()));
        pins.pin(&root.join("src/a.rs"), egui::pos2(100.0, -50.5));
        pins.pin(&root.join("src/b.rs"), egui::pos2(0.0, 7.0));
        pins.save_if_changed();
        assert!(!pins.is_changed());
        let file = PinStore::file_for(&layouts, &root);
        assert!(file.exists() && !file.with_extension("json.tmp").exists());
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"src/a.rs\"") && text.contains(&format!("\"version\": {VERSION}")), "{text}");

        let again = PinStore::for_root(&root, Some(layouts.clone()));
        assert_eq!(again.get(&root.join("src/a.rs")), Some(egui::pos2(100.0, -50.5)));
        assert_eq!(again.len(), 2);

        std::fs::remove_file(root.join("src/b.rs")).unwrap();
        let after = PinStore::for_root(&root, Some(layouts));
        assert_eq!(after.len(), 1, "b.rs is gone");
        assert!(after.get(&root.join("src/b.rs")).is_none());
    }

    #[test]
    fn a_project_has_its_own_file_and_a_bad_one_gives_no_pins() {
        let (dir, root) = project();
        let layouts = dir.path().join("layouts");
        let one = PinStore::file_for(&layouts, &root);
        assert_eq!(one, PinStore::file_for(&layouts, &root), "the same root, the same file");
        assert_ne!(one, PinStore::file_for(&layouts, &root.join("src")));
        assert_eq!(one.extension().unwrap(), "json");
        assert_eq!(one.file_stem().unwrap().len(), 16);

        std::fs::create_dir_all(&layouts).unwrap();
        std::fs::write(&one, "{ not json").unwrap();
        assert!(PinStore::for_root(&root, Some(layouts.clone())).is_empty());
        std::fs::write(&one, r#"{"version": 99, "root": "x", "files": {"src/a.rs": [1.0, 2.0]}}"#).unwrap();
        assert!(PinStore::for_root(&root, Some(layouts)).is_empty(), "a newer version is not guessed at");
    }

    #[test]
    fn clearing_forgets_every_pin_and_writes_that_down() {
        let (dir, root) = project();
        let layouts = dir.path().join("layouts");
        let mut pins = PinStore::for_root(&root, Some(layouts.clone()));
        pins.pin(&root.join("src/a.rs"), egui::pos2(1.0, 2.0));
        pins.save_if_changed();
        pins.clear();
        assert!(pins.is_changed());
        pins.save_if_changed();
        assert!(PinStore::for_root(&root, Some(layouts)).is_empty());
    }
}
