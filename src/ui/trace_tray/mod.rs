//! The trace tray: a dock under the canvas that reads the code's relations.
//!
//! Left to right: the steps of the trail already walked, the callers (when the
//! tray reads callers), the construct being traced with its members, and the
//! dependencies (when it reads dependencies). The model is in [`crate::trace`];
//! this draws it and turns clicks into the same actions the keys run.

mod card;
mod column;
mod ribbon;

pub use ribbon::{CURRENT_ALPHA, OTHER_ALPHA};

use egui::{Color32, Frame, Layout, RichText, Vec2};

use crate::highlight::syntect_hl::Highlighter;
use crate::model::ConstructKey;
use crate::state::AppState;
use crate::trace::actions::{self, scene_of};
use crate::trace::{CallSite, Direction, Fold, Members, Options, Order, Signatures, TraceState, TrayMode};
use crate::ui::icons;
use crate::ui::panel::segmented;
use crate::ui::theme::Theme;

const HEADER_HEIGHT: f32 = 30.0;
/// What a maximized tray leaves of the canvas.
const MAXIMIZED_MARGIN: f32 = 48.0;
const MIN_HEIGHT: f32 = 140.0;
/// The stroke of the tray's frame: it is part of the height the tray has.
const FRAME_STROKE: f32 = 1.5;
/// The separator and the room under the columns, added to their content
/// when the tray is fitted to it.
const FIT_MARGIN: f32 = 22.0;

/// What a click on the tray asks for; done after drawing, when nothing of the
/// state is borrowed.
pub(super) enum Act {
    GoBack,
    GoForward,
    Close,
    ToggleMaximize,
    ToggleMinimize,
    StepTo(usize),
    Widen(ConstructKey),
    GoTo,
    /// Opens the file of a construct on the canvas and goes there.
    Open(ConstructKey),
    Side(Direction),
    Select(ConstructKey),
    StepIn,
    Site(i64),
    ClearFocus,
    Options(Options),
    /// Makes the tray this much taller (the arrows on the bar).
    Resize(f32),
    /// Makes the tray this tall (the fit to its content).
    ResizeTo(f32),
    ColumnWidth(f32),
    /// Gives the plain keys back to the tray.
    TakeKeys,
}

/// What the tallest column has in it, as the columns measure it each frame.
pub(super) const CONTENT_HEIGHT: &str = "trace-content-height";

/// Everything a column needs to draw, read-only.
pub(super) struct View<'a> {
    pub state: &'a AppState,
    pub scene: &'a crate::trace::Scene<'a>,
    pub trace: &'a TraceState,
    pub theme: &'a Theme,
    pub sites: &'a [CallSite],
    /// The lists, worked out before the frame.
    pub worked: &'a crate::trace::view::Worked,
    pub loading: bool,
}

/// Draws the tray when it is open.
pub fn draw(ctx: &egui::Context, state: &mut AppState, highlighter: &mut Highlighter) {
    profiling::function_scope!();
    let Some(trace) = &mut state.trace else { return };
    let (tray, height) = (trace.tray, trace.height);
    let asked = trace.resize_to.take();
    let theme = state.theme.clone();
    let available = ctx.available_rect().height();

    let panel = egui::TopBottomPanel::bottom("trace_tray")
        // The tray is framed in its own color, the teal of the design's trace
        // overlay; the focus color stays the selection's.
        .frame(Frame::NONE.fill(theme.panel_bg).stroke(egui::Stroke::new(
            FRAME_STROKE,
            crate::ui::tokens::with_alpha(crate::ui::tokens::tokens().relative, 150),
        )));
    let panel = match tray {
        TrayMode::Minimized => panel.resizable(false).exact_height(HEADER_HEIGHT),
        TrayMode::Maximized => panel.resizable(false).exact_height((available - MAXIMIZED_MARGIN).max(MIN_HEIGHT)),
        TrayMode::Docked => {
            let tallest = (available * 0.85).max(MIN_HEIGHT + 20.0);
            match asked {
                // A height asked for is this frame's; the panel keeps it after.
                Some(asked) => panel.resizable(true).exact_height(asked.clamp(MIN_HEIGHT, tallest) - 2.0 * FRAME_STROKE),
                None => panel.resizable(true).default_height(height).height_range(MIN_HEIGHT..=tallest),
            }
        }
    };
    let mut acts = Vec::new();
    let shown = panel.show(ctx, |ui| body(ui, state, &theme, highlighter, tray, &mut acts));
    if tray == TrayMode::Docked
        && let Some(trace) = &mut state.trace
    {
        trace.height = shown.response.rect.height();
    }
    apply(state, acts);
}

fn body(ui: &mut egui::Ui, state: &AppState, theme: &Theme, highlighter: &mut Highlighter, tray: TrayMode, acts: &mut Vec<Act>) {
    let Some(trace) = &state.trace else { return };
    let scene = scene_of(state);
    let Some(worked) = crate::trace::view::worked(state) else { return };
    let view = View { state, scene: &scene, trace, theme, sites: &worked.sites, worked: &worked, loading: actions::is_loading(state) };
    header(ui, &view, tray, acts);
    if tray == TrayMode::Minimized {
        return;
    }
    ui.separator();
    column::columns(ui, &view, highlighter, acts);
}

