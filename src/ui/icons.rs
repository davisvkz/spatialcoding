//! Lucide icon font and codepoints.
//!
//! The TTF under `assets/fonts/lucide.ttf` is registered as a dedicated
//! `FontFamily::Name("lucide")` so icon glyphs render independently of the UI
//! text font. Call [`install`] once at startup, from `SpatialCodingApp::new`.
//!
//! Icon constants are PUA codepoints from `lucide-static`'s `info.json`; look
//! an icon up by name there if you need a new one.

use egui::{Color32, FontData, FontDefinitions, FontFamily, WidgetInfo, WidgetType};

use crate::ui::theme::Theme;

const LUCIDE_TTF: &[u8] = include_bytes!("../../assets/fonts/lucide.ttf");
const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.otf");
const INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.otf");
const JETBRAINS_MONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");

/// Family of the medium-weight UI font used by panel titles and CTAs.
pub const MEDIUM_FAMILY: &str = "inter-medium";

/// Family the icon glyphs are registered under. Pass this to `RichText::new`
/// via `.family()` when drawing one.
pub const ICON_FAMILY: &str = "lucide";

/// Register the Lucide icon font with egui.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("lucide".to_owned(), FontData::from_static(LUCIDE_TTF).into());
    fonts
        .font_data
        .insert("inter".to_owned(), FontData::from_static(INTER_REGULAR).into());
    fonts
        .font_data
        .insert("inter-medium".to_owned(), FontData::from_static(INTER_MEDIUM).into());
    fonts.font_data.insert(
        "jetbrains-mono".to_owned(),
        FontData::from_static(JETBRAINS_MONO).into(),
    );
    fonts
        .families
        .insert(FontFamily::Name(ICON_FAMILY.into()), vec!["lucide".into()]);
    // The Classic canvas keeps egui's own monospace for its code, as the
    // reference's `monospace` does: the list as egui ships it, under a name.
    let builtin_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    fonts.families.insert(
        FontFamily::Name(crate::canvas::look::CLASSIC_CODE_FAMILY.into()),
        builtin_mono,
    );
    // JetBrains Mono (OFL) is the code face of the design; egui's built-in
    // monospace stays behind it for glyphs it lacks.
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "jetbrains-mono".into());
    // Inter leads the Proportional stack (v2's UI font); egui's default fonts
    // stay behind it for glyphs Inter lacks. Lucide is appended as a fallback
    // so an icon char embedded in a normal label renders instead of a tofu.
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "inter".into());
    proportional.push("lucide".into());
    fonts.families.insert(
        FontFamily::Name(MEDIUM_FAMILY.into()),
        vec!["inter-medium".into(), "inter".into(), "lucide".into()],
    );
    ctx.set_fonts(fonts);
}

/// Build a [`RichText`] in the icon font at the given size.
pub fn icon(ch: &str, size: f32) -> egui::RichText {
    egui::RichText::new(ch)
        .family(FontFamily::Name(ICON_FAMILY.into()))
        .size(size)
}

/// A square rail icon button whose accessible name is `label` (so
/// `get_by_label(label)` still works in e2e tests) while visually showing only
/// the icon glyph: a muted glyph that lights up on hover, with a subtle fill
/// when `selected`, as v2's rails.
pub fn rail_icon_button(ui: &mut egui::Ui, ch: &str, label: &str, selected: bool) -> egui::Response {
    let theme = Theme::dark();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            Some(theme.control_active)
        } else if response.hovered() {
            Some(theme.control_bg)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect.shrink(1.0), 8.0, fill);
        }
        let color = if selected || response.hovered() { theme.text_primary } else { theme.rail_icon };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            ch,
            egui::FontId::new(18.0, FontFamily::Name(ICON_FAMILY.into())),
            color,
        );
    }
    let ak_label = label.to_owned();
    response.widget_info(move || {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, ak_label.clone())
    });
    response.on_hover_text(label.to_owned())
}

