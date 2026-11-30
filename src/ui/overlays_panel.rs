//! Right-rail "AI overlays" panel: the documents under `.spatialcoding/docs/`
//! (`crate::overlays`), read over the map.
//!
//! The list shows each document with a switch; a document that is on can be
//! opened in the reader below it. An *explain* is prose whose construct links
//! take the canvas to the construct without closing the document. A
//! *walkthrough* is a list of groups; choosing a group focuses its first
//! construct and draws a hull around the group's constructs on the canvas.
//! Nothing here adds or removes an edge.

use std::collections::BTreeSet;
use std::path::PathBuf;

use egui::RichText;

use crate::model::{ConstructKey, Job};
use crate::overlays::{self, ConstructLink, DocKind, Document, LinkIndex, Resolved};
use crate::state::AppState;
use crate::ui::tokens::tokens;
use crate::ui::widgets;

/// Seconds between two readings of the documents folder while the panel is open.
const RESCAN_SECONDS: f64 = 1.0;

/// What the panel keeps between frames.
#[derive(Default)]
pub struct OverlayState {
    pub docs: Vec<Document>,
    scanned_at: Option<f64>,
    /// The documents switched off, by path.
    pub hidden: BTreeSet<String>,
    /// The document in the reader, by path.
    pub open: Option<String>,
    /// The chosen group of the open walkthrough.
    pub group: Option<usize>,
    /// The constructs of the chosen group, resolved when it was chosen.
    pub hull_keys: Vec<ConstructKey>,
    /// The construct the last link led to.
    pub focus: Option<ConstructKey>,
    /// What the last link said when it did not name one construct.
    pub notice: Option<String>,
    /// The reader shows the Markdown as written.
    pub raw: bool,
    /// Whether AGENTS.md or CLAUDE.md asks for review guides.
    pub review_guide: bool,
}

impl OverlayState {
    /// The open document, when it is still there and switched on.
    pub fn open_doc(&self) -> Option<&Document> {
        let path = self.open.as_ref()?;
        self.docs.iter().find(|doc| &doc.path == path && !self.hidden.contains(path))
    }

    /// The chosen group of the open walkthrough: which one, its title and
    /// the constructs it is about.
    pub fn hull(&self) -> Option<(usize, &str, &[ConstructKey])> {
        let group = self.group?;
        let found = self.open_doc()?.groups.get(group)?;
        Some((group, found.title.as_str(), self.hull_keys.as_slice()))
    }

    fn close(&mut self) {
        (self.open, self.group, self.focus, self.notice) = (None, None, None, None);
        self.hull_keys.clear();
    }
}

/// Reads the documents folder again when it is due. A document that is gone
/// takes its switch, its reader and its hull with it.
pub fn refresh(state: &mut AppState, now: f64, force: bool) {
    let due = force || state.overlays.scanned_at.is_none_or(|at| now - at >= RESCAN_SECONDS);
    if !due {
        return;
    }
    state.overlays.scanned_at = Some(now);
    let Some(root) = state.loaded_dir.clone() else {
        state.overlays = OverlayState { scanned_at: Some(now), ..Default::default() };
        return;
    };
    let docs = overlays::scan(&root);
    let overlay = &mut state.overlays;
    overlay.review_guide = overlays::has_review_guide(&root);
    overlay.hidden.retain(|path| docs.iter().any(|doc| &doc.path == path));
    if overlay.open.as_ref().is_some_and(|path| !docs.iter().any(|doc| &doc.path == path)) {
        overlay.close();
    }
    overlay.docs = docs;
}

/// The constructs of the open files, by the way a link writes them.
fn link_index(state: &AppState) -> LinkIndex {
    let files: Vec<_> = state.node_store.file_nodes.keys().filter_map(|&id| state.constructs.read(id)).collect();
    LinkIndex::build(files.iter().map(|file| file.all()))
}

