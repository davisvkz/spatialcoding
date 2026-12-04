//! The columns of the tray: the steps of the trail already walked, each with
//! its card, and the exploration, a frame that holds the construct being
//! traced with its members, its callers or dependencies as cards, and the
//! gutter that counts the places where the two meet.

use std::ops::RangeInclusive;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use super::card::{self, Body, Card};
use super::ribbon::{self, Emphasis, Group};
use super::{Act, View, groups, muted};
use crate::canvas::card_style::{self, HeaderLabel};
use crate::canvas::scope_palette::scope_palette;
use crate::highlight::syntect_hl::Highlighter;
use crate::model::{Construct, ConstructKey, ConstructKind, Hue};
use crate::trace::{DirGroup, Direction, Fold, Members, totals};
use crate::ui::icons;
use crate::ui::tokens::{Callout, EXPLORATION_BORDER_ALPHA, EXPLORATION_FILL_ALPHA, RELATIVE_BORDER_ALPHA, RELATIVE_WASH_ALPHA, css_alpha, tokens, with_alpha};
use crate::ui::widgets;

/// How wide the column of an earlier step of the trail is.
const ENTRY_WIDTH: f32 = 260.0;
pub(super) const GUTTER_WIDTH: f32 = 56.0;
/// The room the columns leave under their content when the tray is fitted
/// to it: the frame of the exploration and the horizontal scroll bar.
pub(super) const FIT_ROOM: f32 = 22.0;
/// The height of a bar: the controls over a column, the title of a group.
const BAR: f32 = 24.0;
/// The room inside the frame of the exploration.
const FRAME_PAD: f32 = 4.0;
/// How far the gutter's arrow is from the top of the columns.
const GUTTER_TOP: f32 = 48.0;

/// The fonts of the tray's small print.
fn ui_font(size: f32) -> FontId {
    FontId::proportional(size)
}

fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn icon_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(icons::ICON_FAMILY.into()))
}

pub(super) fn columns(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, acts: &mut Vec<Act>) {
    let height = (ui.available_height() - 10.0).max(60.0);
    let frame = view.trace.frame();
    let links = links_of(view);
    ribbon::clear(ui);
    ui.data_mut(|data| data.insert_temp(egui::Id::new(super::CONTENT_HEIGHT), 0.0_f32));
    let scrolled = egui::ScrollArea::horizontal().id_salt("trace-columns").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for index in 0..frame.primary {
                entry_column(ui, view, highlighter, &links, index, height, acts);
                ui.add_space(6.0);
            }
            let explored = exploration(ui, view, highlighter, &links, height, acts);
            // A step newly read is brought into view, once: with a long
            // trail the exploration starts past the edge of the tray.
            let seen = egui::Id::new("trace-explored-seen");
            let now = (view.trace.primary().as_str().to_owned(), frame.primary);
            if ui.data(|data| data.get_temp::<(String, usize)>(seen)).as_ref() != Some(&now) {
                ui.data_mut(|data| data.insert_temp(seen, now));
                ui.scroll_to_rect_animation(explored, None, egui::style::ScrollAnimation::none());
            }
            for index in frame.primary + 1..frame.trail.len() {
                ui.add_space(6.0);
                entry_column(ui, view, highlighter, &links, index, height, acts);
            }
        });
    });
    // The docked tray is as wide as what the columns hold.
    let width = scrolled.content_size.x;
    let known = ui.data(|data| data.get_temp::<f32>(egui::Id::new(super::CONTENT_WIDTH)));
    if known.is_none_or(|known| (known - width).abs() > 0.5) {
        ui.data_mut(|data| data.insert_temp(egui::Id::new(super::CONTENT_WIDTH), width));
        ui.ctx().request_repaint();
    }
    // The ribbons, once every card has said where it and its lines are.
    ribbon::paint(ui, ui.painter(), scrolled.inner_rect, &links);
}

/// The column the card of step `step` of the trail is in.
fn column_of(view: &View, step: usize) -> u32 {
    if step == view.trace.frame().primary { ribbon::PRIMARY } else { step as u32 }
}

/// The links whose call sites the tray draws: between each step of the
/// trail and the next, between the traced construct and the picked row, and
/// (with no row picked and the connected cards open) each of the rows.
fn links_of<'a>(view: &View<'a>) -> Vec<Group<'a>> {
    let frame = view.trace.frame();
    let focused = frame.focus.is_some();
    let at = |sites: &[crate::trace::CallSite]| (!sites.is_empty()).then(|| frame.call_site.min(sites.len() - 1));
    let mut links = Vec::new();
    for (index, sites) in view.worked.steps.iter().enumerate() {
        let Some(via) = frame.trail.get(index + 1).and_then(|step| step.via) else { continue };
        // The step after is a dependency of this one (this one uses it), or
        // a caller of it.
        let (user, used) = if via == Direction::Dependencies { (index, index + 1) } else { (index + 1, index) };
        // With no row picked the gutter steps through the link that reaches
        // the step being read.
        let read = !focused && index + 1 == frame.primary;
        let sites: &[crate::trace::CallSite] = if read { view.sites } else { sites };
        links.push(Group {
            id: index,
            sites,
            current: if read { at(sites) } else { (!sites.is_empty()).then_some(0) },
            source: column_of(view, user),
            lands: column_of(view, used),
            strong: Emphasis::Step,
            rest: Emphasis::Receded,
            callout: Callout::Focus,
            read,
        });
    }
    // A caller's lines are in its own card and reach the traced construct;
    // the traced construct's lines reach its dependency.
    let (source, lands) = match frame.direction {
        Direction::Callers => (ribbon::CONNECTED, ribbon::PRIMARY),
        Direction::Dependencies => (ribbon::PRIMARY, ribbon::CONNECTED),
    };
    if focused {
        links.push(Group {
            id: ribbon::RELATIVE,
            sites: view.sites,
            current: at(view.sites),
            source,
            lands,
            strong: Emphasis::Selected,
            rest: Emphasis::Receded,
            callout: Callout::Relative,
            read: true,
        });
    }
    for (index, (_, sites)) in view.worked.rows.iter().enumerate() {
        links.push(Group {
            id: ribbon::row_group(index),
            sites,
            current: None,
            source,
            lands,
            strong: Emphasis::Connection,
            rest: Emphasis::Connection,
            callout: Callout::Member,
            read: false,
        });
    }
    links
}

