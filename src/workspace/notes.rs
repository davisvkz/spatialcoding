//! Following the `cc://` links of agent notes.

use crate::state::AppState;

use super::navigation::focus_location;
use super::open::{open_file, open_folder_on_canvas};

/// Follows a `cc://` link of an Agent note: opens the file or folder on the
/// canvas and jumps to the line; a symbol link also pins the symbol.
pub fn follow_link(state: &mut AppState, link: &crate::agent_notes::CcLink) {
    use crate::agent_notes::CcLink;
    match link {
        CcLink::File(path) => {
            focus_location(state, path, 0);
        }
        CcLink::Folder(dir) => {
            open_folder_on_canvas(state, dir);
        }
        CcLink::Symbol { path, line, column } => {
            let id = focus_location(state, path, *line);
            let byte = state
                .node_store
                .get_file(id)
                .and_then(|n| n.content.lines().nth(*line))
                .map_or(*column, |text| text.char_indices().nth(*column).map_or(text.len(), |(i, _)| i));
            crate::ui::symbol_pins::pin(None, state, id, *line, byte, false);
        }
        CcLink::Range { path, start, .. } => {
            focus_location(state, path, start.0);
        }
    }
}

/// The links of one note (or of every note) as canvas targets, in order.
pub fn note_links(state: &AppState, note: Option<u64>) -> Vec<crate::agent_notes::CcLink> {
    let root = state.loaded_dir.as_deref();
    let notes: Vec<&crate::agent_notes::AgentNote> = match note {
        Some(id) => state.notes.get(id).into_iter().collect(),
        None => state.notes.all().iter().collect(),
    };
    notes
        .into_iter()
        .flat_map(|n| crate::agent_notes::links_in(&n.markdown))
        .filter_map(|url| crate::agent_notes::parse_link(&url, root))
        .collect()
}

/// Opens every file and folder the notes link to.
pub fn open_note_targets(state: &mut AppState, note: Option<u64>) -> usize {
    let links = note_links(state, note);
    let mut seen = std::collections::HashSet::new();
    let mut opened = 0;
    for link in links {
        let path = link.path().to_path_buf();
        if !seen.insert(path.clone()) {
            continue;
        }
        match &link {
            crate::agent_notes::CcLink::Folder(dir) => {
                opened += open_folder_on_canvas(state, dir).len();
            }
            _ if path.is_file() => {
                open_file(state, &path);
                opened += 1;
            }
            _ => {}
        }
    }
    opened
}
