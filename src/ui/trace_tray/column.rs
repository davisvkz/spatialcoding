//! The columns of the tray: the trail already walked, the construct being
//! traced and its members, the callers or dependencies, and the gutter that
//! counts the places where they meet.

use std::ops::RangeInclusive;

use egui::{Layout, RichText, Vec2};

use super::card::{self, Body, Card};
use super::{Act, View, groups, muted};
use crate::highlight::syntect_hl::Highlighter;
use crate::model::{Construct, ConstructKey, ConstructKind};
use crate::trace::{DirGroup, Direction, Fold, Members, totals, visible_members};
use crate::ui::icons;

const COLUMN_WIDTH: f32 = 340.0;
const TRAIL_WIDTH: f32 = 150.0;
const GUTTER_WIDTH: f32 = 96.0;

pub(super) fn columns(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, acts: &mut Vec<Act>) {
    let height = (ui.available_height() - 6.0).max(60.0);
    let frame = view.trace.frame();
    let callers = groups(view, Direction::Callers);
    let dependencies = groups(view, Direction::Dependencies);
    egui::ScrollArea::horizontal().id_salt("trace-columns").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.add_space(6.0);
            for (index, step) in frame.trail.iter().enumerate().take(frame.primary) {
                trail_step(ui, view, index, &step.key, height, acts);
            }
            match frame.direction {
                Direction::Callers => {
                    connected_column(ui, view, highlighter, &callers, height, acts);
                    gutter(ui, view, height, acts);
                    primary_column(ui, view, highlighter, (&callers, &dependencies), height, acts);
                }
                Direction::Dependencies => {
                    primary_column(ui, view, highlighter, (&callers, &dependencies), height, acts);
                    gutter(ui, view, height, acts);
                    connected_column(ui, view, highlighter, &dependencies, height, acts);
                }
            }
            for (index, step) in frame.trail.iter().enumerate().skip(frame.primary + 1) {
                trail_step(ui, view, index, &step.key, height, acts);
            }
        });
    });
}

/// A column of fixed size that scrolls on its own.
fn fixed(ui: &mut egui::Ui, id: impl std::hash::Hash, width: f32, height: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(width, height), Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(width);
        egui::ScrollArea::vertical().id_salt(id).max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(width - 12.0);
            add(ui);
        });
    });
    ui.add_space(6.0);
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

/// The card of `key`, or `None` when its file is not open.
fn card_for<'a>(view: &'a View, key: &ConstructKey, fold: Fold, emphasized: bool) -> Option<Card<'a>> {
    let construct = view.scene.construct(key)?;
    let node_id = view.scene.node_of(key)?;
    let node = view.state.node_store.get_file(node_id)?;
    let lines = construct.lines.start..=construct.lines.end;
    let count = construct.lines.end + 1 - construct.lines.start;
    let marked = view
        .sites
        .get(view.trace.frame().call_site)
        .filter(|site| site.node == node_id && lines.contains(&site.line))
        .map(|site| site.line);
    let body = if fold == Fold::Folded || construct.kind == ConstructKind::File {
        Body::Folded
    } else {
        Body::for_signatures(view.trace.options.signatures, count)
    };
    Some(Card {
        name: view.scene.name(key),
        kind: construct.kind,
        access: construct.access,
        path: &node.path,
        content: &node.content,
        signature: signature_of(view, construct),
        lines,
        marked,
        body,
        emphasized,
    })
}

