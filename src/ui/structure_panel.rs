//! The Structure section of the Changes panel: the diff by construct
//! (`git::structural`).
//!
//! Under the file list of the source being compared it says how many scopes
//! changed in how many files, lists them by file, filters them by what
//! changed (Kind) and by who can see them (Access), shows a scope as it was
//! before, chains the changed scopes into story traces, and isolates them on
//! the canvas: With Context leaves only the files that hold a changed scope,
//! Exact also veils everything in those files that did not change. Isolating
//! hides and veils; it never moves a node.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use egui::RichText;
use similar::{ChangeTag, TextDiff};

use crate::git::repo::GitRepo;
use crate::git::structural::{self, AccessFilter, ChangeState, KindFilter, ScopeChange, Side, StructuralDiff, Trail};
use crate::model::{ConstructKey, Job};
use crate::state::AppState;
use crate::ui::changes_panel::Fetch;
use crate::ui::panel::segmented;
use crate::ui::tokens::tokens;
use crate::ui::widgets;

/// What the canvas shows of the change.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Isolate {
    #[default]
    Off,
    /// The files that hold a changed scope, whole.
    WithContext,
    /// Those files, with everything that did not change veiled.
    Exact,
}

/// What is compared: the repository, the base, the other side and whether
/// white space counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub root: PathBuf,
    /// `None`: the parent of the compared commit, read on the worker.
    pub base: Option<String>,
    pub to: Side,
    pub ignore_whitespace: bool,
}

/// The Structure section's state.
#[derive(Default)]
pub struct StructureState {
    fetch: Option<(Request, Fetch<StructuralDiff>)>,
    pub kind: KindFilter,
    pub access: AccessFilter,
    pub ignore_whitespace: bool,
    pub selected: Option<ConstructKey>,
    pub isolate: Isolate,
    /// The section is open in the panel.
    pub open: bool,
    /// Which answer of `git status` the local comparison was made for.
    read_for: Option<f64>,
}

impl StructureState {
    /// The diff, once it is read.
    pub fn diff(&self) -> Option<&StructuralDiff> {
        self.fetch.as_ref()?.1.value.as_ref()?.as_ref().ok()
    }

    pub fn error(&self) -> Option<&str> {
        match self.fetch.as_ref()?.1.value.as_ref()? {
            Err(message) => Some(message),
            Ok(_) => None,
        }
    }

    pub fn is_loading(&self) -> bool {
        self.fetch.as_ref().is_some_and(|(_, fetch)| fetch.is_loading())
    }

    /// The changes the filters keep.
    pub fn shown(&self) -> Vec<&ScopeChange> {
        self.diff().map(|diff| diff.changes.iter().filter(|change| change.passes(self.kind, self.access)).collect()).unwrap_or_default()
    }

    /// Asks for the diff of `request` unless it is the one already asked for.
    pub fn request(&mut self, request: Request) {
        if self.fetch.as_ref().is_some_and(|(asked, _)| *asked == request) {
            return;
        }
        let work = request.clone();
        let fetch = Fetch::spawn("structural diff", move || {
            let repo = GitRepo::open(&work.root).ok_or("Not a Git repository")?;
            let base = match (&work.base, &work.to) {
                (Some(base), _) => base.clone(),
                (None, Side::Revision(commit)) => crate::git::history::base_of(&repo, commit),
                (None, Side::WorkingTree) => "HEAD".to_owned(),
            };
            structural::compare(&repo, &base, &work.to, work.ignore_whitespace)
        });
        self.fetch = Some((request, fetch));
        self.selected = None;
    }

    /// Forgets the diff: the source has nothing to compare.
    pub fn clear(&mut self) {
        self.fetch = None;
        self.selected = None;
        self.isolate = Isolate::Off;
    }

    /// Reads the same comparison again (the working tree changed).
    fn again(&mut self) {
        if let Some((request, _)) = self.fetch.take() {
            let selected = self.selected.take();
            self.request(request);
            self.selected = selected;
        }
    }

    pub fn poll(&mut self) {
        if let Some((_, fetch)) = &mut self.fetch {
            fetch.poll();
        }
    }
}

/// The path of a changed file, from the repository root, as a node's path.
fn node_of(state: &AppState, root: &Path, file: &str) -> Option<u64> {
    let path = root.join(file);
    state.node_store.file_nodes.values().find(|node| node.path == path).map(|node| node.id)
}

