//! File scope hierarchy and its two projections: a tiled map and source rows.

use std::collections::HashMap;
use std::path::Path;

use egui::{Color32, Pos2, Rect};
use tree_sitter::Node;

use crate::analysis::cst::parse_tree;
use crate::analysis::scopes::{
    self, BlockKind, MAX_BLOCKS, MAX_DEPTH, callable_initializer, declaration, is_body, name_node,
    statement_label,
};
use crate::analysis::dependencies::LineSpan;
use crate::edges::edge_store::NameSpan;
use crate::model::{Access, Construct, ConstructKind};
use crate::ui::icons;

use super::card_style;
use super::scope_palette::{ScopePalette, scope_palette};
use crate::ui::tokens::{LevelGeometry, tokens};
use crate::nodes::file_node::FileNode;
use crate::nodes::selection::SelectedSymbol;

/// How the canvas presents the code. `Classic` is the plain canvas; the other
/// four are the semantic detail levels. The level is chosen on its own (the
/// toolbar, `G` and `Shift+G`, the command) and does not follow the camera
/// zoom: zooming changes how big things are, not what is drawn.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CanvasMode {
    #[default]
    Classic,
    Architecture,
    Package,
    Module,
    Code,
}

impl CanvasMode {
    const PACKAGE_MIN: f32 = 0.10;
    const MODULE_MIN: f32 = 0.28;
    const CODE_MIN: f32 = 0.75;

    pub const LEVELS: [(Self, &str); 4] = [
        (Self::Architecture, "Architecture"),
        (Self::Package, "Package"),
        (Self::Module, "Module"),
        (Self::Code, "Code"),
    ];

    pub fn is_overview(self) -> bool {
        matches!(self, Self::Architecture | Self::Package)
    }

    /// The level whose preset zoom is nearest to `zoom`: where to start when
    /// the semantic levels are turned on, so nothing jumps. Never `Classic`.
    pub fn for_zoom(zoom: f32) -> Self {
        if zoom >= Self::CODE_MIN {
            Self::Code
        } else if zoom >= Self::MODULE_MIN {
            Self::Module
        } else if zoom >= Self::PACKAGE_MIN {
            Self::Package
        } else {
            Self::Architecture
        }
    }

    /// The zoom a level is shown at when it is chosen.
    pub fn preset_zoom(self) -> Option<f32> {
        Some(match self {
            Self::Classic => return None,
            Self::Architecture => 0.08,
            Self::Package => 0.20,
            Self::Module => 0.65,
            Self::Code => crate::nodes::lod::MAX_ZOOM,
        })
    }

    /// The next level with more detail; `None` at `Code` and at `Classic`.
    pub fn more_detail(self) -> Option<Self> {
        match self {
            Self::Architecture => Some(Self::Package),
            Self::Package => Some(Self::Module),
            Self::Module => Some(Self::Code),
            _ => None,
        }
    }

    /// The next level with less detail; `None` at `Architecture` and at `Classic`.
    pub fn less_detail(self) -> Option<Self> {
        match self {
            Self::Package => Some(Self::Architecture),
            Self::Module => Some(Self::Package),
            Self::Code => Some(Self::Module),
            _ => None,
        }
    }

    /// The name a command or a query uses for the level.
    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Architecture => "architecture",
            Self::Package => "package",
            Self::Module => "module",
            Self::Code => "code",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Classic, Self::Architecture, Self::Package, Self::Module, Self::Code]
            .into_iter()
            .find(|level| level.name().eq_ignore_ascii_case(name))
    }
}

fn block_color(kind: BlockKind) -> Color32 {
    let (r, g, b) = match kind {
        BlockKind::Type => (206, 168, 93),
        BlockKind::Callable => (113, 160, 231),
        BlockKind::Value => (185, 141, 219),
        BlockKind::Statement => (104, 178, 171),
    };
    Color32::from_rgb(r, g, b)
}

struct Block {
    kind: BlockKind,
    label: &'static str,
    name: String,
    name_span: Option<NameSpan>,
    start: usize,
    end: usize,
    depth: usize,
}

impl Block {
    fn new(
        node: Node<'_>,
        source: &str,
        depth: usize,
        kind: BlockKind,
        label: &'static str,
    ) -> Self {
        let name = name_node(node);
        let name_span = name.and_then(|n| {
            let (start, end) = (n.start_position(), n.end_position());
            (start.row == end.row && start.column < end.column).then_some(NameSpan {
                line: start.row,
                start_byte: start.column,
                end_byte: end.column,
            })
        });
        let name = name
            .and_then(|n| n.utf8_text(source.as_bytes()).ok())
            .map(|text| {
                text.lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(72)
                    .collect()
            })
            .unwrap_or_default();
        let end = node.end_position();
        let start = node.start_position().row;
        Self {
            kind,
            label,
            name,
            name_span,
            start,
            depth,
            end: if end.column == 0 {
                end.row.saturating_sub(1).max(start)
            } else {
                end.row
            },
        }
    }