fn primary_column(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, both: (&[DirGroup], &[DirGroup]), height: f32, acts: &mut Vec<Act>) {
    let trace = view.trace;
    let frame = trace.frame();
    let primary = trace.primary();
    fixed(ui, "trace-primary", COLUMN_WIDTH, height, |ui| {
        breadcrumb(ui, view, primary, acts);
        let name = view.scene.name(primary);
        ui.label(RichText::new(format!("Exploring {name}")).strong().size(13.0));
        if view.scene.node_of(primary).is_some() && ui.link(format!("go to {name} on the canvas")).clicked() {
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
            ui.label(RichText::new(notice).size(11.5).color(muted(view)));
            if members.narrowed_to.is_some() && ui.button("Show all members").clicked() {
                acts.push(Act::ClearFocus);
            }
        }
        ui.add_space(4.0);
        let shown: Vec<ConstructKey> = if members.total == 0 { vec![primary.clone()] } else { members.shown };
        for key in &shown {
            let emphasized = key == primary || frame.scope.as_ref().is_some_and(|scope| view.scene.relations().is_within(scope, key));
            match card_for(view, key, trace.options.traced, emphasized) {
                Some(card) => {
                    card::draw(ui, view.theme, highlighter, &card);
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
    while let Some(parent) = view.scene.relations().parent_of(&at) {
        if parent.as_str() == ConstructKey::ROOT {
            break;
        }
        chain.push(parent.clone());
        at = parent;
    }
    chain.reverse();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let last = chain.len() - 1;
        for (index, key) in chain.iter().enumerate() {
            let name = view.scene.name(key);
            if index == last {
                ui.label(RichText::new(name).size(11.0).color(view.theme.text_secondary));
                continue;
            }
            let response = ui.add(egui::Button::new(RichText::new(&name).size(11.0).color(muted(view))).frame(false));
            let accessible = format!("Widen to {name}");
            response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible.clone()));
            if response.on_hover_text(format!("Read {} instead", key.as_str())).clicked() {
                acts.push(Act::Widen(key.clone()));
            }
            ui.label(RichText::new("\u{203a}").size(11.0).color(muted(view)));
        }
    });
}

fn connected_column(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, groups: &[DirGroup], height: f32, acts: &mut Vec<Act>) {
    let frame = view.trace.frame();
    let callers = frame.direction == Direction::Callers;
    fixed(ui, "trace-connected", COLUMN_WIDTH, height, |ui| {
        let (calls, items) = totals(groups);
        if groups.is_empty() {
            // Never "0" while the answers are still coming.
            let text = if view.loading {
                "Loading\u{2026}".to_owned()
            } else {
                format!("No {} in the {} open files", if callers { "callers" } else { "dependencies" }, view.scene.file_count())
            };
            ui.label(RichText::new(text).color(muted(view)));
            return;
        }
        let summary = if callers {
            format!("{} from {}", plural(calls, "call", "calls"), plural(items, "caller", "callers"))
        } else {
            format!("{} to {}", plural(calls, "call", "calls"), plural(items, "dependency", "dependencies"))
        };
        ui.label(RichText::new(summary).strong().size(12.0));
        ui.label(RichText::new(format!("in the {} open files", view.scene.file_count())).size(10.5).color(muted(view)));
        if view.loading {
            ui.label(RichText::new("Loading\u{2026} more may come").size(10.5).color(muted(view)));
        }
        ui.add_space(4.0);
        for dir in groups {
            ui.label(RichText::new(format!("{} \u{b7} {}", dir.dir, plural(dir.calls, "call", "calls"))).size(11.0).color(muted(view)));
            for file in &dir.files {
                let name = file.file.rsplit('/').next().unwrap_or(&file.file);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.label(icons::icon(icons::FILE, 11.0).color(muted(view)));
                    ui.label(RichText::new(format!("{name} \u{b7} {}", plural(file.calls, "call", "calls"))).size(11.5).color(view.theme.text_secondary));
                });
                for item in &file.items {
                    item_row(ui, view, highlighter, item, acts);
                }
            }
        }
    });
}

fn item_row(ui: &mut egui::Ui, view: &View, highlighter: &mut Highlighter, item: &crate::trace::Item, acts: &mut Vec<Act>) {
    let selected = view.trace.frame().focus.as_ref() == Some(&item.key);
    let kind = view.scene.construct(&item.key).map_or(ConstructKind::Function, |c| c.kind);
    let name = view.scene.name(&item.key);
    let text = if item.calls > 0 { format!("{name} \u{b7} {}", plural(item.calls, "call", "calls")) } else { format!("{name} \u{b7} linked") };
    let response = ui
        .horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(icons::icon(icons::construct_icon(kind).unwrap_or(icons::FILE), 12.0).color(muted(view)));
            ui.selectable_label(selected, text).on_hover_text(item.key.as_str())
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
        card::draw(ui, view.theme, highlighter, &card);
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
            let text = if view.loading { "Loading\u{2026}" } else { "No call sites" };
            ui.label(RichText::new(text).size(11.0).color(muted(view)));
            return;
        }
        let at = view.trace.frame().call_site.min(view.sites.len() - 1);
        let site = &view.sites[at];
        let title = format!("Call site {} of {} \u{2014} {} \u{2192} {}", at + 1, view.sites.len(), view.scene.name(&site.from), view.scene.name(&site.to));
        ui.vertical_centered(|ui| {
            if icons::tool_icon_button(ui, icons::CHEVRON_UP, "Previous call site").clicked() {
                acts.push(Act::Site(-1));
            }
            ui.label(RichText::new(format!("Call site {}/{}", at + 1, view.sites.len())).size(11.0)).on_hover_text(title);
            if icons::tool_icon_button(ui, icons::CHEVRON_DOWN, "Next call site").clicked() {
                acts.push(Act::Site(1));
            }
        });
    });
}