/// The room a column leaves at its left and right, so the ring around a
/// card is not cut and the scroll bar is clear of the cards.
const COLUMN_PAD: (i8, i8) = (6, 12);

/// A column of fixed size: `top` stays in place over `add`, which scrolls on
/// its own.
fn fixed(ui: &mut egui::Ui, id: impl std::hash::Hash, width: f32, height: f32, top: impl FnOnce(&mut egui::Ui), add: impl FnOnce(&mut egui::Ui)) {
    let inner = width - (COLUMN_PAD.0 + COLUMN_PAD.1) as f32;
    ui.allocate_ui_with_layout(Vec2::new(width, height), Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let above = ui.cursor().top();
        egui::Frame::NONE.inner_margin(Margin { left: COLUMN_PAD.0, right: COLUMN_PAD.1, top: 0, bottom: 4 }).show(ui, |ui| {
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 4.0;
            top(ui);
        });
        let bar = ui.cursor().top() - above;
        let shown = egui::ScrollArea::vertical().id_salt(id).max_height((height - bar).max(20.0)).auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(Margin { left: COLUMN_PAD.0, right: COLUMN_PAD.1, top: 2, bottom: 6 }).show(ui, |ui| {
                ui.set_width(inner);
                ui.spacing_mut().item_spacing.y = 4.0;
                add(ui);
            });
        });
        // The tallest column is what the tray is fitted to.
        ui.data_mut(|data| {
            let tallest = data.get_temp_mut_or_default::<f32>(egui::Id::new(super::CONTENT_HEIGHT));
            *tallest = tallest.max(bar + shown.content_size.y);
        });
    });
}

/// The edge of a column, dragged to make both columns wider or narrower.
fn divider(ui: &mut egui::Ui, view: &View, height: f32, acts: &mut Vec<Act>) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(5.0, height), Sense::drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Resize the trace columns"));
    let response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    if response.dragged() && response.drag_delta().x != 0.0 {
        acts.push(Act::ColumnWidth(view.trace.column_width + response.drag_delta().x));
    }
    if response.hovered() || response.dragged() {
        ui.painter().line_segment([rect.center_top(), rect.center_bottom()], Stroke::new(2.0_f32, tokens().info));
    }
}

/// How a control of a bar is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    /// Outlined and washed in the info color: what the tray is reading.
    Active,
    /// A quiet button.
    Plain,
    /// Only its text.
    Bare,
}

/// A control one bar high made of `parts` (a text, its font and its color)
/// side by side. It is painted, so its one accessible name is `label`.
fn bar_item(ui: &mut egui::Ui, parts: &[(&str, FontId, Color32)], look: Look, label: &str, sense: Sense) -> egui::Response {
    let galleys: Vec<_> = parts.iter().map(|(text, font, color)| ui.painter().layout_no_wrap((*text).to_owned(), font.clone(), *color)).collect();
    let (gap, pad) = (5.0, if look == Look::Bare { 2.0 } else { 6.0 });
    let width = galleys.iter().map(|galley| galley.size().x).sum::<f32>() + gap * galleys.len().saturating_sub(1) as f32 + 2.0 * pad;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, BAR), sense);
    let kind = if sense == Sense::hover() { egui::WidgetType::Label } else { egui::WidgetType::Button };
    let accessible = label.to_owned();
    response.widget_info(move || egui::WidgetInfo::labeled(kind, true, accessible.clone()));
    let t = tokens();
    let hovered = sense != Sense::hover() && response.hovered();
    match look {
        Look::Active => {
            let fill = css_alpha(t.info, if hovered { 51 } else { EXPLORATION_FILL_ALPHA });
            ui.painter().rect(rect, 2.0, fill, Stroke::new(1.0_f32, css_alpha(t.info, EXPLORATION_BORDER_ALPHA)), egui::StrokeKind::Inside);
        }
        Look::Plain => {
            let (fill, edge) = if hovered { (t.bg4, t.border2) } else { (t.bg3, t.border1) };
            ui.painter().rect(rect, 2.0, fill, Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
        }
        Look::Bare => {}
    }
    let mut x = rect.left() + pad;
    for galley in galleys {
        let size = galley.size();
        ui.painter().galley(Pos2::new(x, rect.center().y - size.y / 2.0), galley, Color32::WHITE);
        x += size.x + gap;
    }
    response
}

/// A small round button of the gutter.
fn round_button(ui: &mut egui::Ui, glyph: &str, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    let accessible = label.to_owned();
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible.clone()));
    let t = tokens();
    let (fill, text) = if response.hovered() { (t.bg4, t.fg1) } else { (t.bg2, t.fg3) };
    ui.painter().circle(rect.center(), 9.0, fill, Stroke::new(1.0_f32, t.border2));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, icon_font(11.0), text);
    response.on_hover_text(label.to_owned())
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The lines that declare a construct: its `{header}` when it has one.
fn signature_of(view: &View, construct: &Construct) -> RangeInclusive<usize> {
    construct
        .children
        .iter()
        .filter_map(|key| view.scene.construct(key))
        .find(|child| child.kind == ConstructKind::Header)
        .map(|header| header.lines.start..=header.lines.end)
        .unwrap_or(construct.decl_line..=construct.decl_line)
}

