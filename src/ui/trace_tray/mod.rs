//! The trace tray: a card that floats over the canvas and reads the code's
//! relations.
//!
//! Left to right: the steps of the trail already walked, the callers (when the
//! tray reads callers), the construct being traced with its members, and the
//! dependencies (when it reads dependencies). The model is in [`crate::trace`];
//! this draws it and turns clicks into the same actions the keys run.

mod card;
mod column;
mod ribbon;

pub use ribbon::Emphasis;

use egui::{Color32, FontId, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::highlight::syntect_hl::Highlighter;
use crate::model::ConstructKey;
use crate::state::AppState;
use crate::trace::actions::{self, scene_of};
use crate::trace::{CallSite, DEFAULT_HEIGHT, Direction, Fold, Members, Options, Order, Signatures, TraceState, TrayMode};
use crate::ui::icons;
use crate::ui::theme::Theme;
use crate::ui::tokens::tokens;

/// How far the docked tray is from the edges of the canvas.
pub const INSET: f32 = 12.0;
/// The strip along the top edge that resizes the docked tray.
const HANDLE: f32 = 8.0;
const RADIUS: f32 = 8.0;
const MIN_HEIGHT: f32 = 140.0;
/// The narrowest the tray is: room for its header.
const MIN_WIDTH: f32 = 480.0;
/// The room on each side of the header and of the options.
const PAD_X: f32 = 16.0;
/// The room on each side of the columns, and under them.
const BODY_PAD_X: f32 = 8.0;
const BODY_PAD_BOTTOM: f32 = 12.0;
const HEADER_ROW: f32 = 24.0;
/// A minimized tray: the handle's room, the header and as much under it.
const MINIMIZED_HEIGHT: f32 = HANDLE + HEADER_ROW + HANDLE;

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
    /// Narrows the members to the ones the picked row touches, or shows all.
    Filter(bool),
    Options(Options),
    /// Makes the tray this much taller (the arrows on the handle).
    Resize(f32),
    /// Makes the tray this tall (the handle, the fit to its content).
    ResizeTo(f32),
    ColumnWidth(f32),
    /// Gives the plain keys back to the tray.
    TakeKeys,
}

/// What the tallest column has in it, as the columns measure it each frame.
pub(super) const CONTENT_HEIGHT: &str = "trace-content-height";
/// How wide the columns are together, as they were laid out last frame: the
/// docked tray is as wide as what it shows.
pub(super) const CONTENT_WIDTH: &str = "trace-content-width";
/// The height a tray fitted to its content has: what is over the columns,
/// the tallest column and the room under them.
const FIT_HEIGHT: &str = "trace-fit-height";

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

/// Where the tray is over `canvas`: all of it when maximized, else a card
/// inset from its bottom edge, centered and as wide as `content` asks.
fn place(canvas: Rect, tray: TrayMode, height: f32, content: f32) -> Rect {
    if tray == TrayMode::Maximized {
        return canvas;
    }
    let widest = (canvas.width() - 2.0 * INSET).max(0.0);
    let width = (content + 2.0 * BODY_PAD_X).clamp(MIN_WIDTH.min(widest), widest);
    let height = if tray == TrayMode::Minimized { MINIMIZED_HEIGHT } else { height };
    let min = Pos2::new((canvas.center().x - width / 2.0).round(), (canvas.bottom() - INSET - height).round());
    Rect::from_min_size(min, Vec2::new(width.round(), height.round()))
}

/// The height of the docked tray over a canvas `canvas` tall: the one that
/// was chosen, or else the default and no more than a third of the canvas.
fn docked_height(trace: &TraceState, canvas: f32) -> f32 {
    let tallest = (canvas - 2.0 * INSET).max(MIN_HEIGHT);
    let wanted = if trace.sized { trace.height } else { DEFAULT_HEIGHT.min(canvas / 3.0) };
    wanted.clamp(MIN_HEIGHT, tallest)
}