fn header(ui: &mut egui::Ui, view: &View, tray: TrayMode, acts: &mut Vec<Act>) {
    let trace = view.trace;
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), HEADER_HEIGHT), Layout::left_to_right(egui::Align::Center), |ui| {
        ui.add_space(8.0);
        // The bar: a double click fits the tray to what it shows, and with
        // the bar focused the up and down arrows make it taller and shorter.
        let bar = ui.add(
            egui::Label::new(RichText::new("TRACE").monospace().strong().size(10.5).extra_letter_spacing(1.4).color(view.theme.text_secondary))
                .selectable(false)
                .sense(egui::Sense::click()),
        );
        bar.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Trace tray bar"));
        if bar.double_clicked() {
            let content = ui.data(|data| data.get_temp::<f32>(egui::Id::new(CONTENT_HEIGHT))).unwrap_or(0.0);
            acts.push(Act::ResizeTo(HEADER_HEIGHT + content + FIT_MARGIN));
        } else if bar.clicked() {
            bar.request_focus();
        }
        if bar.has_focus() {
            // The arrows are the bar's: they do not move the focus away.
            ui.memory_mut(|memory| memory.set_focus_lock_filter(bar.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
            let steps = ui.input(|input| i32::from(input.key_pressed(egui::Key::ArrowUp)) - i32::from(input.key_pressed(egui::Key::ArrowDown)));
            if steps != 0 {
                acts.push(Act::Resize(steps as f32 * actions::RESIZE_STEP));
            }
        }
        let bar = bar.on_hover_text("Double click: fit to the content. Focused: \u{2191} \u{2193} resize");
        if bar.has_focus() {
            ui.painter().rect_stroke(bar.rect.expand(2.0), 3.0, egui::Stroke::new(1.0_f32, crate::ui::tokens::tokens().relative), egui::StrokeKind::Outside);
        }
        ui.add_space(6.0);
        let (at, of) = trace.position();
        ui.add_enabled_ui(trace.can_go_back(), |ui| {
            if icons::tool_icon_button(ui, icons::CHEVRON_LEFT, "Back in the trace history").clicked() {
                acts.push(Act::GoBack);
            }
        });
        ui.label(RichText::new(format!("History {at}/{of}")).size(11.0).color(view.theme.text_muted));
        ui.add_enabled_ui(trace.can_go_forward(), |ui| {
            if icons::tool_icon_button(ui, icons::CHEVRON_RIGHT, "Forward in the trace history").clicked() {
                acts.push(Act::GoForward);
            }
        });
        ui.add_space(8.0);
        // The options are in the header itself when there is room for them
        // beside the buttons on the right, and in a menu when there is not.
        if ui.available_width() >= INLINE_OPTIONS_WIDTH {
            inline_options(ui, view.theme, trace.options, acts);
        } else {
            options_menu(ui, trace.options, acts);
        }

        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            if icons::tool_icon_button(ui, icons::CLOSE, "Close the trace tray").clicked() {
                acts.push(Act::Close);
            }
            let maximize = if tray == TrayMode::Maximized { "Restore the trace tray" } else { "Maximize the trace tray" };
            if icons::tool_icon_button(ui, icons::MAXIMIZE, maximize).clicked() {
                acts.push(Act::ToggleMaximize);
            }
            let minimize = if tray == TrayMode::Minimized { "Open the trace tray" } else { "Minimize the trace tray" };
            let glyph = if tray == TrayMode::Minimized { icons::CHEVRON_UP } else { icons::CHEVRON_DOWN };
            if icons::tool_icon_button(ui, glyph, minimize).clicked() {
                acts.push(Act::ToggleMinimize);
            }
            if view.loading {
                ui.label(RichText::new("Reading the language servers\u{2026}").size(11.0).color(view.theme.text_muted));
            }
            if !trace.keys && crate::ui::widgets::chip(ui, "Keys: canvas", view.theme.text_muted).on_hover_text("h j k l act on the canvas. Shift+Space or a click gives them back to the tray").interact(egui::Sense::click()).clicked() {
                acts.push(Act::TakeKeys);
            }
        });
    });
}

/// The room the options need in the header, with the buttons on its right.
const INLINE_OPTIONS_WIDTH: f32 = 720.0;

/// One option of the header: its name and its choices in mono, the chosen
/// one in the tray's color. Returns whether the choice changed.
fn inline_choice<T: PartialEq + Copy>(ui: &mut egui::Ui, theme: &Theme, name: &str, value: &mut T, choices: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.label(RichText::new(format!("{name}:")).monospace().size(10.5).color(theme.text_muted));
    for (choice, text) in choices {
        let chosen = *value == *choice;
        let color = if chosen { crate::ui::tokens::tokens().relative } else { theme.text_secondary };
        let response = ui.add(egui::Button::new(RichText::new(*text).monospace().size(10.5).color(color)).frame(false));
        let label = format!("{name}: {text}");
        response.widget_info(move || egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, label.clone()));
        if response.clicked() && !chosen {
            *value = *choice;
            changed = true;
        }
    }
    ui.add_space(8.0);
    changed
}