    fn title(&self) -> String {
        if self.name.is_empty() {
            self.label.to_owned()
        } else {
            format!("{}  ·  {}", self.name, self.label)
        }
    }
}

struct FileBlocks(Vec<Block>);

/// The Module map has its own placement, but lives inside the same file box.
/// Rects are normalized so changing zoom or moving a file cannot stale them.
struct Tiles(Vec<Rect>, f32);

fn scope_children(blocks: &[Block], code_lines: usize) -> Vec<Vec<usize>> {
    let mut children = vec![Vec::new(); blocks.len() + 1];
    let root = blocks.len();
    let mut parents = vec![root];
    for (index, block) in blocks.iter().enumerate() {
        // Hidden long-file rows do not produce clickable cards.
        if block.start >= code_lines {
            break;
        }
        parents.truncate(block.depth + 1);
        children[*parents.last().unwrap_or(&root)].push(index);
        parents.push(index);
    }
    children
}

impl Tiles {
    fn new(blocks: &[Block], code_lines: usize) -> Self {
        let children = scope_children(blocks, code_lines);
        let root = blocks.len();
        let mut tiles = vec![Rect::NOTHING; blocks.len()];
        let mut heights = vec![1.0_f32; children.len()];
        for index in (0..blocks.len()).rev().chain([root]) {
            heights[index] = children[index]
                .chunks(2)
                .map(|row| row.iter().map(|&i| heights[i]).fold(0.0, f32::max) + 0.30)
                .sum::<f32>()
                + 1.25;
        }
        arrange_tiles(
            root,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, heights[root])),
            &children,
            &heights,
            &mut tiles,
        );
        for tile in tiles.iter_mut().filter(|rect| rect.is_positive()) {
            tile.min.y /= heights[root];
            tile.max.y /= heights[root];
        }
        Self(tiles, heights[root])
    }
}

/// Horizontal coordinates are fractions of the file width; vertical
/// coordinates count source-height rows (but two columns may share a row).
struct CodeLayout {
    cards: Vec<Rect>,
    rows: Vec<Rect>,
}

const MIN_CODE_COLUMN: f32 = 240.0;

struct CodePacking<'a> {
    blocks: &'a [Block],
    children: Vec<Vec<usize>>,
    blank: Vec<bool>,
    widths: Vec<f32>,
    file_width: f32,
}

impl CodeLayout {
    fn new(blocks: &[Block], node: &FileNode, file_width: f32, char_width: f32) -> Self {
        let n = node.code_lines();
        let lines: Vec<_> = node.content.lines().take(n).collect();
        let packing = CodePacking {
            blocks,
            children: scope_children(blocks, n),
            blank: (0..n)
                .map(|i| lines.get(i).is_none_or(|s| s.trim().is_empty()))
                .collect(),
            widths: (0..n)
                .map(|i| {
                    lines.get(i).map_or(0.0, |s| {
                        (s.chars()
                            .map(|c| if c == '\t' { 4 } else { 1 })
                            .sum::<usize>() as f32)
                            * char_width
                    })
                })
                .collect(),
            file_width,
        };
        let mut layout = Self {
            cards: vec![Rect::NOTHING; blocks.len()],
            rows: vec![Rect::NOTHING; n],
        };
        packing.place(&mut layout, blocks.len(), 0..n, 0.0..1.0, 0.0);
        layout
    }
}

impl CodePacking<'_> {
    /// Fill a parent in source order. Only complete neighboring declarations
    /// can share a row; executable statements stay vertically ordered.
    fn place(
        &self,
        layout: &mut CodeLayout,
        parent: usize,
        lines: std::ops::Range<usize>,
        x: std::ops::Range<f32>,
        top: f32,
    ) -> f32 {
        let inset = (3.0 / self.file_width).min((x.end - x.start) * 0.03);
        let mut source = lines.start;
        let mut y = top;
        // Do not compete with the owner's first line or duplicate a line
        // touched by two same-line declarations.
        let children = self.complete_children(parent, lines.clone());
        let mut next = 0;
        while let Some(&child) = children.get(next) {
            let block = &self.blocks[child];
            y = place_code_rows(layout, source..block.start, &x, y);
            let end = (block.end + 1).min(lines.end);
            let half = (x.start + x.end) * 0.5;
            if let Some(&sibling) = children.get(next + 1)
                && self.can_pair(
                    child,
                    sibling,
                    end,
                    lines.end,
                    (half - x.start - inset * 2.0) * self.file_width,
                )
            {
                let sibling_start = self.blocks[sibling].start;
                let sibling_end = (self.blocks[sibling].end + 1).min(lines.end);
                let left_y = self.place(
                    layout,
                    child,
                    block.start..end,
                    x.start + inset..half - inset,
                    y,
                );
                let right_y = self.place(
                    layout,
                    sibling,
                    sibling_start..sibling_end,
                    half + inset..x.end - inset,
                    y,
                );
                y = place_code_rows(layout, end..sibling_start, &x, left_y.max(right_y));
                source = sibling_end;
                next += 2;
            } else {
                y = self.place(
                    layout,
                    child,
                    block.start..end,
                    x.start + inset..x.end - inset,
                    y,
                );
                source = end;
                next += 1;
            }
        }
        y = place_code_rows(layout, source..lines.end, &x, y);
        if parent < self.blocks.len() {
            layout.cards[parent] = Rect::from_min_max(Pos2::new(x.start, top), Pos2::new(x.end, y));
        }
        y
    }

    fn complete_children(&self, parent: usize, lines: std::ops::Range<usize>) -> Vec<usize> {
        let mut after = lines.start + usize::from(parent < self.blocks.len());
        self.children[parent]
            .iter()
            .copied()
            .filter(|&child| {
                let b = &self.blocks[child];
                if b.start < after || b.start >= lines.end {
                    return false;
                }
                after = b.end + 1;
                true
            })
            .collect()
    }

    fn can_pair(&self, a: usize, b: usize, end: usize, visible_end: usize, available: f32) -> bool {
        let (a, b) = (&self.blocks[a], &self.blocks[b]);
        available >= MIN_CODE_COLUMN
            && a.kind != BlockKind::Statement
            && b.kind != BlockKind::Statement
            && self.blank[end..b.start].iter().all(|&blank| blank)
            && [a, b].iter().all(|block| {
                self.widths[block.start..(block.end + 1).min(visible_end)]
                    .iter()
                    .all(|&width| width + 48.0 <= available)
            })
    }
}