/// The path and the text of the file that goes by `id`: an open file's node,
/// or a closed file that was read.
fn source_of<'a>(view: &'a View, id: u64) -> Option<(&'a std::path::Path, &'a str)> {
    if let Some(file) = view.scene.closed_file(id) {
        return Some((file.path.as_path(), &*file.text));
    }
    let node = view.state.node_store.get_file(id)?;
    Some((node.path.as_path(), node.content.as_str()))
}

/// Why the closed files only show their imports, when that is so: no
/// language server answers for the kind of file being traced.
fn imports_only(view: &View) -> Option<String> {
    use crate::analysis::lsp::manager::ServerStatus;
    if view.scene.closed_count() == 0 {
        return None;
    }
    let root = view.state.loaded_dir.as_deref()?;
    let file = view.trace.primary().file_part();
    let extension = std::path::Path::new(file).extension()?.to_string_lossy().into_owned();
    let answering = crate::analysis::lsp::server_for(std::path::Path::new(file))
        .is_some_and(|(server, _)| !matches!(view.state.lsp.manager.status(server, root), None | Some(ServerStatus::Failed(_))));
    (!answering).then(|| format!("Closed files: imports only. No language server answers for .{extension}"))
}

/// A line that says what the list may be missing.
fn notice(ui: &mut egui::Ui, text: &str) {
    let warning = tokens().warning;
    egui::Frame::NONE
        .fill(with_alpha(warning, 26))
        .stroke(Stroke::new(1.0_f32, with_alpha(warning, 110)))
        .corner_radius(4.0)
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(10.5).color(warning)).wrap());
        });
}

/// "in the 5 open files", and the closed ones when some were read.
fn where_read(view: &View) -> String {
    let open = plural(view.scene.file_count(), "open file", "open files");
    match view.scene.closed_count() {
        0 => format!("in the {open}"),
        closed => format!("in the {open} and {}", plural(closed, "closed one", "closed ones")),
    }
}

/// The card of `key` in `column`, or `None` when its file was not read. It
/// carries the call sites of the links whose lines are in that column.
fn card_for<'a>(view: &'a View, links: &[Group], column: u32, key: &ConstructKey, fold: Fold, emphasized: bool, note: Option<String>) -> Option<Card<'a>> {
    let construct = view.scene.construct(key)?;
    let node_id = view.scene.node_of(key)?;
    let (path, content) = source_of(view, node_id)?;
    let lines = construct.lines.start..=construct.lines.end;
    let count = construct.lines.end + 1 - construct.lines.start;
    // The name at a call site, counted from the start of its line; a place
    // known only by its line has no name to box.
    let file = view.scene.file(key);
    let name_of = |site: &crate::trace::CallSite| {
        let line = file?.line_bytes(site.line);
        (site.bytes != line && site.bytes.start >= line.start).then(|| (site.bytes.start - line.start, site.bytes.end - line.start))
    };
    let mut sites = Vec::new();
    for link in links.iter().filter(|link| link.source == column) {
        for (place, site) in link.sites.iter().enumerate().filter(|(_, site)| site.node == node_id && lines.contains(&site.line)) {
            sites.push(card::Site {
                group: link.id,
                place,
                line: site.line,
                name: name_of(site),
                emphasis: link.emphasis(place),
                current: link.current == Some(place),
                callout: link.callout,
                pick: link.read,
            });
        }
    }
    let body = if fold == Fold::Folded || construct.kind == ConstructKind::File {
        Body::Folded
    } else {
        Body::for_signatures(view.trace.options.signatures, count)
    };
    Some(Card {
        name: view.scene.name(key),
        kind: construct.kind,
        access: construct.access,
        path,
        content,
        signature: signature_of(view, construct),
        lines,
        sites,
        body,
        emphasized,
        hue: construct.hue,
        key: construct.key.as_str(),
        note,
    })
}

/// A click on the callout of a call site reads that place.
fn read_picked(view: &View, drawn: &card::Drawn, acts: &mut Vec<Act>) {
    if let Some((_, place)) = drawn.picked {
        let at = view.trace.frame().call_site.min(view.sites.len().saturating_sub(1));
        if place != at {
            acts.push(Act::Site(place as i64 - at as i64));
        }
    }
}

/// The exploration: the construct being traced and the column that is open
/// on it, with the gutter between them, in one frame of the info color.
fn exploration(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, links: &[Group], height: f32, acts: &mut Vec<Act>) -> Rect {
    let t = tokens();
    let callers = groups(view, Direction::Callers);
    let dependencies = groups(view, Direction::Dependencies);
    let inner = (height - 2.0 * FRAME_PAD - 2.0).max(40.0);
    egui::Frame::NONE
        .fill(css_alpha(t.info, EXPLORATION_FILL_ALPHA))
        .stroke(Stroke::new(1.0_f32, css_alpha(t.focus, EXPLORATION_BORDER_ALPHA)))
        .corner_radius(8.0)
        .inner_margin(FRAME_PAD)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                match view.trace.frame().direction {
                    Direction::Callers => {
                        connected_column(ui, view, highlighter, links, callers, inner, acts);
                        divider(ui, view, inner, acts);
                        gutter(ui, view, inner, acts);
                        primary_column(ui, view, highlighter, links, (callers, dependencies), inner, acts);
                        divider(ui, view, inner, acts);
                    }
                    Direction::Dependencies => {
                        primary_column(ui, view, highlighter, links, (callers, dependencies), inner, acts);
                        divider(ui, view, inner, acts);
                        gutter(ui, view, inner, acts);
                        connected_column(ui, view, highlighter, links, dependencies, inner, acts);
                        divider(ui, view, inner, acts);
                    }
                }
            });
        })
        .response
        .rect
}

