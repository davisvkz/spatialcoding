//! The columns of the tray: the trail already walked, the construct being
//! traced and its members, the callers or dependencies, and the gutter that
//! counts the places where they meet.

use std::ops::RangeInclusive;

use egui::text::{LayoutJob, TextFormat};
use egui::{Layout, RichText, Vec2};

use super::card::{self, Body, Card};
use super::{Act, View, groups, muted, ribbon};
use crate::canvas::scope_palette::scope_palette;
use crate::highlight::syntect_hl::Highlighter;
use crate::model::{Construct, ConstructKey, ConstructKind, Hue};
use crate::trace::{DirGroup, Direction, Fold, Members, totals, visible_members};
use crate::ui::icons;
use crate::ui::tokens::{Callout, tokens, with_alpha};
use crate::ui::widgets;

const TRAIL_WIDTH: f32 = 150.0;
const GUTTER_WIDTH: f32 = 96.0;

pub(super) fn columns(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, acts: &mut Vec<Act>) {
    let height = (ui.available_height() - 6.0).max(60.0);
    let frame = view.trace.frame();
    let callers = groups(view, Direction::Callers);
    let dependencies = groups(view, Direction::Dependencies);
    ribbon::clear(ui);
    ui.data_mut(|data| data.insert_temp(egui::Id::new(super::CONTENT_HEIGHT), 0.0_f32));
    let scrolled = egui::ScrollArea::horizontal().id_salt("trace-columns").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.add_space(6.0);
            for (index, step) in frame.trail.iter().enumerate().take(frame.primary) {
                trail_step(ui, view, index, &step.key, height, acts);
            }
            match frame.direction {
                Direction::Callers => {
                    connected_column(ui, view, highlighter, &callers, height, acts);
                    divider(ui, view, height, acts);
                    gutter(ui, view, height, acts);
                    primary_column(ui, view, highlighter, (&callers, &dependencies), height, acts);
                    divider(ui, view, height, acts);
                }
                Direction::Dependencies => {
                    primary_column(ui, view, highlighter, (&callers, &dependencies), height, acts);
                    divider(ui, view, height, acts);
                    gutter(ui, view, height, acts);
                    connected_column(ui, view, highlighter, &dependencies, height, acts);
                    divider(ui, view, height, acts);
                }
            }
            for (index, step) in frame.trail.iter().enumerate().skip(frame.primary + 1) {
                trail_step(ui, view, index, &step.key, height, acts);
            }
        });
    });
    // The ribbon of the call site, once every card has said where it is: it
    // reaches the traced construct's card from its callers, and the focused
    // dependency's card from the traced one.
    let reached = match frame.direction {
        Direction::Callers => ribbon::PRIMARY_CARD,
        Direction::Dependencies => ribbon::FOCUSED_CARD,
    };
    // The other call sites of the perspective have a faint ribbon each, to
    // the card of the construct they reach when it is listed.
    let current = frame.call_site.min(view.sites.len().saturating_sub(1));
    let card_of = |place: usize| view.sites.get(place).map(|site| site.to.as_str().to_owned());
    ribbon::paint(ui, ui.painter(), scrolled.inner_rect, reached, current, &card_of);
}

/// A column of fixed size that scrolls on its own.
fn fixed(ui: &mut egui::Ui, id: impl std::hash::Hash, width: f32, height: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(width, height), Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(width);
        let shown = egui::ScrollArea::vertical().id_salt(id).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(width - 12.0);
            add(ui);
        });
        // The tallest column is what the tray is fitted to.
        ui.data_mut(|data| {
            let tallest = data.get_temp_mut_or_default::<f32>(egui::Id::new(super::CONTENT_HEIGHT));
            *tallest = tallest.max(shown.content_size.y);
        });
    });
    ui.add_space(6.0);
}