fn place_code_rows(
    layout: &mut CodeLayout,
    lines: std::ops::Range<usize>,
    x: &std::ops::Range<f32>,
    mut y: f32,
) -> f32 {
    for line in lines {
        layout.rows[line] = Rect::from_min_max(Pos2::new(x.start, y), Pos2::new(x.end, y + 1.0));
        y += 1.0;
    }
    y
}

fn arrange_tiles(
    parent: usize,
    rect: Rect,
    children: &[Vec<usize>],
    heights: &[f32],
    tiles: &mut [Rect],
) {
    let mut y = rect.top() + if parent < tiles.len() { 1.0 } else { 0.50 };
    let gap = (rect.width() * 0.06).min(0.03);
    for row in children[parent].chunks(2) {
        let width = (rect.width() - gap * (row.len() + 1) as f32) / row.len() as f32;
        let mut x = rect.left() + gap;
        let h = row.iter().map(|&id| heights[id]).fold(0.0, f32::max);
        for &i in row {
            let tile = Rect::from_min_size(Pos2::new(x, y), egui::vec2(width, heights[i]));
            tiles[i] = tile;
            arrange_tiles(i, tile, children, heights, tiles);
            x += width + gap;
        }
        y += h + 0.30;
    }
}

impl FileBlocks {
    fn parse(path: &Path, source: &str) -> Self {
        let mut blocks = Self(Vec::new());
        if let Some((_, tree)) = parse_tree(path, source) {
            blocks.walk(tree.root_node(), source, 0, false);
        }
        blocks
    }

    fn walk(&mut self, node: Node<'_>, source: &str, depth: usize, in_callable: bool) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if self.0.len() == MAX_BLOCKS || depth == MAX_DEPTH {
                return;
            }
            self.visit(
                child,
                source,
                depth,
                in_callable && is_body(node.kind()),
                in_callable,
            );
        }
    }

    fn visit(
        &mut self,
        node: Node<'_>,
        source: &str,
        depth: usize,
        is_statement: bool,
        in_callable: bool,
    ) {
        let kind = node.kind();
        if node.is_error() || kind.contains("comment") || kind == "attribute_item" {
            return;
        }
        if let Some((group, label)) = declaration(node) {
            self.0.push(Block::new(node, source, depth, group, label));
            let owner = callable_initializer(node).unwrap_or(node);
            if let Some(body) = owner
                .child_by_field_name("body")
                .filter(|body| is_body(body.kind()))
            {
                self.walk(body, source, depth + 1, group == BlockKind::Callable);
            }
            return;
        }
        if is_statement && !is_body(kind) {
            // Rust wraps some control expressions in an expression statement.
            let owner = (kind == "expression_statement")
                .then(|| node.named_child(0))
                .flatten()
                .unwrap_or(node);
            self.0.push(Block::new(
                node,
                source,
                depth,
                BlockKind::Statement,
                statement_label(owner.kind()),
            ));
            self.walk(owner, source, depth + 1, true);
        } else if is_body(kind)
            || matches!(
                kind,
                "export_statement"
                    | "decorated_definition"
                    | "else_clause"
                    | "elif_clause"
                    | "catch_clause"
                    | "finally_clause"
                    | "match_arm"
            )
        {
            self.walk(node, source, depth, in_callable);
        }
    }
}