/// An earlier (or later) step of the trail: which way it was taken, its
/// place in the folder and its card on a hatched surface, with the call
/// site that leads to the next step marked.
fn entry_column(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, links: &[Group], index: usize, height: f32, acts: &mut Vec<Act>) {
    let frame = view.trace.frame();
    let Some(step) = frame.trail.get(index) else { return };
    let key = &step.key;
    let t = tokens();
    // A step before the one being read is upstream of it when the next step
    // is its dependency; a step after it is upstream when it is a caller.
    let upstream = if index < frame.primary {
        frame.trail.get(index + 1).and_then(|next| next.via) != Some(Direction::Callers)
    } else {
        step.via == Some(Direction::Callers)
    };
    let name = view.scene.name(key);
    let heading = |ui: &mut egui::Ui, acts: &mut Vec<Act>| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let heading = format!("TRACE \u{b7} {}", if upstream { "UPSTREAM" } else { "DOWNSTREAM" });
            let font = FontId::new(10.0, egui::FontFamily::Name(icons::MEDIUM_FAMILY.into()));
            let response = bar_item(ui, &[(&heading, font, t.fg4)], Look::Bare, &format!("Step {}: {name}", index + 1), Sense::click());
            if response.on_hover_text(format!("Read step {} again: {}", index + 1, key.as_str())).clicked() {
                acts.push(Act::StepTo(index));
            }
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                go_to(ui, view, key, acts);
            });
        });
    };
    let mut bar_acts = Vec::new();
    let top = |ui: &mut egui::Ui| heading(ui, &mut bar_acts);
    fixed(ui, ("trace-step", index), ENTRY_WIDTH, height, top, |ui| {
        let behind = ui.painter().add(egui::Shape::Noop);
        let surface = egui::Frame::NONE.stroke(Stroke::new(1.0_f32, t.trace_surface_border)).corner_radius(2.0).inner_margin(4.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            location(ui, key);
            match card_for(view, links, index as u32, key, view.trace.options.traced, false, None) {
                Some(card) => {
                    let drawn = card::draw(ui, view.theme, highlighter, &card);
                    ribbon::remember_card(ui, index as u32, key.as_str(), drawn.response.rect);
                    ribbon::remember_main(ui, index as u32, drawn.response.rect);
                }
                None => {
                    ui.label(RichText::new(name.clone()).color(muted(view)));
                }
            }
        });
        ui.painter().set(behind, hatch(surface.response.rect.shrink(1.0), t.trace_surface_hatch));
    });
    acts.append(&mut bar_acts);
}

/// Thin lines at 45° across `rect`, 7 px apart: the surface of a step of
/// the trail.
fn hatch(rect: Rect, color: Color32) -> egui::Shape {
    const PERIOD: f32 = 7.0;
    let (width, height) = (rect.width(), rect.height());
    let stroke = Stroke::new(1.0_f32, color);
    let mut lines = Vec::new();
    let mut along = PERIOD;
    while along < width + height {
        // The points of the rect whose distances from its left and top
        // edges add up to `along`.
        let top = if along <= width { Pos2::new(rect.left() + along, rect.top()) } else { Pos2::new(rect.right(), rect.top() + along - width) };
        let left = if along <= height { Pos2::new(rect.left(), rect.top() + along) } else { Pos2::new(rect.left() + along - height, rect.bottom()) };
        lines.push(egui::Shape::line_segment([top, left], stroke));
        along += PERIOD;
    }
    egui::Shape::Vec(lines)
}

/// Where a construct's file is in the folder: its directories and its file,
/// each with its icon.
fn location(ui: &mut egui::Ui, key: &ConstructKey) {
    let t = tokens();
    let parts: Vec<&str> = key.file_part().split('/').filter(|part| !part.is_empty()).collect();
    let mut job = LayoutJob::default();
    let text = |font: FontId, color: Color32| TextFormat { font_id: font, color, valign: egui::Align::Center, ..Default::default() };
    for (at, part) in parts.iter().enumerate() {
        let file = at + 1 == parts.len();
        if at > 0 {
            job.append(" / ", 0.0, text(mono(10.0), t.fg3));
        }
        let hue = scope_palette(if file { Hue::File } else { Hue::Directory }).color;
        job.append(if file { icons::FILE_TEXT } else { icons::FOLDER }, 0.0, text(icon_font(11.0), hue));
        job.append(part, 4.0, text(ui_font(10.0), t.fg1));
    }
    job.wrap.max_rows = 1;
    job.wrap.max_width = ui.available_width() - 8.0;
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), BAR), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, t.bg1);
    ui.painter().galley(Pos2::new(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0), galley, t.fg1);
}

/// "go to": brings a construct to the middle of the canvas. Its arrow points
/// to where the construct is on the canvas now; it is faint when the file is
/// not on the canvas, where the click opens it.
fn go_to(ui: &mut egui::Ui, view: &View, key: &ConstructKey, acts: &mut Vec<Act>) {
    let t = tokens();
    let name = view.scene.name(key);
    let closed = view.scene.is_closed(key);
    let placed = view.scene.open_node_of(key).and_then(|node| view.state.node_store.get_file(node));
    if !closed && placed.is_none() {
        return;
    }
    let label = if closed { format!("Open {name} on the canvas") } else { format!("go to {name} on the canvas") };
    let galley = ui.painter().layout_no_wrap("go to".to_owned(), ui_font(9.5), t.fg2);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(galley.size().x + 30.0, BAR), Sense::click());
    let accessible = label.clone();
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible.clone()));
    let (fill, edge) = if response.hovered() { (t.bg4, t.border2) } else { (t.bg3, t.border1) };
    ui.painter().rect(rect, 2.0, fill, Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
    // The arrow: from the button toward the construct's file on the canvas.
    let middle = Pos2::new(rect.left() + 12.0, rect.center().y);
    let way = placed
        .map(|node| view.state.viewport.world_to_screen_rect(node.world_rect(view.state.settings.node_width, view.state.settings.font_size)).center() - middle)
        .filter(|way| way.length() > 1.0)
        .map_or(Vec2::new(0.0, -1.0), |way| way.normalized());
    let color = if closed { t.fg2.gamma_multiply(0.3) } else { t.fg2 };
    let (tip, tail) = (middle + way * 5.0, middle - way * 5.0);
    let across = Vec2::new(-way.y, way.x);
    let stroke = Stroke::new(1.5_f32, color);
    ui.painter().line_segment([tail, tip], stroke);
    ui.painter().line_segment([tip, tip - way * 4.0 + across * 3.5], stroke);
    ui.painter().line_segment([tip, tip - way * 4.0 - across * 3.5], stroke);
    ui.painter().galley(Pos2::new(rect.left() + 23.0, rect.center().y - galley.size().y / 2.0), galley, t.fg2);
    if response.on_hover_text(label).clicked() {
        acts.push(if *key == *view.trace.primary() { Act::GoTo } else { Act::Open(key.clone()) });
    }
}