/// Opens the file a path starts with, when the project has it and it is not
/// on the canvas, and reads its constructs. Returns its node.
fn ensure_file(state: &mut AppState, path: &str) -> Option<u64> {
    let root = state.loaded_dir.clone()?;
    let file: PathBuf = root.join(path.split("::").next().unwrap_or(path));
    if !file.is_file() {
        return None;
    }
    let id = crate::workspace::open_file(state, &file);
    let node = state.node_store.get_file(id)?;
    let job = Job { id, hash: node.content_hash, path: &node.path, text: &node.content };
    state.constructs.fill(&[job], Some(&root));
    Some(id)
}

/// Follows a construct link: opens its file when needed, takes the canvas to
/// the construct (to the line of the excerpt when it has one) and keeps the
/// document open. A link that names no construct says so and goes to the
/// file, or nowhere.
pub fn follow(state: &mut AppState, link: &ConstructLink) -> Resolved {
    ensure_file(state, &link.path);
    let resolved = link_index(state).resolve(&link.path);
    state.overlays.notice = resolved.notice(&link.path);
    state.overlays.focus = resolved.key().cloned();
    if let Some(key) = resolved.key()
        && let Some(node) = crate::trace::actions::node_of(state, key)
        && let Some(file) = state.constructs.read(node)
        && let Some(path) = state.node_store.get_file(node).map(|n| n.path.clone())
    {
        let line = match file.get(key) {
            Some(construct) => {
                let source = state.node_store.get_file(node).map_or("", |n| n.content.as_str());
                overlays::excerpt_line(source, construct, link.excerpt.as_deref())
            }
            None => 0,
        };
        crate::workspace::focus_location(state, &path, line);
    }
    resolved
}

/// Follows a key or a written path of a walkthrough.
pub fn follow_key(state: &mut AppState, key: &str) -> Resolved {
    follow(state, &ConstructLink { path: key.to_owned(), excerpt: None })
}

/// Chooses a group of the open walkthrough: its files are opened, its
/// constructs are found for the hull, and the canvas goes to the first.
pub fn choose_group(state: &mut AppState, index: usize) {
    let keys: Vec<String> = state.overlays.open_doc().and_then(|doc| doc.groups.get(index)).map(|group| group.keys.clone()).unwrap_or_default();
    for key in &keys {
        ensure_file(state, key);
    }
    let links = link_index(state);
    state.overlays.hull_keys = keys.iter().filter_map(|key| links.resolve(key).key().cloned()).collect();
    state.overlays.group = Some(index);
    if let Some(first) = keys.first() {
        follow_key(state, first);
    }
}

/// What a click in the panel asks for, done after drawing.
enum Act {
    Toggle(String),
    Open(String),
    Close,
    Follow(ConstructLink),
    Group(usize),
    Raw(bool),
}

pub fn draw_overlays_panel(ui: &mut egui::Ui, state: &mut AppState) {
    let now = ui.input(|i| i.time);
    refresh(state, now, false);
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(RESCAN_SECONDS));
    let theme = state.theme.clone();
    let mut acts: Vec<Act> = Vec::new();

    // Whether the agents of this project are asked to write review guides.
    ui.horizontal_wrapped(|ui| {
        if state.overlays.review_guide {
            widgets::chip(ui, "Review guide: in AGENTS.md", tokens().success);
        } else {
            widgets::chip(ui, "Review guide: not found in AGENTS.md or CLAUDE.md", theme.text_muted)
                .on_hover_text("Add a '## Review guide' section that tells agents to write .spatialcoding/docs/diffs/<slug>.md after a round of changes.");
        }
    });
    ui.add_space(4.0);

    if state.overlays.docs.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("No documents yet. An agent writes them as Markdown under");
            ui.code(overlays::DOCS_DIR);
            ui.label("(explain/, architecture/ or diffs/), with links like");
            ui.code("spatialcoding://construct?path=src%2Fmain.rs%3A%3Arun");
        });
        return;
    }

    widgets::caps_label(ui, &format!("DOCUMENTS ({})", state.overlays.docs.len()), theme.text_muted);
    for doc in &state.overlays.docs {
        let shown = !state.overlays.hidden.contains(&doc.path);
        let open = state.overlays.open.as_ref() == Some(&doc.path);
        ui.horizontal(|ui| {
            let mut on = shown;
            let switch = ui.checkbox(&mut on, "");
            let label = format!("Show {}", doc.title);
            switch.widget_info(move || egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, shown, label.clone()));
            if on != shown {
                acts.push(Act::Toggle(doc.path.clone()));
            }
            ui.label(RichText::new(doc.kind.label()).monospace().size(9.5).color(theme.text_muted));
            let title = ui.add_enabled(shown, egui::SelectableLabel::new(open, RichText::new(&doc.title).size(12.0)));
            if title.on_hover_text(&doc.path).clicked() {
                acts.push(if open { Act::Close } else { Act::Open(doc.path.clone()) });
            }
        });
    }

    if let Some(doc) = state.overlays.open_doc().cloned() {
        ui.add_space(6.0);
        ui.separator();
        reader(ui, state, &doc, &mut acts);
    }

    for act in acts {
        let overlay = &mut state.overlays;
        match act {
            Act::Toggle(path) => {
                if !overlay.hidden.remove(&path) {
                    overlay.hidden.insert(path);
                }
            }
            Act::Open(path) => {
                overlay.close();
                overlay.open = Some(path);
            }
            Act::Close => overlay.close(),
            Act::Raw(raw) => overlay.raw = raw,
            Act::Follow(link) => {
                follow(state, &link);
            }
            Act::Group(index) => choose_group(state, index),
        }
    }
}