/// The edge of a column, dragged to make both columns wider or narrower.
fn divider(ui: &mut egui::Ui, view: &View, height: f32, acts: &mut Vec<Act>) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(5.0, height), egui::Sense::drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Resize the trace columns"));
    let response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    if response.dragged() && response.drag_delta().x != 0.0 {
        acts.push(Act::ColumnWidth(view.trace.column_width + response.drag_delta().x));
    }
    let strong = response.hovered() || response.dragged();
    let color = if strong { tokens().relative } else { with_alpha(view.theme.text_muted, 50) };
    ui.painter().line_segment([rect.center_top(), rect.center_bottom()], egui::Stroke::new(if strong { 2.0_f32 } else { 1.0_f32 }, color));
}

fn trail_step(ui: &mut egui::Ui, view: &View, index: usize, key: &ConstructKey, height: f32, acts: &mut Vec<Act>) {
    fixed(ui, ("trace-step", index), TRAIL_WIDTH, height, |ui| {
        let name = view.scene.name(key);
        let label = format!("Step {}: {name}", index + 1);
        let response = ui.add(egui::Button::new(RichText::new(format!("{}  {name}", index + 1)).size(12.0)).wrap_mode(egui::TextWrapMode::Truncate));
        let accessible = label.clone();
        response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible.clone()));
        if response.on_hover_text(key.as_str()).clicked() {
            acts.push(Act::StepTo(index));
        }
        if let Some(step) = view.trace.frame().trail.get(index).and_then(|step| step.via) {
            ui.label(RichText::new(format!("a {} of the step before", if step == Direction::Callers { "caller" } else { "dependency" })).size(10.5).color(muted(view)));
        }
    });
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
        .stroke(egui::Stroke::new(1.0_f32, with_alpha(warning, 110)))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(6, 2))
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

/// The card of `key`, or `None` when its file was not read.
fn card_for<'a>(view: &'a View, key: &ConstructKey, fold: Fold, emphasized: bool) -> Option<Card<'a>> {
    let construct = view.scene.construct(key)?;
    let node_id = view.scene.node_of(key)?;
    let (path, content) = source_of(view, node_id)?;
    let lines = construct.lines.start..=construct.lines.end;
    let count = construct.lines.end + 1 - construct.lines.start;
    let current = view.sites.get(view.trace.frame().call_site).filter(|site| site.node == node_id && lines.contains(&site.line));
    let marked = current.map(|site| site.line);
    // The name at a call site, counted from the start of its line; a place
    // known only by its line has no name to box.
    let file = view.scene.file(key);
    let name_of = |site: &crate::trace::CallSite| {
        let line = file?.line_bytes(site.line);
        (site.bytes != line && site.bytes.start >= line.start).then(|| (site.bytes.start - line.start, site.bytes.end - line.start))
    };
    // Read through a picked caller or dependency, the call site is the
    // relative focus's; read from the step before, it is the trail's.
    let look = if view.trace.frame().focus.is_some() { Callout::Relative } else { Callout::Focus };
    let callout = current.and_then(name_of).map(|name| (name, look));
    let sites = view
        .sites
        .iter()
        .enumerate()
        .filter(|(_, site)| site.node == node_id && lines.contains(&site.line))
        .map(|(place, site)| (place, site.line, name_of(site)))
        .collect();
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
        marked,
        callout,
        sites,
        body,
        emphasized,
        hue: construct.hue,
        key: construct.key.as_str(),
    })
}