/// The bar over the traced construct: what is being explored, the button
/// that opens the other side with its count and its key, and "go to".
fn primary_bar(ui: &mut egui::Ui, view: &View, both: (&[DirGroup], &[DirGroup]), acts: &mut Vec<Act>) {
    let t = tokens();
    let frame = view.trace.frame();
    let primary = view.trace.primary();
    let name = view.scene.name(primary);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        bar_item(ui, &[("Exploring", ui_font(9.5), t.fg2), (&name, mono(9.5), t.fg1)], Look::Active, &format!("Exploring {name}"), Sense::hover())
            .on_hover_text(primary.as_str());
        if view.scene.is_closed(primary) {
            widgets::chip(ui, "closed", muted(view)).on_hover_text("This file is not on the canvas: it was read from disk");
        }
        // The side that is open says its count over its own column; the
        // other side is a button here.
        let other = frame.direction.flip();
        let (groups, key) = match other {
            Direction::Callers => (both.0, "h"),
            Direction::Dependencies => (both.1, "l"),
        };
        let count = totals(groups).1;
        // Never "0" while the answers are still coming.
        let count = if view.loading && count == 0 { "\u{2026}".to_owned() } else { count.to_string() };
        let word = format!("Explore {}", other.label().to_lowercase());
        let dot = format!("\u{b7} {count}");
        let parts = [(icons::TELESCOPE, icon_font(11.0), t.fg2), (word.as_str(), ui_font(9.5), t.fg1), (dot.as_str(), mono(9.0), t.fg3), (key, mono(9.0), t.fg3)];
        let response = bar_item(ui, &parts, Look::Active, &format!("{} \u{b7} {count}", other.label()), Sense::click());
        if response.on_hover_text(format!("{} of {name} (key {key})", other.label())).clicked() {
            acts.push(Act::Side(other));
        }
        go_to(ui, view, primary, acts);
    });
}

/// How many of the traced construct's members are listed, and why not all.
/// Narrowed to a picked row it is the relative focus's, with the Filter
/// that shows every member again while the row stays picked.
fn members_notice(ui: &mut egui::Ui, view: &View, acts: &mut Vec<Act>) {
    let t = tokens();
    let frame = view.trace.frame();
    let members = &view.worked.members;
    if members.total == 0 {
        return;
    }
    let mut text = format!("Showing {} of {} members", members.shown.len(), members.total);
    match &members.narrowed_to {
        Some(focus) => text.push_str(&format!(": those {} touches", view.scene.name(focus))),
        // A picked row with its filter off: every member is listed.
        None if frame.focus.is_some() => {}
        None if view.trace.options.members == Members::Connected => {
            text.push_str(&format!(": the ones with {}", if frame.direction == Direction::Callers { "callers" } else { "dependencies" }));
        }
        None => {}
    }
    let relative = frame.focus.is_some();
    let (fill, edge, ink) = if relative {
        (css_alpha(t.relative, RELATIVE_WASH_ALPHA), css_alpha(t.relative, RELATIVE_BORDER_ALPHA), t.relative_text)
    } else {
        (Color32::TRANSPARENT, t.border1, t.fg4)
    };
    let shown = egui::Frame::NONE.fill(fill).corner_radius(2.0).inner_margin(Margin::symmetric(6, 2)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
            ui.add(egui::Label::new(RichText::new(text).size(9.5).color(ink)).selectable(false));
            if relative {
                let on = !frame.unfiltered;
                let color = if on { t.relative_text } else { t.fg4 };
                let button = egui::Button::new(RichText::new("Filter").size(9.5).color(color))
                    .fill(if on { css_alpha(t.relative, 31) } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0_f32, css_alpha(color, 115)))
                    .corner_radius(8.0);
                let response = ui.add(button);
                response.widget_info(move || egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, "Filter"));
                let hint = if on { "Show every member; the row stays picked" } else { "Show only the members the picked row touches" };
                if response.on_hover_text(hint).clicked() {
                    acts.push(Act::Filter(!on));
                }
            }
        });
    });
    card_style::paint_dashed_rect(ui.painter(), shown.response.rect, Stroke::new(1.0_f32, edge));
}

/// The chain of constructs that hold the traced one, each with its icon;
/// each can be read instead.
fn breadcrumb(ui: &mut egui::Ui, view: &View, primary: &ConstructKey, acts: &mut Vec<Act>) {
    let mut chain = Vec::new();
    let mut at = primary.clone();
    while let Some(parent) = view.scene.parent_of(&at) {
        if parent.as_str() == ConstructKey::ROOT {
            break;
        }
        chain.push(parent.clone());
        at = parent;
    }
    if chain.is_empty() {
        return;
    }
    chain.reverse();
    let t = tokens();
    egui::Frame::NONE.fill(t.bg1).corner_radius(2.0).inner_margin(Margin::symmetric(4, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
            for (index, key) in chain.iter().enumerate() {
                if index > 0 {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, BAR), Sense::hover());
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "/", mono(10.0), t.fg3);
                }
                let name = view.scene.name(key);
                let construct = view.scene.construct(key);
                let kind = construct.map_or(ConstructKind::Directory, |construct| construct.kind);
                let glyph = match kind {
                    ConstructKind::File => icons::FILE_TEXT,
                    kind => icons::construct_icon(kind).unwrap_or(icons::FOLDER),
                };
                let hue = construct.and_then(|construct| construct.hue).unwrap_or(if kind == ConstructKind::File { Hue::File } else { Hue::Directory });
                let parts = [(glyph, icon_font(11.0), scope_palette(hue).color), (name.as_str(), ui_font(10.0), t.fg1)];
                let response = bar_item(ui, &parts, Look::Bare, &format!("Widen to {name}"), Sense::click());
                if response.on_hover_text(format!("Widen the frame to {}", key.as_str())).clicked() {
                    acts.push(Act::Widen(key.clone()));
                }
            }
        });
    });
}