fn inline_options(ui: &mut egui::Ui, theme: &Theme, options: Options, acts: &mut Vec<Act>) {
    let mut edited = options;
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = 4.0;
    changed |= inline_choice(ui, theme, "Members", &mut edited.members, &[(Members::Connected, "Connected"), (Members::All, "All")]);
    changed |= inline_choice(ui, theme, "Order", &mut edited.order, &[(Order::Source, "Source"), (Order::Access, "Access")]);
    changed |= inline_choice(ui, theme, "Traced", &mut edited.traced, &[(Fold::Open, "Open"), (Fold::Folded, "Folded")]);
    changed |= inline_choice(ui, theme, "Connected", &mut edited.connected, &[(Fold::Open, "Open"), (Fold::Folded, "Folded")]);
    changed |= inline_choice(ui, theme, "Signatures", &mut edited.signatures, &[(Signatures::Auto, "Auto"), (Signatures::On, "On"), (Signatures::Off, "Off")]);
    if changed {
        acts.push(Act::Options(edited));
    }
}

fn options_menu(ui: &mut egui::Ui, options: Options, acts: &mut Vec<Act>) {
    ui.menu_button(RichText::new("Options").size(11.0), |ui| {
        ui.set_min_width(230.0);
        let mut edited = options;
        let mut changed = false;
        ui.label(RichText::new("Members").size(11.0));
        changed |= segmented(ui, &mut edited.members, &[(Members::Connected, "Connected"), (Members::All, "All")]);
        ui.label(RichText::new("Order").size(11.0));
        changed |= segmented(ui, &mut edited.order, &[(Order::Source, "Source"), (Order::Access, "Access")]);
        ui.label(RichText::new("Traced cards").size(11.0));
        changed |= segmented(ui, &mut edited.traced, &[(Fold::Open, "Open"), (Fold::Folded, "Folded")]);
        ui.label(RichText::new("Connected cards").size(11.0));
        changed |= segmented(ui, &mut edited.connected, &[(Fold::Open, "Open "), (Fold::Folded, "Folded ")]);
        ui.label(RichText::new("Signatures").size(11.0));
        changed |= segmented(ui, &mut edited.signatures, &[(Signatures::Auto, "Auto"), (Signatures::On, "On"), (Signatures::Off, "Off")]);
        if changed {
            acts.push(Act::Options(edited));
        }
    });
}

fn apply(state: &mut AppState, acts: Vec<Act>) {
    for act in acts {
        // An action that does not apply (nothing ahead, no call sites) says
        // so with an error the click has no use for.
        let done = match act {
            Act::GoBack => actions::history(state, false),
            Act::GoForward => actions::history(state, true),
            Act::Close => actions::close(state),
            Act::ToggleMaximize => actions::toggle_maximize(state),
            Act::ToggleMinimize => actions::toggle_minimize(state),
            Act::StepTo(index) => {
                if let Some(trace) = &mut state.trace {
                    trace.step_to(index);
                }
                Ok(serde_json::Value::Null)
            }
            Act::Widen(key) => actions::widen(state, Some(key)),
            Act::GoTo => actions::go_to(state, None),
            Act::Open(key) => actions::go_to(state, Some(key)),
            Act::Side(direction) => {
                if let Some(trace) = &mut state.trace
                    && trace.direction() != direction
                {
                    trace.set_direction(direction);
                }
                Ok(serde_json::Value::Null)
            }
            Act::Select(key) => {
                if let Some(trace) = &mut state.trace {
                    trace.select(Some(key));
                }
                Ok(serde_json::Value::Null)
            }
            Act::StepIn => actions::step_into(state),
            Act::Site(delta) => actions::call_site(state, delta),
            Act::ClearFocus => actions::clear_focus(state),
            Act::Options(options) => {
                if let Some(trace) = &mut state.trace {
                    trace.options = options;
                }
                Ok(serde_json::Value::Null)
            }
            Act::Resize(delta) => actions::resize(state, delta),
            Act::ResizeTo(height) => actions::resize_to(state, height),
            Act::ColumnWidth(width) => {
                if let Some(trace) = &mut state.trace {
                    trace.column_width = width.clamp(*crate::trace::COLUMN_WIDTHS.start(), *crate::trace::COLUMN_WIDTHS.end());
                }
                Ok(serde_json::Value::Null)
            }
            Act::TakeKeys => actions::give_keys(state, true),
        };
        if let Err(error) = done {
            tracing::debug!(%error, "trace action did not apply");
        }
    }
}

/// The groups of the column for `direction`, for the buttons that show both counts.
pub(super) fn groups<'a>(view: &View<'a>, direction: Direction) -> &'a [crate::trace::DirGroup] {
    view.worked.groups(direction)
}

pub(super) fn muted(view: &View) -> Color32 {
    view.theme.text_muted
}