/// The construct each block draws: the one the model found on the block's
/// first line with the same word (`const` and `static` are `value` to the
/// canvas), preferring the one with the same name when a line holds several.
fn link_blocks(blocks: &[Block], constructs: &[Construct]) -> Vec<Option<usize>> {
    let mut by_line: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, construct) in constructs.iter().enumerate() {
        if construct.parent.is_some() && !matches!(construct.kind, ConstructKind::Header | ConstructKind::Footer) {
            by_line.entry(construct.decl_line).or_default().push(at);
        }
    }
    blocks
        .iter()
        .map(|block| {
            if block.kind == BlockKind::Statement {
                return None;
            }
            let on_line = by_line.get(&block.start)?;
            let same_word = |at: &&usize| {
                let word = constructs[**at].kind.label();
                word == block.label || (block.label == "value" && matches!(word, "const" | "static"))
            };
            let candidates: Vec<usize> = on_line.iter().filter(same_word).copied().collect();
            candidates
                .iter()
                .copied()
                .find(|&at| constructs[at].name == block.name)
                .or(candidates.first().copied())
        })
        .collect()
}

/// Cache keyed by node and its source revision, pruned when files close.
#[derive(Default)]
pub struct SemanticCache(HashMap<u64, CachedFile>);

struct CachedFile {
    hash: u64,
    blocks: FileBlocks,
    /// The model's reading of the same file: what each block is, as the model
    /// names it (hue, kind, access).
    constructs: Vec<Construct>,
    /// For each block, the index of its construct in `constructs`.
    owners: Vec<Option<usize>>,
    /// The indices of the constructs directly inside the file, in order.
    top_level: Vec<usize>,
    lines: usize,
    tiles: Tiles,
    code: CodeLayout,
    code_metrics: (f32, f32),
}

impl CachedFile {
    fn new(node: &FileNode, width: f32, char_width: f32) -> Self {
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let constructs = scopes::extract(&node.path, &node.content);
        let top_level = constructs
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent.as_ref().is_some_and(|parent| parent == &constructs[0].key))
            .map(|(at, _)| at)
            .collect();
        Self {
            owners: link_blocks(&blocks.0, &constructs),
            top_level,
            constructs,
            hash: node.content_hash,
            lines: node.code_lines(),
            tiles: Tiles::new(&blocks.0, node.code_lines()),
            code: CodeLayout::new(&blocks.0, node, width, char_width),
            code_metrics: (width, char_width),
            blocks,
        }
    }
}

impl SemanticCache {
    pub fn retain(&mut self, mut is_open: impl FnMut(u64) -> bool) {
        self.0.retain(|&id, _| is_open(id));
    }

    pub fn prepare(&mut self, node: &FileNode, width: f32, char_width: f32) {
        let entry = self
            .0
            .entry(node.id)
            .or_insert_with(|| CachedFile::new(node, width, char_width));
        if entry.hash != node.content_hash {
            *entry = CachedFile::new(node, width, char_width);
        } else if entry.lines != node.code_lines() || entry.code_metrics != (width, char_width) {
            if entry.lines != node.code_lines() {
                entry.lines = node.code_lines();
                entry.tiles = Tiles::new(&entry.blocks.0, entry.lines);
            }
            entry.code = CodeLayout::new(&entry.blocks.0, node, width, char_width);
            entry.code_metrics = (width, char_width);
        }
    }

    /// The construct the model has for the `index`-th block of a file.
    pub fn construct_of(&self, id: u64, index: usize) -> Option<&Construct> {
        let file = self.0.get(&id)?;
        file.constructs.get((*file.owners.get(index)?)?)
    }

    /// The constructs directly inside a file, in source order; empty until
    /// the file has been prepared.
    pub fn top_level(&self, id: u64) -> Vec<&Construct> {
        let Some(file) = self.0.get(&id) else { return Vec::new() };
        file.top_level.iter().filter_map(|&at| file.constructs.get(at)).collect()
    }

    pub fn has_blocks(&self, id: u64) -> bool {
        self.0
            .get(&id)
            .is_some_and(|file| file.tiles.0.iter().any(|rect| rect.is_positive()))
    }

    pub fn code_rows(&self, id: u64, mode: CanvasMode) -> Option<&[Rect]> {
        (mode == CanvasMode::Code && self.has_blocks(id))
            .then(|| self.0.get(&id).map(|file| file.code.rows.as_slice()))
            .flatten()
    }

    /// Selecting a declaration in Module mode uses the same definition
    /// identity as the dependency graph, even without an LSP name lookup.
    pub fn symbol_at(&self, id: u64, point: Pos2, area: &CardArea) -> Option<SelectedSymbol> {
        self.card_at(id, point, area).map(|(symbol, _)| symbol)
    }

    /// The innermost named declaration under `point` and the card it is
    /// drawn in (screen).
    pub fn card_at(&self, id: u64, point: Pos2, area: &CardArea) -> Option<(SelectedSymbol, Rect)> {
        let file = self.0.get(&id)?;
        let (block, rect) = file
            .blocks
            .0
            .iter()
            .zip(if area.mode == CanvasMode::Code {
                &file.code.cards
            } else {
                &file.tiles.0
            })
            .rev()
            .find_map(|(block, tile)| {
                let rect = area.project_card(*tile)?;
                (block.kind != BlockKind::Statement && block.name_span.is_some() && rect.contains(point))
                    .then_some((block, rect))
            })?;
        let symbol = SelectedSymbol {
            node_id: id,
            name_span: block.name_span?,
            span: LineSpan {
                start: block.start,
                end: block.end,
            },
            label: block.label.to_owned(),
        };
        Some((symbol, rect))
    }