/// A 24x24 pill button of the top bar (tools, clear). `active` fills it with
/// the tool color; use `add_enabled_ui` to disable it. Accessible name `label`.
pub fn toolbar_icon_button(ui: &mut egui::Ui, ch: &str, label: &str, active: bool) -> egui::Response {
    let theme = Theme::dark();
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let (fill, stroke) = if active {
            (theme.control_active, theme.control_border)
        } else {
            (theme.control_bg.gamma_multiply(0.8), theme.control_border.gamma_multiply(0.7))
        };
        let fill = if response.hovered() && enabled && !active { fill.lerp_to_gamma(Color32::WHITE, 0.06) } else { fill };
        ui.painter().rect(rect, 8.0, fill, egui::Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside);
        let color = match (enabled, active) {
            (false, _) => theme.text_muted.gamma_multiply(0.6),
            (true, true) => Color32::from_rgb(0xf4, 0xf4, 0xf5),
            (true, false) => theme.text_secondary,
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            ch,
            egui::FontId::new(13.0, FontFamily::Name(ICON_FAMILY.into())),
            color,
        );
    }
    let ak_label = label.to_owned();
    response.widget_info(move || WidgetInfo::labeled(WidgetType::Button, enabled, ak_label.clone()));
    response.on_hover_text(label.to_owned())
}

/// Small frameless icon button (header kebab/play/close, action grids).
pub fn tool_icon_button(ui: &mut egui::Ui, ch: &str, label: &str) -> egui::Response {
    let response = ui.add_sized(
        egui::vec2(24.0, 24.0),
        egui::Button::new(icon(ch, 14.0)).frame(false),
    );
    let ak_label = label.to_owned();
    response.widget_info(move || WidgetInfo::labeled(WidgetType::Button, true, ak_label.clone()));
    response.on_hover_text(label.to_owned())
}

// -- Lucide PUA codepoints (from lucide-static@latest/font/info.json) --------

// Left rail
pub const FOLDER_TREE: &str = "\u{e33c}";
pub const GIT_BRANCH: &str = "\u{e0e2}";
pub const SEARCH: &str = "\u{e151}";
pub const SERVER: &str = "\u{e153}";
pub const PLUG: &str = "\u{e37f}";

// Left rail footer
pub const BUG: &str = "\u{e20c}";
pub const HELP: &str = "\u{e082}";
pub const SETTINGS: &str = "\u{e154}";
pub const USER: &str = "\u{e461}";

// Right rail
pub const LAYOUT: &str = "\u{e275}";
pub const SYMBOLS: &str = "\u{e408}";
pub const EDGES: &str = "\u{e38b}";
pub const FOLDERS: &str = "\u{e0d7}";
pub const FILE_NODES: &str = "\u{e0c0}";
pub const CST_TREE: &str = "\u{e58a}";
pub const AGENT_NOTES: &str = "\u{e116}";
pub const PERF_GAUGE: &str = "\u{e1bf}";

// Top bar
pub const POINTER: &str = "\u{e1c3}";
pub const HAND: &str = "\u{e1d7}";

// Header actions
pub const KEBAB: &str = "\u{e0b7}";
pub const PLAY: &str = "\u{e13c}";
pub const CLOSE: &str = "\u{e1b2}";
pub const CHEVRON_LEFT: &str = "\u{e06e}";
pub const CHEVRON_RIGHT: &str = "\u{e06f}";
pub const CHEVRON_UP: &str = "\u{e070}";
pub const CHEVRON_DOWN: &str = "\u{e06d}";
pub const INFO: &str = "\u{e0f9}";
pub const ROTATE_CCW: &str = "\u{e148}";
pub const PAUSE: &str = "\u{e12e}";