/// Draws the tray when it is open: a card that floats over `canvas`, the
/// rect the canvas is drawn in this frame, which keeps its size.
pub fn draw(ctx: &egui::Context, canvas: Rect, state: &mut AppState, highlighter: &mut Highlighter) {
    profiling::function_scope!();
    let Some(trace) = &mut state.trace else {
        state.trace_rect = None;
        return;
    };
    if let Some(asked) = trace.resize_to.take() {
        trace.height = asked;
        trace.sized = true;
    }
    let tray = trace.tray;
    let height = docked_height(trace, canvas.height());
    if tray == TrayMode::Docked {
        trace.height = height;
    }
    let fallback = 2.0 * trace.column_width + column::GUTTER_WIDTH + 40.0;
    let content = ctx.data(|data| data.get_temp::<f32>(Id::new(CONTENT_WIDTH))).unwrap_or(fallback);
    let rect = place(canvas, tray, height, content);
    state.trace_rect = Some(rect);
    let theme = state.theme.clone();
    let mut acts = Vec::new();
    egui::Area::new(Id::new("trace_tray")).order(egui::Order::Middle).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
        // All of the tray takes the pointer: the canvas under it does not
        // answer a click, a drag or the wheel there.
        ui.allocate_rect(rect, Sense::click_and_drag());
        backdrop(ui.painter(), rect, tray);
        let mut content = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(egui::Align::Min)));
        content.set_clip_rect(rect.intersect(ui.clip_rect()));
        body(&mut content, state, &theme, highlighter, tray, rect, &mut acts);
    });
    apply(state, acts);
}

/// The card the tray is drawn on: translucent over the canvas with a soft
/// shadow when it floats, opaque when it covers the canvas.
fn backdrop(painter: &egui::Painter, rect: Rect, tray: TrayMode) {
    let t = tokens();
    if tray == TrayMode::Maximized {
        painter.rect_filled(rect, 0.0, t.bg1);
        return;
    }
    let shadow = egui::epaint::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(140) };
    painter.add(shadow.as_shape(rect, RADIUS));
    painter.rect(rect, RADIUS, t.overlay_bg_strong, Stroke::new(1.0_f32, t.overlay_border), egui::StrokeKind::Inside);
}

fn body(ui: &mut egui::Ui, state: &AppState, theme: &Theme, highlighter: &mut Highlighter, tray: TrayMode, rect: Rect, acts: &mut Vec<Act>) {
    let Some(trace) = &state.trace else { return };
    let scene = scene_of(state);
    let Some(worked) = crate::trace::view::worked(state) else { return };
    let view = View { state, scene: &scene, trace, theme, sites: &worked.sites, worked: &worked, loading: actions::is_loading(state) };
    ui.spacing_mut().item_spacing.y = 0.0;
    if tray == TrayMode::Docked {
        handle(ui, &view, rect, acts);
    }
    ui.add_space(HANDLE);
    header(ui, &view, tray, acts);
    if tray == TrayMode::Minimized {
        return;
    }
    ui.add_space(2.0);
    tools(ui, &view, acts);
    ui.add_space(6.0);
    let chrome = ui.cursor().top() - rect.top();
    let columns = Rect::from_min_max(Pos2::new(rect.left() + BODY_PAD_X, ui.cursor().top()), Pos2::new(rect.right() - BODY_PAD_X, rect.bottom() - BODY_PAD_BOTTOM));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(columns).layout(Layout::top_down(egui::Align::Min)));
    inner.set_clip_rect(columns.intersect(ui.clip_rect()));
    column::columns(&mut inner, &view, highlighter, acts);
    let tallest = ui.data(|data| data.get_temp::<f32>(Id::new(CONTENT_HEIGHT))).unwrap_or(0.0);
    ui.data_mut(|data| data.insert_temp(Id::new(FIT_HEIGHT), chrome + tallest + column::FIT_ROOM + BODY_PAD_BOTTOM));
}

