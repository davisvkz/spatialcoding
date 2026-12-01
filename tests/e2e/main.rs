//! End-to-end tests: drive the real `SpatialCodingApp` headlessly with
//! egui_kittest. Widgets are found through the AccessKit tree; what is
//! painted on the canvas is checked through the app state.
//!
//! Run with `cargo test --test e2e`.

// The allocator of the shipped binary, so the timings of `perf.rs` match it.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod common;

mod canvas;
mod command_palette;
mod agent_notes;
mod cst_panel;
mod edges_panel;
mod edge_flicker;
mod fake_lsp;
mod files_panel;
mod folders_panel;
mod git_changes;
mod github;
mod ignore;
mod file_tree;
mod layout_panel;
mod layout_report;
mod lsp_panel;
mod manual_fixtures;
mod mcp;
mod overlays;
mod panel_chrome;
mod perf;
mod trace_tray;
mod performance_panel;
mod pins;
mod search_panel;
mod settings;
mod shell;
mod shortcuts;
mod showcase;
mod sidebar_right;
mod snapshots;
mod startup;
mod structure;
mod toolbar;
mod watcher;
mod welcome;