/// The open document: its title, what it holds, and its text or its groups.
fn reader(ui: &mut egui::Ui, state: &AppState, doc: &Document, acts: &mut Vec<Act>) {
    let theme = &state.theme;
    ui.label(RichText::new(&doc.title).strong().size(13.5));
    ui.horizontal(|ui| {
        if !doc.groups.is_empty() {
            ui.label(RichText::new(doc.summary()).monospace().size(10.5).color(theme.text_secondary));
        }
        let mut raw = state.overlays.raw;
        if crate::ui::panel::segmented(ui, &mut raw, &[(false, "Read"), (true, "Raw")]) {
            acts.push(Act::Raw(raw));
        }
        if ui.small_button("Copy path").on_hover_text(&doc.path).clicked() {
            ui.ctx().copy_text(doc.path.clone());
        }
    });
    if let Some(notice) = &state.overlays.notice {
        ui.colored_label(tokens().warning, notice);
    }
    ui.add_space(4.0);
    if state.overlays.raw {
        ui.add(egui::Label::new(RichText::new(&doc.body).monospace().size(11.0)).wrap());
        return;
    }
    if doc.kind == DocKind::Walkthrough || (doc.kind == DocKind::Diff && !doc.groups.is_empty()) {
        let hulls = tokens().hulls;
        for (index, group) in doc.groups.iter().enumerate() {
            let chosen = state.overlays.group == Some(index);
            let color = hulls[index % hulls.len()];
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, color);
                let title = if group.title.is_empty() { "Constructs" } else { group.title.as_str() };
                let label = format!("{title} ({})", group.keys.len());
                let row = ui.selectable_label(chosen, RichText::new(&label).strong().size(12.0));
                let name = format!("Group {title}");
                row.widget_info(move || egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, name.clone()));
                if row.clicked() {
                    acts.push(Act::Group(index));
                }
            });
            if !group.text.is_empty() {
                ui.label(RichText::new(&group.text).size(11.5).color(theme.text_secondary));
            }
            for key in &group.keys {
                let focused = state.overlays.focus.as_ref().is_some_and(|focus| focus.as_str() == key.as_str());
                let text = RichText::new(key).monospace().size(10.5).color(if focused { tokens().focus } else { theme.text_primary });
                if ui.add(egui::Button::new(text).frame(false)).on_hover_text("Go to this construct on the canvas").clicked() {
                    acts.push(Act::Follow(ConstructLink { path: key.clone(), excerpt: None }));
                }
            }
            ui.add_space(4.0);
        }
        return;
    }
    let preview = |target: &str| match ConstructLink::parse(target) {
        Some(link) => format!("Go to {}", link.path),
        None => target.to_owned(),
    };
    if let Some(clicked) = crate::ui::markdown::render(ui, &doc.body, &preview)
        && let Some(link) = ConstructLink::parse(&clicked)
    {
        acts.push(Act::Follow(link));
    }
}