/// The strip along the top edge of the docked tray: dragged, it resizes the
/// tray; a double click fits the tray to what it shows; with the strip
/// focused the up and down arrows make the tray taller and shorter.
fn handle(ui: &mut egui::Ui, view: &View, rect: Rect, acts: &mut Vec<Act>) {
    let strip = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HANDLE));
    let bar = ui.interact(strip, Id::new("trace-tray-handle"), Sense::click_and_drag());
    bar.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Trace tray bar"));
    if bar.double_clicked() {
        if let Some(fitted) = ui.data(|data| data.get_temp::<f32>(Id::new(FIT_HEIGHT))) {
            acts.push(Act::ResizeTo(fitted));
        }
    } else if bar.dragged() && bar.drag_delta().y != 0.0 {
        acts.push(Act::ResizeTo(view.trace.height - bar.drag_delta().y));
    } else if bar.clicked() {
        bar.request_focus();
    }
    if bar.has_focus() {
        // The arrows are the handle's: they do not move the focus away.
        ui.memory_mut(|memory| memory.set_focus_lock_filter(bar.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
        let steps = ui.input(|input| i32::from(input.key_pressed(egui::Key::ArrowUp)) - i32::from(input.key_pressed(egui::Key::ArrowDown)));
        if steps != 0 {
            acts.push(Act::Resize(steps as f32 * actions::RESIZE_STEP));
        }
    }
    let t = tokens();
    let lit = bar.hovered() || bar.dragged() || bar.has_focus();
    let grip = Rect::from_center_size(strip.center(), Vec2::new(36.0, 3.0));
    ui.painter().rect_filled(grip, 1.5, if lit { t.info } else { t.border1 });
    bar.on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text("Drag or \u{2191}/\u{2193} to resize the tray \u{b7} double click to fit its contents");
}

fn icon_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(icons::ICON_FAMILY.into()))
}

/// A square button of the header (back, forward): bordered, with an icon.
fn step_button(ui: &mut egui::Ui, glyph: &str, label: &str, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(HEADER_ROW), if enabled { Sense::click() } else { Sense::hover() });
    let accessible = label.to_owned();
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, accessible.clone()));
    let t = tokens();
    let (fill, text) = if enabled && response.hovered() { (t.bg4, t.fg1) } else { (t.bg3, t.fg2) };
    let fade = if enabled { 1.0 } else { 0.4 };
    ui.painter().rect(rect, 6.0, fill.gamma_multiply(fade), Stroke::new(1.0_f32, t.border2.gamma_multiply(fade)), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, icon_font(12.0), text.gamma_multiply(fade));
    response.on_hover_text(label.to_owned())
}

/// A pill of the header (maximize, minimize, close): an icon on the overlay's
/// own fill.
fn pill_button(ui: &mut egui::Ui, glyph: &str, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
    let accessible = label.to_owned();
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible.clone()));
    let t = tokens();
    let (fill, text) = if response.hovered() { (t.bg4, t.fg1) } else { (t.overlay_bg, t.fg2) };
    ui.painter().rect(rect, 10.0, fill, Stroke::new(1.0_f32, t.overlay_border), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, icon_font(12.0), text);
    response.on_hover_text(label.to_owned())
}

/// The first row: the title, the history and, on the right, the buttons
/// that size and close the tray.
fn header(ui: &mut egui::Ui, view: &View, tray: TrayMode, acts: &mut Vec<Act>) {
    let trace = view.trace;
    let t = tokens();
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), HEADER_ROW), Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(PAD_X + 4.0);
        let title = RichText::new("TRACE").family(egui::FontFamily::Name(icons::MEDIUM_FAMILY.into())).size(10.0).extra_letter_spacing(0.8).color(t.fg4);
        ui.add(egui::Label::new(title).selectable(false));
        ui.add_space(4.0);
        if step_button(ui, icons::UNDO, "Back in the trace history", trace.can_go_back()).clicked() {
            acts.push(Act::GoBack);
        }
        if step_button(ui, icons::REDO, "Forward in the trace history", trace.can_go_forward()).clicked() {
            acts.push(Act::GoForward);
        }
        let (at, of) = trace.position();
        let position = ui.add(egui::Label::new(RichText::new(format!("{at}/{of}")).monospace().size(10.0).color(t.fg4)).selectable(false));
        position.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("History {at}/{of}")));

        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(PAD_X);
            if pill_button(ui, icons::CLOSE, "Close the trace tray").clicked() {
                acts.push(Act::Close);
            }
            let (glyph, minimize) = if tray == TrayMode::Minimized { (icons::CHEVRON_UP, "Open the trace tray") } else { (icons::MINUS, "Minimize the trace tray") };
            if pill_button(ui, glyph, minimize).clicked() {
                acts.push(Act::ToggleMinimize);
            }
            let (glyph, maximize) = if tray == TrayMode::Maximized { (icons::MINIMIZE, "Restore the trace tray") } else { (icons::MAXIMIZE_2, "Maximize the trace tray") };
            if pill_button(ui, glyph, maximize).clicked() {
                acts.push(Act::ToggleMaximize);
            }
            if view.loading {
                ui.label(RichText::new("Reading the language servers\u{2026}").size(10.0).color(t.fg4));
            }
            if !trace.keys && crate::ui::widgets::chip(ui, "Keys: canvas", view.theme.text_muted).on_hover_text("h j k l act on the canvas. Shift+Space or a click gives them back to the tray").interact(Sense::click()).clicked() {
                acts.push(Act::TakeKeys);
            }
        });
    });
}