fn primary_column(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, both: (&[DirGroup], &[DirGroup]), height: f32, acts: &mut Vec<Act>) {
    let trace = view.trace;
    let frame = trace.frame();
    let primary = trace.primary();
    fixed(ui, "trace-primary", view.trace.column_width, height, |ui| {
        breadcrumb(ui, view, primary, acts);
        let name = view.scene.name(primary);
        ui.label(RichText::new(format!("Exploring {name}")).strong().size(13.0));
        if view.scene.is_closed(primary) {
            ui.horizontal(|ui| {
                widgets::chip(ui, "closed", muted(view)).on_hover_text("This file is not on the canvas: it was read from disk");
                if ui.link(format!("Open {name} on the canvas")).clicked() {
                    acts.push(Act::GoTo);
                }
            });
        } else if view.scene.node_of(primary).is_some() && ui.link(format!("go to {name} on the canvas")).clicked() {
            acts.push(Act::GoTo);
        }
        ui.horizontal_wrapped(|ui| {
            for (direction, groups, hint) in [(Direction::Callers, both.0, "h"), (Direction::Dependencies, both.1, "l")] {
                let count = totals(groups).1;
                let text = if view.loading && count == 0 { format!("{} \u{b7} \u{2026}", direction.label()) } else { format!("{} \u{b7} {count}", direction.label()) };
                if ui.selectable_label(frame.direction == direction, text).on_hover_text(format!("Key {hint}")).clicked() {
                    acts.push(Act::Side(direction));
                }
            }
        });

        let members = visible_members(view.scene, frame, &trace.options);
        if members.total > 0 {
            let mut notice = format!("Showing {} of {} members", members.shown.len(), members.total);
            match &members.narrowed_to {
                Some(focus) => notice.push_str(&format!(": those {} touches", view.scene.name(focus))),
                None if trace.options.members == Members::Connected => {
                    notice.push_str(&format!(": the ones with {}", if frame.direction == Direction::Callers { "callers" } else { "dependencies" }));
                }
                None => {}
            }
            // The notice sits in a dashed frame of the relative-focus color.
            widgets::dashed_frame(ui, tokens().relative, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(notice).monospace().size(11.0).color(muted(view)));
                    if members.narrowed_to.is_some()
                        && ui.add(egui::Button::new(RichText::new("Show all members").monospace().size(10.5))).clicked()
                    {
                        acts.push(Act::ClearFocus);
                    }
                });
            });
        }
        ui.add_space(4.0);
        let shown: Vec<ConstructKey> = if members.total == 0 { vec![primary.clone()] } else { members.shown };
        // The card the call site reaches: the construct it calls when its card
        // is listed, the traced one otherwise.
        let landing = view
            .sites
            .get(frame.call_site)
            .map(|site| &site.to)
            .filter(|to| shown.contains(to))
            .unwrap_or(primary)
            .clone();
        for key in &shown {
            let emphasized = key == primary || frame.scope.as_ref().is_some_and(|scope| view.scene.is_within(scope, key));
            match card_for(view, key, trace.options.traced, emphasized) {
                Some(card) => {
                    let response = card::draw(ui, view.theme, highlighter, &card);
                    ribbon::remember_card(ui, key.as_str(), response.rect);
                    if *key == landing {
                        ribbon::remember(ui, ribbon::PRIMARY_CARD, response.rect);
                    }
                }
                None => {
                    ui.label(RichText::new(view.scene.name(key)).color(muted(view)));
                }
            }
            ui.add_space(4.0);
        }
    });
}

/// The chain of constructs that hold the traced one; each can be read instead.
fn breadcrumb(ui: &mut egui::Ui, view: &View, primary: &ConstructKey, acts: &mut Vec<Act>) {
    let mut chain = vec![primary.clone()];
    let mut at = primary.clone();
    while let Some(parent) = view.scene.parent_of(&at) {
        if parent.as_str() == ConstructKey::ROOT {
            break;
        }
        chain.push(parent.clone());
        at = parent;
    }
    chain.reverse();
    // The chain is a band of the directory colors, in mono, as in the design.
    let directory = scope_palette(Hue::Directory);
    egui::Frame::NONE.fill(directory.well).corner_radius(4.0).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let last = chain.len() - 1;
            for (index, key) in chain.iter().enumerate() {
                let name = view.scene.name(key);
                if index == last {
                    ui.label(RichText::new(name).monospace().size(11.0).color(directory.text));
                    continue;
                }
                let response = ui.add(egui::Button::new(RichText::new(&name).monospace().size(11.0).color(muted(view))).frame(false));
                let accessible = format!("Widen to {name}");
                response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible.clone()));
                if response.on_hover_text(format!("Read {} instead", key.as_str())).clicked() {
                    acts.push(Act::Widen(key.clone()));
                }
                ui.label(RichText::new("\u{203a}").size(11.0).color(muted(view)));
            }
        });
    });
}