/// What a group's title says.
struct GroupTitle<'a> {
    hue: Hue,
    icon: &'static str,
    name: &'a str,
    kind: &'static str,
    /// What the pointer over the title is told.
    tip: String,
}

/// A frame in the colors of `title.hue` with a title that folds it: a
/// directory or a file of the connected column, or the traced construct
/// around its members. Returns the frame and the title's rect.
fn group_frame(ui: &mut egui::Ui, id: impl std::hash::Hash, title: GroupTitle, ring: bool, add: impl FnOnce(&mut egui::Ui)) -> (Rect, Rect) {
    let id = egui::Id::new(id);
    let folded = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    let palette = scope_palette(title.hue);
    let behind = ui.painter().add(egui::Shape::Noop);
    let mut header = Rect::NOTHING;
    let margin = Margin { left: 4, right: 4, top: 0, bottom: if folded { 0 } else { 4 } };
    let shown = egui::Frame::NONE.fill(palette.bg).stroke(Stroke::new(1.0_f32, palette.border)).corner_radius(4.0).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), BAR), Sense::hover());
        header = rect;
        let chevron = Rect::from_min_size(rect.min, Vec2::new(16.0, BAR));
        let fold = ui.interact(chevron, id.with("fold"), Sense::click());
        let label = format!("{} {}", if folded { "Unfold" } else { "Fold" }, title.name.trim_end_matches('/'));
        fold.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone()));
        let t = tokens();
        ui.painter().text(chevron.center(), egui::Align2::CENTER_CENTER, icons::CHEVRONS_UP_DOWN, icon_font(11.0), if fold.hovered() { t.fg1 } else { t.fg3 });
        if fold.clicked() {
            ui.data_mut(|data| data.insert_temp(id, !folded));
        }
        let text = Rect::from_min_max(Pos2::new(chevron.right() - 4.0, rect.top()), rect.max);
        let label = HeaderLabel { icon: Some(title.icon), name: title.name, kind: title.kind, access: None, note: None, gate: None };
        card_style::paint_header(&ui.painter().with_clip_rect(text), text, 11.5, 1.0, false, label, palette);
        ui.interact(text, id.with("title"), Sense::hover()).on_hover_text(title.tip.clone());
        if !folded {
            add(ui);
        }
    });
    let rect = shown.response.rect;
    if ring {
        // The glow goes under the frame, the ring around it.
        ui.painter().set(behind, card::trace_halo(rect));
        card::paint_trace_outline(ui.painter(), rect);
    }
    (rect, header)
}

/// One card of the traced column, with its place recorded for the ribbons.
fn member_card(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, links: &[Group], key: &ConstructKey, emphasized: bool, acts: &mut Vec<Act>) -> Option<Rect> {
    match card_for(view, links, ribbon::PRIMARY, key, view.trace.options.traced, emphasized, None) {
        Some(card) => {
            let drawn = card::draw(ui, view.theme, highlighter, &card);
            ribbon::remember_card(ui, ribbon::PRIMARY, key.as_str(), drawn.response.rect);
            read_picked(view, &drawn, acts);
            Some(drawn.response.rect)
        }
        None => {
            ui.label(RichText::new(view.scene.name(key)).color(muted(view)));
            None
        }
    }
}

fn primary_column(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, links: &[Group], both: (&[DirGroup], &[DirGroup]), height: f32, acts: &mut Vec<Act>) {
    let trace = view.trace;
    let frame = trace.frame();
    let primary = trace.primary();
    let mut bar_acts = Vec::new();
    let top = |ui: &mut egui::Ui| {
        primary_bar(ui, view, both, &mut bar_acts);
        members_notice(ui, view, &mut bar_acts);
        breadcrumb(ui, view, primary, &mut bar_acts);
    };
    fixed(ui, "trace-primary", view.trace.column_width, height, top, |ui| {
        let members = &view.worked.members;
        if members.total == 0 {
            // A construct with nothing inside it: its own card.
            if let Some(rect) = member_card(ui, view, highlighter, links, primary, true, acts) {
                ribbon::remember_main(ui, ribbon::PRIMARY, rect);
            }
            return;
        }
        // A container: its title around the members that are listed.
        let construct = view.scene.construct(primary);
        let kind = construct.map_or(ConstructKind::File, |construct| construct.kind);
        let name = view.scene.name(primary);
        let (word, icon) = card_style::title_of(kind, &name);
        let title = GroupTitle {
            hue: construct.and_then(|construct| construct.hue).unwrap_or(Hue::File),
            icon: if kind == ConstructKind::File { icons::FILE_TEXT } else { icon.unwrap_or(icons::FILE) },
            name: &name,
            kind: word,
            tip: primary.as_str().to_owned(),
        };
        let (_, header) = group_frame(ui, ("trace-primary-frame", primary.as_str()), title, true, |ui| {
            for key in &members.shown {
                // A widened frame keeps the construct it was widened from in its ring.
                let emphasized = frame.scope.as_ref().is_some_and(|scope| view.scene.is_within(scope, key));
                member_card(ui, view, highlighter, links, key, emphasized, acts);
            }
        });
        ribbon::remember_main(ui, ribbon::PRIMARY, header);
    });
    acts.append(&mut bar_acts);
}