    pub fn tile_for_line(&self, id: u64, line: usize, area: &CardArea) -> Option<Rect> {
        let file = self.0.get(&id)?;
        if line >= file.lines {
            return None;
        }
        file.blocks
            .0
            .iter()
            .zip(&file.tiles.0)
            .rev()
            .filter(|(block, _)| (block.start..=block.end).contains(&line))
            .find_map(|(_, tile)| area.tile(*tile))
    }

    pub fn paint(
        &self,
        painter: &egui::Painter,
        id: u64,
        area: CardArea,
        selected: &[SelectedSymbol],
    ) {
        let Some(file) = self.0.get(&id) else {
            return;
        };
        let positions = if area.mode == CanvasMode::Module {
            &file.tiles.0
        } else {
            &file.code.cards
        };
        for (index, (block, tile)) in file.blocks.0.iter().zip(positions).enumerate() {
            let construct = file.owners.get(index).copied().flatten().and_then(|at| file.constructs.get(at));
            let rect = area.project_card(*tile);
            let Some(rect) = rect else {
                continue;
            };
            let active = block.name_span.is_some_and(|span| {
                selected
                    .iter()
                    .any(|s| s.node_id == id && s.name_span == span)
            });
            let header_height = if area.mode == CanvasMode::Module {
                area.module_rect().height() / file.tiles.1
            } else {
                area.line_h
            };
            paint_card(painter, &area, block, construct, rect, header_height, active);
        }
    }
}

pub struct CardArea {
    pub file: Rect,
    pub first_line_y: f32,
    pub line_h: f32,
    pub code_lines: usize,
    pub zoom: f32,
    pub mode: CanvasMode,
}

impl CardArea {
    fn module_rect(&self) -> Rect {
        Rect::from_min_max(
            Pos2::new(self.file.left(), self.first_line_y - 12.0 * self.zoom),
            Pos2::new(
                self.file.right(),
                self.first_line_y + self.line_h * self.code_lines as f32,
            ),
        )
    }

    fn tile(&self, normalized: Rect) -> Option<Rect> {
        if !normalized.is_positive() {
            return None;
        }
        let rect = self.module_rect();
        let at = |p: Pos2| {
            Pos2::new(
                rect.left() + p.x * rect.width(),
                rect.top() + p.y * rect.height(),
            )
        };
        Some(Rect::from_min_max(at(normalized.min), at(normalized.max)))
    }

    fn project_card(&self, rect: Rect) -> Option<Rect> {
        if self.mode == CanvasMode::Module {
            return self.tile(rect);
        }
        if !rect.is_positive() {
            return None;
        }
        let mut projected = self.code_rect(rect);
        projected.min.y += self.zoom;
        projected.max.y -= self.zoom;
        Some(projected)
    }

    fn code_rect(&self, rect: Rect) -> Rect {
        let at = |p: Pos2| {
            Pos2::new(
                self.file.left() + p.x * self.file.width(),
                self.first_line_y + p.y * self.line_h,
            )
        };
        Rect::from_min_max(at(rect.min), at(rect.max))
    }
}

pub struct CodeRows<'a> {
    pub area: CardArea,
    pub projected: Option<&'a [Rect]>,
    pub visible_lines: usize,
}

impl CodeRows<'_> {
    pub fn row(&self, line: usize) -> Option<Rect> {
        if line >= self.visible_lines {
            return None;
        }
        let area = &self.area;
        let rect = self
            .projected
            .and_then(|rows| rows.get(line))
            .copied()
            .unwrap_or_else(|| {
                Rect::from_min_max(
                    Pos2::new(0.0, line as f32),
                    Pos2::new(1.0, line as f32 + 1.0),
                )
            });
        Some(area.code_rect(rect))
    }

    pub fn text_origin(&self, row: Rect) -> Pos2 {
        let gutter = if self.projected.is_some() {
            42.0
        } else {
            crate::nodes::file_node::CODE_PAD_X
        };
        row.left_top() + egui::vec2(gutter * self.area.zoom, 0.0)
    }

    pub fn line_at(&self, point: Pos2) -> Option<usize> {
        if self.projected.is_some() {
            return (0..self.visible_lines).find(|&line| {
                self.row(line).is_some_and(|r| {
                    point.x >= r.left()
                        && point.x < r.right()
                        && point.y >= r.top()
                        && point.y < r.bottom()
                })
            });
        }
        let dy = point.y - self.area.first_line_y;
        let line = (dy / self.area.line_h) as usize;
        (dy >= 0.0 && line < self.visible_lines).then_some(line)
    }

    pub fn each_range(&self, start: usize, end: usize, mut f: impl FnMut(Rect)) {
        let Some(first) = self.row(start) else { return };
        if self.projected.is_none() {
            let last = self.row(end.min(self.visible_lines - 1)).unwrap_or(first);
            if start <= end {
                f(first.union(last));
            }
        } else {
            for line in start..=end.min(self.visible_lines - 1) {
                if let Some(rect) = self.row(line) {
                    f(rect);
                }
            }
        }
    }
}

