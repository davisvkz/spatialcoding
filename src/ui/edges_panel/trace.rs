//! A navigable projection of the current canvas dependency graph.

use std::path::Path;

use crate::edges::edge_store::{Edge, EdgeChange};
use crate::edges::style::RelationshipType;
use crate::nodes::file_node::FileNode;
use crate::nodes::selection::Selection;
use crate::state::AppState;

/// Which way the Trace goes from the selection.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Direction {
    #[default]
    Outgoing,
    Incoming,
}

impl Direction {
    fn matches(self, edge: &Edge, selection: &Selection, file: u64) -> bool {
        if edge.change == EdgeChange::Deleted {
            return false;
        }
        let symbols = selection.symbols();
        match self {
            Self::Incoming if symbols.is_empty() => edge.target_node == file,
            Self::Outgoing if symbols.is_empty() => edge.source_node == file,
            Self::Incoming => edge.is_incoming(selection),
            Self::Outgoing => symbols.iter().any(|symbol| {
                edge.source_node == symbol.node_id
                    && usage_line(edge)
                        .is_some_and(|line| (symbol.span.start..=symbol.span.end).contains(&line))
            }),
        }
    }
}

fn usage_line(edge: &Edge) -> Option<usize> {
    edge.source_name_span
        .map(|name| name.line)
        .or_else(|| edge.source_span.map(|span| span.start))
}

fn definition_line(edge: &Edge) -> Option<usize> {
    // Local syntax uses a synthetic line zero for file-level targets.
    if edge.label.as_deref() == Some("file") {
        return None;
    }
    edge.name_span
        .map(|name| name.line)
        .or_else(|| edge.target_span.map(|span| span.start))
}

#[derive(Clone, Copy)]
struct Endpoint<'a> {
    file: &'a FileNode,
    line: Option<usize>,
}

impl<'a> Endpoint<'a> {
    fn new(file: &'a FileNode, line: Option<usize>) -> Self {
        Self {
            file,
            line: line.filter(|&line| line < file.line_count),
        }
    }

    fn button(self, ui: &mut egui::Ui, prefix: &str, root: Option<&Path>) -> bool {
        let path = &self.file.path;
        let relative = root
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(path);
        let location = self
            .line
            .map_or_else(|| " (file)".to_owned(), |line| format!(":{}", line + 1));
        let label = format!("{prefix}: {}{location}", relative.display());
        ui.add(egui::Button::new(&label).truncate())
            .on_hover_text(&label)
            .clicked()
    }
}

struct TraceLink<'a> {
    from: Endpoint<'a>,
    to: Endpoint<'a>,
    relationship: RelationshipType,
}

impl<'a> TraceLink<'a> {
    fn from_edge(state: &'a AppState, edge: &Edge) -> Option<Self> {
        let from = state.node_store.get_file(edge.source_node)?;
        let to = state.node_store.get_file(edge.target_node)?;
        Some(Self {
            from: Endpoint::new(from, usage_line(edge)),
            to: Endpoint::new(to, definition_line(edge)),
            relationship: edge.relationship,
        })
    }

    fn sort_key(
        &self,
        direction: Direction,
    ) -> (&Path, Option<usize>, &Path, Option<usize>, usize) {
        let (near, far) = match direction {
            Direction::Outgoing => (self.from, self.to),
            Direction::Incoming => (self.to, self.from),
        };
        (
            &far.file.path,
            far.line,
            &near.file.path,
            near.line,
            self.relationship.index(),
        )
    }
}

pub(super) fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    // The direction lives in the panel's memory; the bar over a block asks for
    // one through the state, and the section opens to show it.
    let direction_id = ui.id().with("trace_direction");
    let mut header = egui::CollapsingHeader::new("Trace");
    if let Some(direction) = state.trace_request.take() {
        ui.data_mut(|data| data.insert_temp(direction_id, direction));
        header = header.open(Some(true));
    }
    let jump = header
        .show(ui, |ui| draw_links(ui, state, direction_id))
        .body_returned
        .flatten();
    if let Some((id, line)) = jump {
        crate::workspace::focus_dependency_endpoint(state, id, line);
    }
}

fn draw_links(
    ui: &mut egui::Ui,
    state: &AppState,
    direction_id: egui::Id,
) -> Option<(u64, Option<usize>)> {
    let Some(file) = state
        .selection
        .primary
        .and_then(|id| state.node_store.get_file(id))
    else {
        ui.weak("Select a file or symbol on the canvas.");
        return None;
    };
    let id = direction_id;
    let mut direction = ui
        .data(|data| data.get_temp::<Direction>(id))
        .unwrap_or_default();
    if super::segmented(
        ui,
        &mut direction,
        &[
            (Direction::Outgoing, "Outgoing"),
            (Direction::Incoming, "Incoming"),
        ],
    ) {
        ui.data_mut(|data| data.insert_temp(id, direction));
    }
    let scope = if state.selection.symbols().is_empty() {
        "selected file"
    } else {
        "selected symbols"
    };
    ui.weak(format!(
        "Indexed links for the {scope}, between open files."
    ));
    let mut links: Vec<_> = state
        .edge_store
        .all_edges()
        .filter(|edge| direction.matches(edge, &state.selection, file.id))
        .filter_map(|edge| TraceLink::from_edge(state, edge))
        .collect();
    links.sort_unstable_by(|a, b| a.sort_key(direction).cmp(&b.sort_key(direction)));
    links.dedup_by(|a, b| a.sort_key(direction) == b.sort_key(direction));
    if links.is_empty() {
        ui.weak("No indexed links in this direction.");
        return None;
    }
    let mut jump = None;
    let row_height = ui.text_style_height(&egui::TextStyle::Body)
        + 2.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y);
    egui::ScrollArea::vertical()
        .id_salt((
            "trace_links",
            file.id,
            matches!(direction, Direction::Incoming),
        ))
        .max_height(215.0)
        .show_rows(ui, row_height, links.len(), |ui, rows| {
            let root = state.loaded_dir.as_deref();
            for link in &links[rows] {
                ui.strong(link.relationship.label());
                for (prefix, endpoint) in [("From", link.from), ("To", link.to)] {
                    if endpoint.button(ui, prefix, root) {
                        jump = Some((endpoint.file.id, endpoint.line));
                    }
                }
            }
        });
    jump
}