/// A caption in spaced capitals with its count, painted: its accessible
/// name is the plain `label`.
fn caption(ui: &mut egui::Ui, text: &str, count: &str, label: &str) {
    let t = tokens();
    let font = FontId::new(10.0, egui::FontFamily::Name(icons::MEDIUM_FAMILY.into()));
    let dot = format!("\u{b7} {count}");
    bar_item(ui, &[(text, font, t.fg4), (&dot, mono(10.0), t.fg4)], Look::Bare, label, Sense::hover());
}

/// Placeholder bars for what is still being read: the shape of the answer,
/// without a number that could be wrong.
fn skeleton(ui: &mut egui::Ui) {
    let fill = tokens().bg4;
    for width in [0.7, 0.5, 0.62] {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width() * width, 10.0), Sense::hover());
        ui.painter().rect_filled(rect, 5.0, fill);
        ui.add_space(4.0);
    }
}

fn connected_column(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, links: &[Group], groups: &[DirGroup], height: f32, acts: &mut Vec<Act>) {
    let frame = view.trace.frame();
    let callers = frame.direction == Direction::Callers;
    if frame.focus.is_none() {
        // Picked again later, the same card is brought into view again.
        ui.data_mut(|data| data.remove::<String>(egui::Id::new("trace-picked-seen")));
    }
    let (calls, items) = totals(groups);
    let top = |ui: &mut egui::Ui| {
        let side = if callers { "Callers" } else { "Dependencies" };
        // Never "0" while the answers are still coming.
        let count = if view.loading && groups.is_empty() { "\u{2026}".to_owned() } else { items.to_string() };
        caption(ui, &side.to_uppercase(), &count, &format!("{side} \u{b7} {count}"));
    };
    fixed(ui, "trace-connected", view.trace.column_width, height, top, |ui| {
        if groups.is_empty() {
            if view.loading {
                skeleton(ui);
                ui.label(RichText::new("Loading\u{2026}").size(10.5).color(muted(view)));
            } else {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format!("No {} {}", if callers { "callers" } else { "dependencies" }, where_read(view))).size(10.5).color(muted(view)));
                });
                for text in [imports_only(view), view.scene.left_out()].into_iter().flatten() {
                    notice(ui, &text);
                }
            }
            return;
        }
        let summary = if callers {
            format!("{} from {}", plural(calls, "call", "calls"), plural(items, "caller", "callers"))
        } else {
            format!("{} to {}", plural(calls, "call", "calls"), plural(items, "dependency", "dependencies"))
        };
        // What was counted and where it was read: the list may not be all.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            ui.label(RichText::new(summary).size(9.5).color(tokens().fg3));
            ui.label(RichText::new(where_read(view)).size(9.5).color(muted(view)));
        });
        if view.loading {
            // A partial answer: what is listed is real, and there may be more.
            notice(ui, "Loading\u{2026} more may come");
        }
        for text in [imports_only(view), view.scene.left_out()].into_iter().flatten() {
            notice(ui, &text);
        }
        // Directory, file, construct: each a frame inside the one before.
        for dir in groups {
            let name = format!("{}/", if dir.dir.is_empty() { "." } else { dir.dir.as_str() });
            let title = GroupTitle {
                hue: Hue::Directory,
                icon: icons::FOLDER,
                name: &name,
                kind: "directory",
                tip: format!("{} \u{b7} {} into everything inside it", dir.dir, plural(dir.calls, "call", "calls")),
            };
            group_frame(ui, ("trace-dir", &dir.dir), title, false, |ui| {
                for file in &dir.files {
                    let name = file.file.rsplit('/').next().unwrap_or(&file.file);
                    let title = GroupTitle { hue: Hue::File, icon: icons::FILE_TEXT, name, kind: "file", tip: format!("{name} \u{b7} {}", plural(file.calls, "call", "calls")) };
                    group_frame(ui, ("trace-file", &file.file), title, false, |ui| {
                        for item in &file.items {
                            item_card(ui, view, highlighter, links, item, acts);
                        }
                    });
                }
            });
        }
    });
}

/// The card of a caller or dependency, with its place recorded for the
/// ribbons: a click picks it and a double click follows it.
fn connected_card(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, card: &Card, item: &crate::trace::Item, label: &str, acts: &mut Vec<Act>) {
    let selected = view.trace.frame().focus.as_ref() == Some(&item.key);
    if view.scene.is_closed(&item.key) {
        let name = view.scene.name(&item.key);
        ui.horizontal(|ui| {
            widgets::chip(ui, "closed", muted(view)).on_hover_text("This file is not on the canvas: it was read from disk");
            if selected && ui.link(RichText::new(format!("Open {name} on the canvas")).size(10.5)).clicked() {
                acts.push(Act::Open(item.key.clone()));
            }
        });
    }
    let drawn = card::draw(ui, view.theme, highlighter, card);
    let rect = drawn.response.rect;
    ribbon::remember_card(ui, ribbon::CONNECTED, item.key.as_str(), rect);
    if selected {
        ribbon::remember_main(ui, ribbon::CONNECTED, rect);
    }
    read_picked(view, &drawn, acts);
    // The count is the title's: said to the pointer and to a reader.
    let title = Rect::from_min_max(Pos2::new(rect.left() + 26.0, rect.top()), Pos2::new(rect.right(), rect.top() + card::HEADER));
    let said = label.to_owned();
    let count = ui.interact(title, ui.id().with(("trace-item", item.key.as_str())), Sense::hover());
    count.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Label, true, said.clone()));
    count.on_hover_text(format!("{label}\n{}", item.key.as_str()));
    if drawn.response.double_clicked() {
        acts.push(Act::Select(item.key.clone()));
        acts.push(Act::StepIn);
    } else if drawn.response.clicked() {
        acts.push(Act::Select(item.key.clone()));
    }
}