fn paint_card(
    painter: &egui::Painter,
    area: &CardArea,
    block: &Block,
    construct: Option<&Construct>,
    rect: Rect,
    header_height: f32,
    active: bool,
) {
    if !rect.is_positive() || !painter.clip_rect().intersects(rect) || rect.height() < 2.0 {
        return;
    }
    let palette = construct.and_then(|c| c.hue).map(scope_palette);
    let color = palette.map_or_else(|| block_color(block.kind), |palette| palette.color);
    let geometry = LevelGeometry::for_mode(area.mode);
    let outline_width = geometry.px(geometry.scope_border, area.zoom).max(1.0);
    // A construct with a hue is a solid card of its recipe; a block without
    // one (a statement, a plain row) keeps the old translucent tint.
    let (fill, outline) = match palette {
        Some(palette) => (palette.bg, palette.border),
        None => {
            let alpha = if block.kind == BlockKind::Statement { 0.06 } else { 0.11 };
            (color.gamma_multiply(alpha), color.gamma_multiply(0.56))
        }
    };
    painter.rect(
        rect,
        2.0,
        fill,
        egui::Stroke::new(outline_width, outline),
        egui::StrokeKind::Inside,
    );
    let header = Rect::from_min_max(
        rect.min,
        Pos2::new(
            rect.right(),
            (rect.top() + header_height).min(rect.bottom()),
        ),
    );
    match (palette, construct) {
        (Some(palette), Some(construct)) if block.kind != BlockKind::Statement => {
            let stripe = card_style::stripe_width(construct.kind, geometry, area.zoom);
            // The code sits in a darker well under the signature row.
            if area.mode == CanvasMode::Code && rect.height() > header_height * 1.5 {
                let inset = geometry.px(geometry.inset, area.zoom);
                let well = Rect::from_min_max(
                    Pos2::new(rect.left() + stripe.max(outline_width) + inset * 0.5, header.bottom()),
                    Pos2::new(rect.right() - inset * 0.5, rect.bottom() - inset * 0.5),
                );
                if well.is_positive() {
                    painter.rect_filled(well, 2.0, palette.well);
                }
            }
            card_style::paint_stripe(painter, rect, stripe, palette.border);
            if card_style::is_constructor(construct) {
                card_style::paint_hatch(painter, rect, area.zoom);
            }
        }
        _ if block.kind != BlockKind::Statement => {
            painter.rect_filled(header.shrink(1.0), 1.0, color.gamma_multiply(0.16));
        }
        _ => {}
    }
    if active {
        card_style::paint_focus_ring(painter, rect, area.zoom);
    }
    if area.mode == CanvasMode::Module && header.height() >= 5.5 {
        let label_clip = painter.with_clip_rect(header.intersect(painter.clip_rect()));
        match (construct, palette) {
            (Some(construct), Some(palette)) => paint_display_card(&label_clip, header, area.zoom, construct, palette),
            _ => {
                label_clip.text(
                    header.left_center() + egui::vec2(7.0 * area.zoom, 0.0),
                    egui::Align2::LEFT_CENTER,
                    block.title(),
                    egui::FontId::proportional((11.0 * area.zoom).max(5.0).min(header.height() * 0.85)),
                    color,
                );
            }
        }
    }
}