/// The changed scopes of the files on the canvas, by node and by the line
/// each is declared on **now**: a scope is found by its key in the open file,
/// so a comparison of two old commits marks what still exists.
pub fn marks(state: &mut AppState) -> HashMap<u64, HashMap<usize, ChangeState>> {
    let mut found: HashMap<u64, HashMap<usize, ChangeState>> = HashMap::new();
    let Some(root) = state.loaded_dir.clone() else { return found };
    let changes: Vec<(String, ConstructKey, ChangeState)> = state
        .structure
        .shown()
        .into_iter()
        .filter(|change| change.state != ChangeState::Removed)
        .map(|change| (change.file.clone(), change.key.clone(), change.state))
        .collect();
    for (file, key, change) in changes {
        let Some(id) = node_of(state, &root, &file) else { continue };
        if state.constructs.read(id).is_none()
            && let Some(node) = state.node_store.get_file(id)
        {
            let job = Job { id, hash: node.content_hash, path: &node.path, text: &node.content };
            state.constructs.fill(&[job], Some(&root));
        }
        if let Some(line) = state.constructs.read(id).and_then(|file| file.get(&key).map(|construct| construct.decl_line)) {
            found.entry(id).or_default().insert(line, change);
        }
    }
    found
}

/// The files the isolation keeps on the canvas: the ones on it that hold a
/// changed scope. `None` when nothing is isolated.
pub fn isolated_files(state: &AppState) -> Option<HashSet<u64>> {
    if state.structure.isolate == Isolate::Off {
        return None;
    }
    let root = state.loaded_dir.as_deref()?;
    let files: HashSet<&str> = state.structure.shown().into_iter().map(|change| change.file.as_str()).collect();
    Some(files.into_iter().filter_map(|file| node_of(state, root, file)).collect())
}

/// Takes the canvas to a changed scope: its file is opened when it exists on
/// disk, and the scope is found there by its key.
pub fn focus(state: &mut AppState, change: &ScopeChange) {
    state.structure.selected = Some(change.key.clone());
    let Some(root) = state.loaded_dir.clone() else { return };
    let path = root.join(&change.file);
    if !path.is_file() {
        return;
    }
    let id = crate::workspace::open_file(state, &path);
    if let Some(node) = state.node_store.get_file(id) {
        let job = Job { id, hash: node.content_hash, path: &node.path, text: &node.content };
        state.constructs.fill(&[job], Some(&root));
    }
    let line = state.constructs.read(id).and_then(|file| file.get(&change.key).map(|construct| construct.decl_line)).unwrap_or(change.line);
    crate::workspace::focus_location(state, &path, line);
}

/// The story traces of the shown changes, from the relations of the open
/// files.
pub fn traces(state: &AppState) -> Vec<Trail> {
    let changed: Vec<ConstructKey> = state.structure.shown().into_iter().map(|change| change.key.clone()).collect();
    let uses: Vec<(ConstructKey, ConstructKey)> =
        state.relations.relations().iter().map(|relation| (relation.source.clone(), relation.target.clone())).collect();
    structural::story_traces(&changed, &uses)
}

/// Asks for the comparison the Changes panel is on. `base` and `to` are
/// `None` when the source has nothing chosen.
pub fn sync(state: &mut AppState, root: &Path, compared: Option<(Option<String>, Side)>) {
    state.structure.poll();
    // The story traces read the relations of the open files, which the
    // canvas only keeps fresh at the semantic levels.
    crate::workspace::refresh_relations(state);
    let Some((base, to)) = compared else {
        state.structure.clear();
        return;
    };
    let ignore_whitespace = state.structure.ignore_whitespace;
    // The working tree moves: compare again for every new answer of git status.
    if to == Side::WorkingTree && !state.changes.is_loading() && state.changes.requested_at != state.structure.read_for {
        state.structure.read_for = state.changes.requested_at;
        if state.structure.fetch.as_ref().is_some_and(|(asked, _)| asked.to == Side::WorkingTree && asked.base == base) {
            state.structure.again();
            return;
        }
    }
    state.structure.request(Request { root: root.to_path_buf(), base, to, ignore_whitespace });
}

/// What a click asks for, done after drawing.
enum Act {
    Select(ConstructKey),
    /// Reads a story trace in the trace tray.
    Trace(Vec<ConstructKey>),
    Isolate(Isolate),
}