/// A caller or dependency: its card, folded or open as Connected says. The
/// picked one is open in the slot of the relative focus, with the tab that
/// lets go of it and the button that follows it.
fn item_card(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, links: &[Group], item: &crate::trace::Item, acts: &mut Vec<Act>) {
    let t = tokens();
    let frame = view.trace.frame();
    let selected = frame.focus.as_ref() == Some(&item.key);
    let name = view.scene.name(&item.key);
    let calls = if item.calls > 0 { plural(item.calls, "call", "calls") } else { "linked".to_owned() };
    let label = format!("{name} \u{b7} {calls}");
    let fold = if selected { Fold::Open } else { view.trace.options.connected };
    let Some(card) = card_for(view, links, ribbon::CONNECTED, &item.key, fold, false, Some(calls)) else {
        // Its file was not read: its name alone still picks it.
        if ui.selectable_label(selected, label).on_hover_text(item.key.as_str()).clicked() {
            acts.push(Act::Select(item.key.clone()));
        }
        return;
    };
    if !selected {
        connected_card(ui, view, highlighter, &card, item, &label, acts);
        return;
    }
    // The slot of the relative focus: a wash and a dashed outline.
    ui.add_space(6.0);
    let key = if frame.direction == Direction::Callers { "h" } else { "l" };
    let slot = egui::Frame::NONE.fill(css_alpha(t.relative, RELATIVE_WASH_ALPHA)).inner_margin(Margin { left: 4, right: 4, top: 6, bottom: 4 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        let word = format!("Explore {name}");
        let parts = [(icons::TELESCOPE, icon_font(11.0), t.relative_text), (word.as_str(), ui_font(9.5), t.fg1), (key, mono(9.0), t.fg4)];
        if bar_item(ui, &parts, Look::Plain, &word, Sense::click()).on_hover_text(format!("Follow {name}: read it instead (Enter)")).clicked() {
            acts.push(Act::StepIn);
        }
        connected_card(ui, view, highlighter, &card, item, &label, acts);
    });
    let rect = slot.response.rect;
    // A newly picked card is brought into view, once: the column is the
    // reader's to scroll after that.
    let seen = egui::Id::new("trace-picked-seen");
    if ui.data(|data| data.get_temp::<String>(seen)).as_deref() != Some(item.key.as_str()) {
        ui.data_mut(|data| data.insert_temp(seen, item.key.as_str().to_owned()));
        ui.scroll_to_rect_animation(rect.expand2(Vec2::new(0.0, 10.0)), None, egui::style::ScrollAnimation::none());
    }
    card_style::paint_dashed_rect(ui.painter(), rect.shrink(1.0), Stroke::new(2.0_f32, t.relative_ring));
    // The tab on the slot's top edge: what the focus narrows, and its way out.
    let text = format!("filters {}", view.scene.name(view.trace.primary()));
    let galley = ui.painter().layout_no_wrap(text, mono(9.0), t.relative_text);
    let size = Vec2::new(galley.size().x + 26.0, 14.0);
    let tab = Rect::from_min_size(Pos2::new(rect.right() - 8.0 - size.x, rect.top() - 7.0), size);
    let response = ui.interact(tab, ui.id().with(("trace-relative-tab", item.key.as_str())), Sense::click());
    let said = format!("Let go of {name}");
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, said.clone()));
    ui.painter().rect(tab, 2.0, t.bg1, Stroke::new(1.0_f32, t.relative_ring), egui::StrokeKind::Inside);
    ui.painter().galley(Pos2::new(tab.left() + 6.0, tab.center().y - galley.size().y / 2.0), galley, t.relative_text);
    ui.painter().text(Pos2::new(tab.right() - 9.0, tab.center().y), egui::Align2::CENTER_CENTER, icons::CLOSE, icon_font(9.0), if response.hovered() { t.fg1 } else { t.relative_text });
    if response.on_hover_text("Let go of the relative focus (Esc)").clicked() {
        acts.push(Act::ClearFocus);
    }
}

/// Between the columns: the way of the link, and the places where the two
/// meet, one at a time.
fn gutter(ui: &mut egui::Ui, view: &View, height: f32, acts: &mut Vec<Act>) {
    let t = tokens();
    ui.allocate_ui_with_layout(Vec2::new(GUTTER_WIDTH, height), Layout::top_down(egui::Align::Center), |ui| {
        ui.set_width(GUTTER_WIDTH);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add_space(GUTTER_TOP);
        let (arrow, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        ui.painter().text(arrow.center(), egui::Align2::CENTER_CENTER, icons::ARROW_RIGHT, icon_font(16.0), t.fg3);
        if view.trace.perspective().is_none() {
            return;
        }
        if view.sites.is_empty() {
            let (text, said, hint) = if view.loading { ("\u{2026}", "Reading the call sites", "The call sites are still being read") } else { ("\u{2013}", "No call sites", "No call sites") };
            let position = ui.add(egui::Label::new(RichText::new(text).monospace().size(9.0).color(t.fg4)).selectable(false));
            position.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Label, true, said));
            position.on_hover_text(hint);
            return;
        }
        let at = view.trace.frame().call_site.min(view.sites.len() - 1);
        let site = &view.sites[at];
        let count = view.sites.len();
        let title = format!("Call site {} of {count} \u{2014} {} \u{2192} {}", at + 1, site.from.as_str(), site.to.as_str());
        if round_button(ui, icons::CHEVRON_UP, "Previous call site").clicked() {
            acts.push(Act::Site(-1));
        }
        let position = ui.add(egui::Label::new(RichText::new(format!("{}/{count}", at + 1)).monospace().size(9.0).color(t.fg4)).selectable(false));
        position.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("Call site {}/{count}", at + 1)));
        position.on_hover_text(title);
        if round_button(ui, icons::CHEVRON_DOWN, "Next call site").clicked() {
            acts.push(Act::Site(1));
        }
    });
}