/// The Module level's card for a construct: its icon, its name, its kind in
/// small capitals and, when it has one, its visibility. Two lines when the
/// header is tall enough, one otherwise.
fn paint_display_card(painter: &egui::Painter, header: Rect, zoom: f32, construct: &Construct, palette: ScopePalette) {
    let height = header.height();
    let name_size = (11.0 * zoom).max(5.0).min(height * 0.85);
    let two_lines = height >= name_size * 2.3;
    let mut x = header.left() + 7.0 * zoom;
    if let Some(glyph) = icons::construct_icon(construct.kind) {
        let size = (name_size * 1.25).min(height * 0.9);
        let family = egui::FontFamily::Name(icons::ICON_FAMILY.into());
        let used = painter.text(
            egui::pos2(x, header.center().y),
            egui::Align2::LEFT_CENTER,
            glyph,
            egui::FontId::new(size, family),
            palette.color,
        );
        x = used.right() + 4.0 * zoom;
    }
    let name = if construct.name.is_empty() { construct.kind.label() } else { construct.name.as_str() };
    let kind = construct.kind.label().to_uppercase();
    let small = egui::FontId::monospace((name_size * 0.62).max(3.5));
    let access = match construct.access {
        Access::Public => Some("PUBLIC"),
        Access::CratePublic => Some("CRATE PUBLIC"),
        Access::Private | Access::Unknown => None,
    };
    let success = tokens().success;
    let name_font = egui::FontId::proportional(name_size);
    // The name is in the construct's own text color, as in the design.
    let white = palette.text;
    if two_lines {
        let name_at = egui::pos2(x, header.top() + height * 0.32);
        painter.text(name_at, egui::Align2::LEFT_CENTER, name, name_font, white);
        let kind_at = egui::pos2(x, header.top() + height * 0.74);
        let used = painter.text(kind_at, egui::Align2::LEFT_CENTER, &kind, small.clone(), palette.text);
        if let Some(access) = access {
            painter.text(
                egui::pos2(used.right() + 5.0 * zoom, kind_at.y),
                egui::Align2::LEFT_CENTER,
                access,
                small,
                success,
            );
        }
    } else {
        let at = egui::pos2(x, header.center().y);
        let used = painter.text(at, egui::Align2::LEFT_CENTER, name, name_font, white);
        let used = painter.text(
            egui::pos2(used.right() + 5.0 * zoom, at.y),
            egui::Align2::LEFT_CENTER,
            &kind,
            small.clone(),
            palette.text,
        );
        if let Some(access) = access {
            painter.text(
                egui::pos2(used.right() + 5.0 * zoom, at.y),
                egui::Align2::LEFT_CENTER,
                access,
                small,
                success,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockKind, CanvasMode, CodeLayout, ConstructKind, FileBlocks, Tiles, link_blocks};
    use std::path::Path;

    #[test]
    fn code_layout_keeps_source_rows_unique_and_stacks_when_narrow() {
        let source = "class Example {\n  first() {\n    return 1;\n  }\n\n  second() {\n    return 2;\n  }\n}\n";
        let node = crate::nodes::file_node::FileNode::new(
            1,
            "example.ts".into(),
            source.into(),
            egui::Pos2::ZERO,
        );
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let wide = CodeLayout::new(&blocks.0, &node, 700.0, 7.0);
        let narrow = CodeLayout::new(&blocks.0, &node, 400.0, 7.0);
        assert_eq!(wide.rows.len(), node.line_count);
        assert!(wide.rows.iter().all(|row| row.is_positive()));
        assert!(wide.rows[2].right() < wide.rows[6].left());
        assert_eq!(wide.rows[2].top(), wide.rows[6].top());
        assert_eq!(narrow.rows[2].left(), narrow.rows[6].left());
        assert!(narrow.rows[2].top() < narrow.rows[6].top());
    }

    #[test]
    fn levels_start_where_the_zoom_is_and_step_one_at_a_time() {
        use CanvasMode::*;
        for (zoom, level) in [
            (0.099, Architecture),
            (0.10, Package),
            (0.279, Package),
            (0.28, Module),
            (0.749, Module),
            (0.75, Code),
            (1.0, Code),
        ] {
            assert_eq!(CanvasMode::for_zoom(zoom), level);
        }
        for (level, _) in CanvasMode::LEVELS {
            assert_eq!(CanvasMode::for_zoom(level.preset_zoom().unwrap()), level);
        }
        assert_eq!(Architecture.more_detail(), Some(Package));
        assert_eq!(Package.more_detail(), Some(Module));
        assert_eq!(Module.more_detail(), Some(Code));
        assert_eq!(Code.more_detail(), None);
        assert_eq!(Code.less_detail(), Some(Module));
        assert_eq!(Architecture.less_detail(), None);
        assert_eq!((Classic.more_detail(), Classic.less_detail()), (None, None));
    }

    #[test]
    fn a_level_is_named_for_commands_and_queries() {
        for level in [CanvasMode::Classic, CanvasMode::Architecture, CanvasMode::Package, CanvasMode::Module, CanvasMode::Code] {
            assert_eq!(CanvasMode::from_name(level.name()), Some(level));
        }
        assert_eq!(CanvasMode::from_name("MODULE"), Some(CanvasMode::Module));
        assert_eq!(CanvasMode::from_name("zoomed"), None);
    }

    #[test]
    fn each_declared_block_is_linked_to_the_construct_the_model_names() {
        let source = "pub struct Counter {\n    n: u8,\n}\n\nimpl Counter {\n    pub fn read(&self) -> u8 {\n        let v = self.n;\n        v\n    }\n}\n\nconst LIMIT: u8 = 3;\n";
        let path = Path::new("lib.rs");
        let blocks = FileBlocks::parse(path, source);
        let constructs = crate::analysis::scopes::extract(path, source);
        let owners = link_blocks(&blocks.0, &constructs);
        let linked: Vec<_> = blocks
            .0
            .iter()
            .zip(&owners)
            .map(|(block, owner)| {
                (block.label, owner.map(|at| (constructs[at].name.as_str(), constructs[at].kind)))
            })
            .collect();
        assert_eq!(
            linked,
            [
                ("struct", Some(("Counter", ConstructKind::Struct))),
                ("field", Some(("n", ConstructKind::Field))),
                ("impl", Some(("Counter", ConstructKind::Impl))),
                ("method", Some(("read", ConstructKind::Method))),
                ("binding", None), // `let v = self.n;`
                ("statement", None), // `v`
                ("value", Some(("LIMIT", ConstructKind::Const))),
            ]
        );
    }

    #[test]
    fn module_tiles_pack_siblings_inside_the_parent_and_hide_truncated_source() {
        let source = "class Counter {\n  read() {}\n  reset() {}\n}\nfunction after() {}\n";
        let blocks = FileBlocks::parse(Path::new("example.ts"), source);
        let tiles = Tiles::new(&blocks.0, 5);
        let [class, read, reset, after] = tiles.0[..] else {
            panic!("expected four declaration cards");
        };
        assert!(class.contains_rect(read) && class.contains_rect(reset));
        assert!(read.right() < reset.left() && read.top() == reset.top());
        assert!(!class.intersects(after));
        let short = Tiles::new(&blocks.0, 2);
        assert!(short.0[1].is_positive());
        assert!(!short.0[2].is_positive() && !short.0[3].is_positive());
    }

    /// Every tile the semantic canvas draws for a declaration has a construct
    /// in the model, on the same line and with the same word: the canvas and
    /// the model read the same declarations.
    #[test]
    fn every_declared_block_has_a_construct_on_its_line() {
        use crate::analysis::scopes::extract;

        let rust = "use a::b;\n/// Doc.\n#[derive(Debug)]\npub struct S {\n    x: u8,\n}\n\nimpl S {\n    pub fn f(&self) -> u8 {\n        let y = 1;\n        y\n    }\n    const N: u8 = 2;\n}\n\ntrait T {\n    fn g(&self);\n}\n\nenum E {\n    A,\n    B { z: u8 },\n}\n\nmod m {\n    pub fn h() {}\n}\n\ntype Alias = u8;\nconst C: u8 = 3;\nstatic D: u8 = 4;\n";
        let ts = "export class A {\n  x = 1;\n  m(): void {}\n}\nexport interface I { p: string }\nexport const f = () => {\n  return 1;\n};\nenum K { P }\ntype Q = string;\n";
        let py = "class A:\n    def m(self):\n        pass\n\ndef f():\n    pass\n";
        for (path, source) in [("lib.rs", rust), ("a.ts", ts), ("a.py", py)] {
            let blocks = FileBlocks::parse(Path::new(path), source);
            let constructs = extract(Path::new(path), source);
            let mut declared = 0;
            for block in blocks.0.iter().filter(|b| b.kind != BlockKind::Statement) {
                declared += 1;
                fn word(label: &'static str) -> &'static str {
                    if matches!(label, "const" | "static") { "value" } else { label }
                }
                assert!(
                    constructs.iter().any(|c| c.decl_line == block.start
                        && c.parent.is_some()
                        && word(c.kind.label()) == block.label),
                    "{path}: no construct for {} `{}` on line {}",
                    block.label,
                    block.name,
                    block.start
                );
            }
            assert!(declared >= 3, "{path}: the fixture should declare something");
        }
    }

    #[test]
    fn rust_impl_contains_method_and_statements_at_original_lines() {
        let blocks = FileBlocks::parse(
            Path::new("lib.rs"),
            "impl Counter {\n    fn count(&self) -> usize {\n        let n = 1;\n        if n > 0 {\n            return n;\n        }\n        0\n    }\n}\n",
        );
        let b = &blocks.0;
        assert_eq!(
            (b[0].kind, b[0].name.as_str(), b[0].depth),
            (BlockKind::Type, "Counter", 0)
        );
        assert_eq!(
            (b[1].kind, b[1].name.as_str(), b[1].start, b[1].end),
            (BlockKind::Callable, "count", 1, 7)
        );
        assert_eq!(
            (b[2].kind, b[2].start, b[2].depth),
            (BlockKind::Statement, 2, 2)
        );
        assert!(b.iter().any(|entry| entry.start == 4 && entry.depth == 3));
    }

    #[test]
    fn typescript_exports_and_class_members_are_scopes_but_call_arguments_are_not() {
        let blocks = FileBlocks::parse(
            Path::new("example.ts"),
            "export class Repos {\n    private total = 0;\n    async update() {\n        await fetch('data');\n    }\n}\nexport const format = (n: number) => {\n    return `${n}`;\n};\n",
        );
        let b = &blocks.0;
        assert_eq!(
            b.iter().map(|s| s.kind).collect::<Vec<_>>(),
            [
                BlockKind::Type,
                BlockKind::Value,
                BlockKind::Callable,
                BlockKind::Statement,
                BlockKind::Callable,
                BlockKind::Statement,
            ]
        );
        assert_eq!(
            (b[2].name.as_str(), b[2].depth, b[2].start),
            ("update", 1, 2)
        );
        assert_eq!((b[4].name.as_str(), b[4].start), ("format", 6));
        assert!(
            FileBlocks::parse(Path::new("notes.txt"), "not code")
                .0
                .is_empty()
        );
    }
}
