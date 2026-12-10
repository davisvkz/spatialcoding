//! The welcome screen, shown while no folder is open.

use std::path::PathBuf;

use super::SpatialCodingApp;

/// Width of the text inside a welcome card.
const CARD_WIDTH: f32 = 270.0;

impl SpatialCodingApp {
    pub(super) fn draw_welcome_screen(&mut self, ctx: &egui::Context) {
        let theme = self.state.theme.clone();
        let recents = self.state.settings.recent_folders.clone();
        let example = example_workspace();
        let mut actions: Vec<crate::commands::AppAction> = Vec::new();
        let mut command: Option<&'static str> = None;
        egui::Area::new(egui::Id::new("welcome"))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // Two cards side by side, as wide as 270 px, or one over the
                // other when the window cannot hold both.
                let screen = ctx.screen_rect().width();
                let margin = 16.0;
                let side_by_side = screen >= 2.0 * (CARD_WIDTH + 2.0 * margin) + 40.0;
                let inner_width = if side_by_side {
                    CARD_WIDTH
                } else {
                    (screen - 2.0 * margin - 40.0).clamp(120.0, CARD_WIDTH)
                };
                let card = |ui: &mut egui::Ui, title: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                    egui::Frame::NONE
                        .fill(theme.panel_bg)
                        .stroke(egui::Stroke::new(1.0_f32, theme.panel_border))
                        .corner_radius(10.0)
                        .inner_margin(margin)
                        .show(ui, |ui| {
                            // A card inherits its row's horizontal layout, in
                            // which labels never wrap: lay its body out top-down.
                            ui.allocate_ui_with_layout(
                                egui::vec2(inner_width, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.set_width(inner_width);
                                    ui.set_min_height(150.0);
                                    ui.label(egui::RichText::new(title).strong().size(15.0));
                                    ui.add_space(6.0);
                                    add(ui);
                                },
                            );
                        });
                };
                ui.vertical_centered(|ui| {
                    ui.heading("SpatialCoding");
                    ui.label(egui::RichText::new("Spatial code visualization").color(theme.text_muted));
                    ui.add_space(12.0);
                });
                let cards = |ui: &mut egui::Ui| {
                    card(ui, "Local Server", &mut |ui| {
                        ui.label("Language servers run on this machine, one per workspace, started as child processes: rust-analyzer, typescript-language-server, pyright and gopls.");
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("Folders, diffs and file watching work without a server.").small().color(theme.text_muted));
                    });
                    card(ui, "Repository", &mut |ui| {
                        if ui.button("Open folder...").clicked() {
                            actions.push(crate::commands::AppAction::PickFolder);
                        }
                        if !recents.is_empty() {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new("Recent").small().color(theme.text_muted));
                            for dir in recents.iter().take(4) {
                                let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string());
                                if ui.link(name).on_hover_text(dir.display().to_string()).clicked() {
                                    actions.push(crate::commands::AppAction::OpenFolder(dir.clone()));
                                }
                            }
                        }
                        if let Some(dir) = &example {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new("Example").small().color(theme.text_muted));
                            if ui.link("showcase workspace").on_hover_text(dir.display().to_string()).clicked() {
                                actions.push(crate::commands::AppAction::OpenFolder(dir.clone()));
                            }
                        }
                    });
                };
                if side_by_side {
                    ui.horizontal_top(cards);
                } else {
                    ui.vertical_centered(cards);
                }
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Docs").clicked() {
                            command = Some("ui:toggleDocsWindow");
                        }
                        if ui.button("Shortcuts").clicked() {
                            command = Some("ui:openShortcutsPanel");
                        }
                        if ui.button("Command Palette").clicked() {
                            command = Some("ui:toggleCommandPalette");
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Ctrl+/ for shortcuts").small().color(theme.text_muted));
                });
            });
        self.state.pending_app_actions.extend(actions);
        if let Some(id) = command
            && let Err(e) = crate::commands::run(&mut self.state, id, &serde_json::Value::Null)
        {
            tracing::warn!(command = ?id, error = %e, "command failed");
        }
        self.run_app_actions();
    }
}

/// The checked-in showcase workspace, when the app runs from the repository
/// (or a directory below it).
fn example_workspace() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    cwd.ancestors()
        .map(|dir| dir.join("examples").join("showcase"))
        .find(|dir| dir.is_dir())
}