/// A caption in spaced mono, painted: it is not a widget, so the label of
/// the same words on the tabs stays the only one in the accessibility tree.
fn caption(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        TextFormat { font_id: egui::FontId::monospace(10.5), color, extra_letter_spacing: 1.2, ..Default::default() },
    );
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), galley.size().y + 6.0), egui::Sense::hover());
    ui.painter().galley(egui::pos2(rect.left() + 2.0, rect.top() + 2.0), galley, color);
}

/// Placeholder bars for what is still being read: the shape of the answer,
/// without a number that could be wrong.
fn skeleton(ui: &mut egui::Ui) {
    let fill = tokens().bg4;
    for width in [0.7, 0.5, 0.62] {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width() * width, 10.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 5.0, fill);
        ui.add_space(4.0);
    }
}

fn connected_column(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, groups: &[DirGroup], height: f32, acts: &mut Vec<Act>) {
    let frame = view.trace.frame();
    let callers = frame.direction == Direction::Callers;
    fixed(ui, "trace-connected", view.trace.column_width, height, |ui| {
        let (calls, items) = totals(groups);
        let side = if callers { "CALLERS" } else { "DEPENDENCIES" };
        // Never "0" while the answers are still coming.
        caption(ui, &if view.loading && groups.is_empty() { format!("{side} \u{b7} \u{2026}") } else { format!("{side} \u{b7} {items}") }, muted(view));
        if groups.is_empty() {
            if view.loading {
                skeleton(ui);
                ui.label(RichText::new("Loading\u{2026}").color(muted(view)));
            } else {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format!("No {} {}", if callers { "callers" } else { "dependencies" }, where_read(view))).color(muted(view)));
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
        ui.label(RichText::new(summary).strong().size(12.0));
        ui.label(RichText::new(where_read(view)).size(10.5).color(muted(view)));
        if view.loading {
            // A partial answer: what is listed is real, and there may be more.
            notice(ui, "Loading\u{2026} more may come");
        }
        for text in [imports_only(view), view.scene.left_out()].into_iter().flatten() {
            notice(ui, &text);
        }
        ui.add_space(4.0);
        // A tree: directory, file, construct. A directory or a file folds.
        let directory = scope_palette(Hue::Directory);
        for dir in groups {
            let text = RichText::new(format!("{} \u{b7} {}", dir.dir, plural(dir.calls, "call", "calls"))).monospace().size(11.0).color(directory.text);
            if !tree_row(ui, view, ("trace-dir", &dir.dir), 0.0, icons::FOLDER, &dir.dir, text) {
                continue;
            }
            for file in &dir.files {
                let name = file.file.rsplit('/').next().unwrap_or(&file.file);
                let text = RichText::new(format!("{name} \u{b7} {}", plural(file.calls, "call", "calls"))).size(11.5).color(view.theme.text_secondary);
                if !tree_row(ui, view, ("trace-file", &file.file), TREE_INDENT, icons::FILE, name, text) {
                    continue;
                }
                let top = ui.cursor().top();
                for item in &file.items {
                    item_row(ui, view, highlighter, item, acts);
                }
                // The line that ties the constructs to their file.
                let x = ui.min_rect().left() + TREE_INDENT + 7.0;
                ui.painter().line_segment(
                    [egui::pos2(x, top), egui::pos2(x, ui.cursor().top() - 2.0)],
                    egui::Stroke::new(1.0_f32, with_alpha(view.theme.text_muted, 70)),
                );
            }
        }
    });
}

/// How far each level of the tree is from the one above it.
const TREE_INDENT: f32 = 14.0;