// Panel bodies
pub const COPY: &str = "\u{e09e}";
pub const TRASH: &str = "\u{e18e}";
pub const REFRESH: &str = "\u{e144}";
pub const MAXIMIZE: &str = "\u{e112}";
// The trace tray
pub const MAXIMIZE_2: &str = "\u{e113}";
pub const MINIMIZE: &str = "\u{e11b}";
pub const MINUS: &str = "\u{e11c}";
pub const UNDO: &str = "\u{e2a1}";
pub const REDO: &str = "\u{e2a0}";
pub const TELESCOPE: &str = "\u{e5c5}";
pub const ARROW_UP: &str = "\u{e04a}";
pub const ARROW_RIGHT: &str = "\u{e049}";
pub const FILE_TEXT: &str = "\u{e0cc}";
pub const CHEVRONS_UP_DOWN: &str = "\u{e211}";
pub const FOLDER: &str = "\u{e0d7}";
pub const FILE: &str = "\u{e0c0}";
pub const TERMINAL: &str = "\u{e181}";
pub const CIRCLE_DOT: &str = "\u{e345}";

// File nodes actions
pub const FILES: &str = "\u{e0cf}";
pub const FILE_DIFF: &str = "\u{e317}";
pub const FILE_MINUS: &str = "\u{e0c6}";
pub const ARROW_LEFT_TO_LINE: &str = "\u{e457}";
pub const ARROW_RIGHT_TO_LINE: &str = "\u{e459}";
pub const SCAN: &str = "\u{e257}";
pub const CHECK_SQUARE: &str = "\u{e16a}";
pub const SQUARE: &str = "\u{e167}";
pub const LAYERS: &str = "\u{e529}";

// Folders actions
pub const CHEVRONS_UP: &str = "\u{e074}";
pub const CHEVRONS_DOWN: &str = "\u{e071}";
pub const FOLDER_CLOSED: &str = "\u{e330}";
pub const FOLDER_OPEN: &str = "\u{e247}";
pub const FOLDER_UP: &str = "\u{e33d}";
pub const FOLDER_DOWN: &str = "\u{e332}";
pub const FOLDER_X: &str = "\u{e33e}";
pub const FOLDER_INPUT: &str = "\u{e334}";
pub const SLASH: &str = "\u{e51d}";

// Constructs (the semantic canvas)
pub const KIND_FUNCTION: &str = "\u{e22d}";
pub const KIND_METHOD: &str = "\u{e36a}";
/// `hammer`: a function or method that builds its type.
pub const KIND_CONSTRUCTOR: &str = "\u{e0ec}";
pub const KIND_STRUCT: &str = "\u{e061}";
pub const KIND_IMPL: &str = "\u{e4a2}";
pub const KIND_TRAIT_IMPL: &str = "\u{e380}";
pub const KIND_TRAIT: &str = "\u{e29c}";
pub const KIND_ENUM: &str = "\u{e453}";
pub const KIND_VARIANT: &str = "\u{e0ef}";
pub const KIND_FIELD: &str = "\u{e16e}";
pub const KIND_MODULE: &str = "\u{e2d0}";
pub const KIND_TYPE: &str = "\u{e198}";
pub const FOCUS: &str = "\u{e29e}";
pub const MESSAGE_SQUARE_PLUS: &str = "\u{e40c}";

/// The glyph for a kind of construct; `None` for the rows that have none
/// (`use`, `const`, headers).
pub fn construct_icon(kind: crate::model::ConstructKind) -> Option<&'static str> {
    use crate::model::ConstructKind as K;
    Some(match kind {
        K::Function => KIND_FUNCTION,
        K::Method => KIND_METHOD,
        K::Struct | K::Union | K::Class | K::Interface => KIND_STRUCT,
        K::Impl => KIND_IMPL,
        K::TraitImpl => KIND_TRAIT_IMPL,
        K::Trait => KIND_TRAIT,
        K::Enum => KIND_ENUM,
        K::Variant => KIND_VARIANT,
        K::Field => KIND_FIELD,
        K::Module => KIND_MODULE,
        K::TypeAlias | K::AssociatedType => KIND_TYPE,
        K::Directory => FOLDER,
        K::File => FILE,
        K::Import | K::Const | K::Static | K::Macro | K::InnerAttribute | K::Header | K::Footer => {
            return None;
        }
    })
}