fn state_color(state: ChangeState) -> egui::Color32 {
    let t = tokens();
    match state {
        ChangeState::Added => t.diff_add_hi,
        ChangeState::Modified => t.diff_mod_hi,
        ChangeState::Removed => t.diff_del_hi,
    }
}

/// Draws the section under the files of the compared source.
pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    let theme = state.theme.clone();
    ui.add_space(6.0);
    ui.separator();
    let title = match state.structure.diff() {
        Some(_) => format!("Structure \u{b7} {}", structural::summary_of(state.structure.shown().len(), shown_files(&state.structure))),
        None => "Structure".to_owned(),
    };
    let header = ui.selectable_label(state.structure.open, RichText::new(&title).strong().size(12.0));
    header.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Structure"));
    if header.clicked() {
        state.structure.open = !state.structure.open;
    }
    if !state.structure.open {
        return;
    }
    if state.structure.is_loading() {
        ui.label(RichText::new("Reading the changed scopes\u{2026}").size(11.5).color(theme.text_muted));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        return;
    }
    if let Some(error) = state.structure.error() {
        ui.colored_label(tokens().danger, format!("The structure could not be read: {error}"));
        return;
    }
    let Some(diff) = state.structure.diff().cloned() else {
        ui.label(RichText::new("Choose what to compare above.").size(11.5).color(theme.text_muted));
        return;
    };
    let mut acts: Vec<Act> = Vec::new();

    // What is compared, and how much of it is code.
    let shown: Vec<ScopeChange> = state.structure.shown().into_iter().cloned().collect();
    let files = shown.iter().map(|change| change.file.as_str()).collect::<HashSet<_>>().len();
    ui.label(RichText::new(structural::summary_of(shown.len(), files)).monospace().size(11.0).color(theme.text_primary));
    if shown.len() != diff.changes.len() {
        ui.label(RichText::new(format!("{} of {} with these filters", shown.len(), diff.changes.len())).size(10.5).color(theme.text_muted));
    }
    if !diff.unread.is_empty() {
        let names = diff.unread.join(", ");
        ui.label(RichText::new(format!("{} more changed {} not read as code", diff.unread.len(), if diff.unread.len() == 1 { "file is" } else { "files are" })).size(10.5).color(theme.text_muted))
            .on_hover_text(names);
    }

    // Filters.
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Kind").size(10.5).color(theme.text_muted));
        segmented(ui, &mut state.structure.kind, &[(KindFilter::All, "All kinds"), (KindFilter::Signatures, "Signatures"), (KindFilter::Structures, "Structures")]);
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Access").size(10.5).color(theme.text_muted));
        segmented(ui, &mut state.structure.access, &[(AccessFilter::All, "All access"), (AccessFilter::Public, "Public"), (AccessFilter::PackagePrivate, "Package-private")]);
    });
    ui.checkbox(&mut state.structure.ignore_whitespace, "Hide whitespace").on_hover_text("A scope whose only difference is blanks is not a changed scope.");

    // Isolate.
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Isolate").size(10.5).color(theme.text_muted));
        let mut isolate = state.structure.isolate;
        if segmented(ui, &mut isolate, &[(Isolate::Off, "Whole map"), (Isolate::WithContext, "With Context"), (Isolate::Exact, "Exact")]) {
            acts.push(Act::Isolate(isolate));
        }
    });
    if state.structure.isolate != Isolate::Off {
        ui.horizontal(|ui| {
            widgets::chip(ui, &format!("Diff vs {} \u{b7} isolated", short(&diff.base)), tokens().info);
            if ui.small_button("Stop isolating").clicked() {
                acts.push(Act::Isolate(Isolate::Off));
            }
        });
    }
    ui.add_space(4.0);

    // The changed scopes, by file.
    if shown.is_empty() {
        ui.label(RichText::new(if diff.changes.is_empty() { "No scope changed" } else { "No changed scope passes the filters" }).size(11.5).color(theme.text_muted));
    }
    let mut file = "";
    for change in &shown {
        if change.file != file {
            file = &change.file;
            let count = shown.iter().filter(|other| other.file == file).count();
            ui.add_space(2.0);
            ui.label(RichText::new(format!("{file} ({count})")).monospace().size(10.5).color(theme.text_secondary));
        }
        let selected = state.structure.selected.as_ref() == Some(&change.key);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 3.5, state_color(change.state));
            let label = format!("{}  {}  +{} \u{2212}{}", change.name, change.kind.label(), change.added, change.removed);
            let row = ui.selectable_label(selected, RichText::new(&label).size(11.5));
            let name = format!("{} {} +{} -{}", change.state.label(), change.key, change.added, change.removed);
            row.widget_info(move || egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, name.clone()));
            if row.on_hover_text(format!("{} \u{b7} {}", change.state.label(), change.key)).clicked() {
                acts.push(Act::Select(change.key.clone()));
            }
        });
    }

    // The selected scope as it was before.
    if let Some(change) = state.structure.selected.as_ref().and_then(|key| diff.get(key)).cloned() {
        ui.add_space(6.0);
        before_card(ui, state, &diff.base, &change);
    }

    // Story traces.
    let trails = traces(state);
    ui.add_space(6.0);
    widgets::caps_label(ui, &format!("STORY TRACES ({})", trails.len()), theme.text_muted);
    if trails.is_empty() {
        ui.label(RichText::new("No changed scope uses another one among the open files.").size(10.5).color(theme.text_muted));
    }
    for trail in &trails {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(8.0 * trail.lane as f32);
            if trail.lane > 0 {
                ui.label(RichText::new("Offshoot:").size(10.5).color(theme.text_muted));
            }
            let text = format!("{}  \u{b7}  {} steps", trail.text(), trail.steps.len());
            if ui.add(egui::Button::new(RichText::new(text).monospace().size(10.5)).frame(false)).on_hover_text("Go to the first step").clicked() {
                acts.push(Act::Select(trail.steps[0].clone()));
            }
            let open = ui.add(egui::Button::new(RichText::new("Open in trace").size(10.5)).small()).on_hover_text("Read this trail in the trace tray, at its last step");
            let label = format!("Open in trace: {}", trail.text());
            open.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone()));
            if open.clicked() {
                acts.push(Act::Trace(trail.steps.clone()));
            }
        });
    }

    for act in acts {
        match act {
            Act::Isolate(isolate) => state.structure.isolate = isolate,
            Act::Trace(steps) => {
                if let Err(error) = crate::trace::actions::open_trail(state, steps) {
                    tracing::debug!(%error, "trail not opened");
                }
            }
            Act::Select(key) => {
                if let Some(change) = diff.get(&key).cloned() {
                    focus(state, &change);
                }
            }
        }
    }
}