/// A row of the tree that folds: a chevron, an icon and `text`. Returns
/// whether what is under it is shown. The fold lasts while the app runs.
fn tree_row(ui: &mut egui::Ui, view: &View, id: impl std::hash::Hash, indent: f32, icon: &str, name: &str, text: RichText) -> bool {
    let id = egui::Id::new(id);
    let folded = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.add_space(indent);
        let glyph = if folded { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN };
        let chevron = ui.add(egui::Button::new(icons::icon(glyph, 10.0).color(muted(view))).frame(false).min_size(Vec2::new(14.0, 14.0)));
        let label = format!("{} {name}", if folded { "Unfold" } else { "Fold" });
        chevron.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone()));
        if chevron.clicked() {
            ui.data_mut(|data| data.insert_temp(id, !folded));
        }
        ui.label(icons::icon(icon, 11.0).color(muted(view)));
        ui.label(text);
    });
    !folded
}

fn item_row(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, item: &crate::trace::Item, acts: &mut Vec<Act>) {
    let selected = view.trace.frame().focus.as_ref() == Some(&item.key);
    let kind = view.scene.construct(&item.key).map_or(ConstructKind::Function, |c| c.kind);
    let name = view.scene.name(&item.key);
    let closed = view.scene.is_closed(&item.key);
    let text = if item.calls > 0 { format!("{name} \u{b7} {}", plural(item.calls, "call", "calls")) } else { format!("{name} \u{b7} linked") };
    let response = ui
        .horizontal(|ui| {
            ui.add_space(TREE_INDENT * 2.0 + 6.0);
            // The icon is in the color of the construct's kind, as its card.
            let color = view.scene.construct(&item.key).and_then(|c| c.hue).map_or(muted(view), |hue| scope_palette(hue).color);
            ui.label(icons::icon(icons::construct_icon(kind).unwrap_or(icons::FILE), 12.0).color(color));
            let response = ui.selectable_label(selected, text).on_hover_text(item.key.as_str());
            if closed {
                widgets::chip(ui, "closed", muted(view)).on_hover_text("This file is not on the canvas: it was read from disk");
            }
            response
        })
        .inner;
    if response.double_clicked() {
        acts.push(Act::Select(item.key.clone()));
        acts.push(Act::StepIn);
    } else if response.clicked() {
        acts.push(Act::Select(item.key.clone()));
    }
    if selected && let Some(card) = card_for(view, &item.key, view.trace.options.connected, false) {
        ui.add_space(2.0);
        let response = ui
            .horizontal(|ui| {
                ui.add_space(TREE_INDENT * 2.0 + 6.0);
                card::draw(ui, view.theme, highlighter, &card)
            })
            .inner;
        ribbon::remember(ui, ribbon::FOCUSED_CARD, response.rect);
        if closed {
            ui.horizontal(|ui| {
                ui.add_space(TREE_INDENT * 2.0 + 6.0);
                if ui.link(format!("Open {name} on the canvas")).clicked() {
                    acts.push(Act::Open(item.key.clone()));
                }
            });
        }
        ui.add_space(4.0);
    }
}

/// Between the columns: where the two meet, one place at a time.
fn gutter(ui: &mut egui::Ui, view: &View, height: f32, acts: &mut Vec<Act>) {
    fixed(ui, "trace-gutter", GUTTER_WIDTH, height, |ui| {
        if view.trace.perspective().is_none() {
            return;
        }
        ui.add_space(24.0);
        if view.sites.is_empty() {
            if view.loading {
                ui.label(RichText::new("Loading\u{2026}").size(11.0).color(muted(view)));
            } else {
                widgets::chip(ui, "No call sites", muted(view));
            }
            return;
        }
        let at = view.trace.frame().call_site.min(view.sites.len() - 1);
        let site = &view.sites[at];
        let title = format!("Call site {} of {} \u{2014} {} \u{2192} {}", at + 1, view.sites.len(), view.scene.name(&site.from), view.scene.name(&site.to));
        ui.vertical_centered(|ui| {
            if icons::tool_icon_button(ui, icons::CHEVRON_UP, "Previous call site").clicked() {
                acts.push(Act::Site(-1));
            }
            widgets::kbd(ui, &format!("Call site {}/{}", at + 1, view.sites.len()), view.theme.text_primary).on_hover_text(title);
            if icons::tool_icon_button(ui, icons::CHEVRON_DOWN, "Next call site").clicked() {
                acts.push(Act::Site(1));
            }
        });
    });
}