/// One option of the second row: its name and its choices in small mono, the
/// chosen one in the info color. Returns whether the choice changed. The
/// widgets go straight into the row, which wraps: a group of its own would
/// ask for the whole width and leave the first line empty.
fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, name: &str, value: &mut T, choices: &[(T, &str)]) -> bool {
    let t = tokens();
    let mut changed = false;
    ui.add(egui::Label::new(RichText::new(format!("{name}:")).monospace().size(OPTION_FONT).color(t.fg4)).selectable(false));
    for (choice, text) in choices {
        let chosen = *value == *choice;
        let color = if chosen { t.info } else { t.fg4 };
        let response = ui.add(egui::Button::new(RichText::new(*text).monospace().size(OPTION_FONT).color(color)).frame(false));
        let label = format!("{name}: {text}");
        response.widget_info(move || egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, label.clone()));
        if response.clicked() && !chosen {
            *value = *choice;
            changed = true;
        }
    }
    ui.add_space(OPTION_GAP);
    changed
}

/// The size of the options' text: the design's smallest.
const OPTION_FONT: f32 = 9.0;
/// The room between one option and the next.
const OPTION_GAP: f32 = 12.0;

/// The second row: what the tray lists and how. It wraps when the tray is
/// narrow, so every option is always in view.
fn tools(ui: &mut egui::Ui, view: &View, acts: &mut Vec<Act>) {
    let mut edited = view.trace.options;
    let mut changed = false;
    // One line high: the row grows down by itself when it wraps.
    let top = ui.cursor().top();
    let row = Rect::from_min_max(Pos2::new(ui.max_rect().left() + PAD_X, top), Pos2::new(ui.max_rect().right() - PAD_X, top + OPTION_FONT + 4.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(row).layout(Layout::left_to_right(egui::Align::Center).with_main_wrap(true)), |ui| {
        let spacing = ui.spacing_mut();
        spacing.item_spacing = Vec2::new(4.0, 2.0);
        spacing.button_padding = Vec2::new(0.0, 0.0);
        spacing.interact_size.y = OPTION_FONT + 4.0;
        changed |= choice(ui, "Members", &mut edited.members, &[(Members::Connected, "Connected"), (Members::All, "All")]);
        changed |= choice(ui, "Order", &mut edited.order, &[(Order::Access, "Access"), (Order::Source, "Source")]);
        changed |= choice(ui, "Traced", &mut edited.traced, &[(Fold::Open, "Open"), (Fold::Folded, "Folded")]);
        changed |= choice(ui, "Connected", &mut edited.connected, &[(Fold::Open, "Open"), (Fold::Folded, "Folded")]);
        changed |= choice(ui, "Signatures", &mut edited.signatures, &[(Signatures::Auto, "Auto"), (Signatures::On, "On"), (Signatures::Off, "Off")]);
    });
    if changed {
        acts.push(Act::Options(edited));
    }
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
            Act::Filter(on) => actions::filter(state, on),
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
