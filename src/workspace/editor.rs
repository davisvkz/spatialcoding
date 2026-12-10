//! Opening a file in the user's external editor.

use std::path::Path;

use crate::state::AppState;

/// The editor command to open files with: Settings, else `$VISUAL`, else
/// `$EDITOR`, split into program and arguments.
pub fn editor_command(state: &AppState) -> Option<Vec<String>> {
    let command = if state.settings.editor_command.trim().is_empty() {
        std::env::var("VISUAL").ok().filter(|v| !v.trim().is_empty()).or_else(|| std::env::var("EDITOR").ok())?
    } else {
        state.settings.editor_command.clone()
    };
    let parts: Vec<String> = command.split_whitespace().map(str::to_owned).collect();
    (!parts.is_empty()).then_some(parts)
}

/// Opens `path` in the editor (Workspace → Open in editor). The editor runs
/// detached; an error says why it could not start.
pub fn open_in_editor(state: &AppState, path: &Path) -> Result<(), String> {
    let parts = editor_command(state).ok_or("No editor: set one in Settings or $EDITOR")?;
    std::process::Command::new(&parts[0])
        .args(&parts[1..])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start {}: {e}", parts[0]))
}