fn shown_files(structure: &StructureState) -> usize {
    structure.shown().into_iter().map(|change| change.file.as_str()).collect::<HashSet<_>>().len()
}

fn short(revision: &str) -> String {
    if revision.len() >= 40 && revision.chars().all(|c| c.is_ascii_hexdigit()) { revision.chars().take(8).collect() } else { revision.to_owned() }
}

/// The scope's text at the base, with the lines that are gone marked, and
/// the count of what was added and removed.
fn before_card(ui: &mut egui::Ui, state: &AppState, base: &str, change: &ScopeChange) {
    let theme = &state.theme;
    let t = tokens();
    egui::Frame::NONE
        .fill(theme.control_bg)
        .stroke(egui::Stroke::new(1.0_f32, t.diff_mod))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("BEFORE \u{b7} {}", short(base))).monospace().strong().size(10.5).color(t.diff_mod_hi));
                ui.label(RichText::new(format!("+{}", change.added)).monospace().size(10.5).color(t.diff_add_hi));
                ui.label(RichText::new(format!("\u{2212}{}", change.removed)).monospace().size(10.5).color(t.diff_del_hi));
            });
            let Some(before) = &change.before else {
                ui.label(RichText::new("This scope did not exist before.").size(11.0).color(theme.text_muted));
                return;
            };
            let after = change.after.as_deref().unwrap_or("");
            let diff = TextDiff::from_lines(before.as_str(), after);
            egui::ScrollArea::both().id_salt("structure-before").max_height(220.0).show(ui, |ui| {
                // The old lines only: what stayed, and what is gone, marked.
                for line in diff.iter_all_changes().filter(|line| line.tag() != ChangeTag::Insert) {
                    let gone = line.tag() == ChangeTag::Delete;
                    let text = format!("{} {}", if gone { '\u{2212}' } else { ' ' }, line.value().trim_end_matches(['\n', '\r']));
                    ui.add(egui::Label::new(RichText::new(text).monospace().size(10.5).color(if gone { t.diff_del_hi } else { theme.text_secondary })).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        });
}
