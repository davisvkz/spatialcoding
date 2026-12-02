//! File scope hierarchy and its two projections: a tiled map and source rows.

use std::collections::{HashMap, HashSet};

use egui::{Pos2, Rect};
use tree_sitter::Node;

use crate::analysis::cst::parse_tree;
use crate::analysis::scopes::{
    self, BlockKind, MAX_BLOCKS, MAX_DEPTH, callable_initializer, declaration, is_body, name_node,
    statement_label,
};
use crate::analysis::dependencies::LineSpan;
use crate::edges::edge_store::NameSpan;
use crate::model::{Construct, ConstructKind, Hue};

use super::card_style;
use super::scope_palette::scope_palette;
use crate::ui::tokens::LevelGeometry;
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

/// The hue of a block the model has no construct for: types are in the type
/// hue, callables in the method one, values with the fields and statements
/// with the variants.
fn block_hue(kind: BlockKind) -> Hue {
    match kind {
        BlockKind::Type => Hue::Type,
        BlockKind::Callable => Hue::Method,
        BlockKind::Value => Hue::Field,
        BlockKind::Statement => Hue::Variant,
    }
}

/// Rows a card's title takes above its code at the Code level.
pub const TITLE_ROWS: f32 = 2.0;
/// Rows left under a card's last line, inside its border.
const CARD_PAD_ROWS: f32 = 0.5;
/// Rows between a card and what follows it.
const CARD_GAP_ROWS: f32 = 0.25;
/// World pixels from a card's border to its rows and to the cards inside it.
const CARD_INSET: f32 = 8.0;
/// A label is drawn at this size on the screen or not at all.
pub const MIN_LABEL_PX: f32 = 9.0;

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
        // A statement is a row of its callable, not a card of its own.
        if block.kind != BlockKind::Statement {
            children[*parents.last().unwrap_or(&root)].push(index);
        }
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
    /// Rows from the first to the end of the last: the source rows plus the
    /// titles and the padding of the cards.
    height: f32,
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
            height: 0.0,
        };
        layout.height = packing.place(&mut layout, blocks.len(), 0..n, 0.0..1.0, 0.0);
        layout
    }
}

impl CodePacking<'_> {
    /// Fill a parent in source order. A card has its title on top and its
    /// rows and children inset; only complete neighboring declarations can
    /// share a row. Statements are plain rows: they are not cards here.
    fn place(
        &self,
        layout: &mut CodeLayout,
        parent: usize,
        lines: std::ops::Range<usize>,
        x: std::ops::Range<f32>,
        top: f32,
    ) -> f32 {
        let is_card = parent < self.blocks.len();
        let width = x.end - x.start;
        let (inner, mut y) = if is_card {
            let pad = (CARD_INSET / self.file_width).min(width * 0.04);
            (x.start + pad..x.end - pad, top + TITLE_ROWS)
        } else {
            let pad = (CARD_INSET * 0.75 / self.file_width).min(width * 0.03);
            (x.start + pad..x.end - pad, top)
        };
        let gap = (3.0 / self.file_width).min((inner.end - inner.start) * 0.03);
        let mut source = lines.start;
        // Do not compete with the owner's first line or duplicate a line
        // touched by two same-line declarations.
        let children = self.complete_children(parent, lines.clone());
        let mut next = 0;
        while let Some(&child) = children.get(next) {
            let block = &self.blocks[child];
            y = place_code_rows(layout, source..block.start, &inner, y);
            let end = (block.end + 1).min(lines.end);
            let half = (inner.start + inner.end) * 0.5;
            if let Some(&sibling) = children.get(next + 1)
                && self.can_pair(
                    child,
                    sibling,
                    end,
                    lines.end,
                    (half - inner.start - gap) * self.file_width - CARD_INSET * 2.0,
                )
            {
                let sibling_start = self.blocks[sibling].start;
                let sibling_end = (self.blocks[sibling].end + 1).min(lines.end);
                let left_y = self.place(layout, child, block.start..end, inner.start..half - gap, y);
                let right_y = self.place(layout, sibling, sibling_start..sibling_end, half + gap..inner.end, y);
                y = place_code_rows(layout, end..sibling_start, &inner, left_y.max(right_y) + CARD_GAP_ROWS);
                source = sibling_end;
                next += 2;
            } else {
                y = self.place(layout, child, block.start..end, inner.clone(), y) + CARD_GAP_ROWS;
                source = end;
                next += 1;
            }
        }
        y = place_code_rows(layout, source..lines.end, &inner, y);
        if is_card {
            y += CARD_PAD_ROWS;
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
                if b.kind == BlockKind::Statement || b.start < after || b.start >= lines.end {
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
    #[cfg(test)]
    fn parse(path: &std::path::Path, source: &str) -> Self {
        Self::from_tree(parse_tree(path, source).as_ref().map(|(_, tree)| tree), source)
    }

    /// The blocks of a tree already parsed from `source` (`None`: no grammar).
    fn from_tree(tree: Option<&tree_sitter::Tree>, source: &str) -> Self {
        let mut blocks = Self(Vec::new());
        if let Some(tree) = tree {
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
    /// For a type with impls in the file, what its card adds: `+ 2 impls`.
    notes: HashMap<usize, String>,
    lines: usize,
    tiles: Tiles,
    code: CodeLayout,
    code_metrics: (f32, f32),
}

impl CachedFile {
    fn new(node: &FileNode, width: f32, char_width: f32) -> Self {
        // One parse for the blocks and the constructs: it is most of the cost.
        let parsed = parse_tree(&node.path, &node.content);
        let blocks = FileBlocks::from_tree(parsed.as_ref().map(|(_, tree)| tree), &node.content);
        let constructs = scopes::extract_parsed(&node.path, &node.content, parsed.as_ref());
        let top_level = constructs
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent.as_ref().is_some_and(|parent| parent == &constructs[0].key))
            .map(|(at, _)| at)
            .collect();
        let notes = crate::model::groups::type_groups(&constructs).into_iter().map(|group| (group.ty, group.note())).collect();
        Self {
            owners: link_blocks(&blocks.0, &constructs),
            notes,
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

    /// [`Self::prepare`] for many files: the ones never seen or whose text
    /// changed are parsed several at a time (opening a folder's files parses
    /// hundreds at once, twice each), the others only follow their line count
    /// and the code metrics.
    pub fn prepare_all<'a>(&mut self, nodes: impl IntoIterator<Item = &'a FileNode>, width: f32, char_width: f32) {
        use rayon::prelude::*;
        let (new, known): (Vec<&FileNode>, Vec<&FileNode>) =
            nodes.into_iter().partition(|node| self.0.get(&node.id).is_none_or(|entry| entry.hash != node.content_hash));
        if !new.is_empty() {
            let _span = tracing::debug_span!("semantic blocks", files = new.len()).entered();
            let built: Vec<(u64, CachedFile)> = new.par_iter().map(|node| (node.id, CachedFile::new(node, width, char_width))).collect();
            self.0.extend(built);
        }
        for node in known {
            self.prepare(node, width, char_width);
        }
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

    /// Rows a prepared file is taller by at the semantic levels than its
    /// source lines: what the titles and the padding of its cards add.
    pub fn extra_rows(&self, id: u64) -> f32 {
        self.0.get(&id).map_or(0.0, |file| (file.code.height - file.lines as f32).max(0.0))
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

    /// The card that starts on `line` of a file, on the screen: at Code or
    /// Module, whichever `area` is at.
    pub fn card_starting_at(&self, id: u64, line: usize, area: &CardArea) -> Option<Rect> {
        let file = self.0.get(&id)?;
        let positions = if area.mode == CanvasMode::Module { &file.tiles.0 } else { &file.code.cards };
        file.blocks
            .0
            .iter()
            .zip(positions)
            .find(|(block, _)| block.kind != BlockKind::Statement && block.start == line)
            .and_then(|(_, tile)| area.project_card(*tile))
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
        pointer: Option<Pos2>,
        marks: CardMarks<'_>,
    ) {
        let Some(file) = self.0.get(&id) else {
            return;
        };
        let positions = if area.mode == CanvasMode::Module {
            &file.tiles.0
        } else {
            &file.code.cards
        };
        // The card under the pointer is the innermost one that holds it.
        let hovered = pointer.and_then(|at| {
            file.blocks.0.iter().zip(positions).rposition(|(block, tile)| {
                block.kind != BlockKind::Statement && area.project_card(*tile).is_some_and(|rect| rect.contains(at))
            })
        });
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
                area.line_h * TITLE_ROWS
            };
            // With a card selected, a card that holds none of the lines the
            // selection and its wires are on is not part of what is read.
            let card = block.kind != BlockKind::Statement;
            let dimmed = marks.related.is_some_and(|lines| !lines.iter().any(|line| (block.start..=block.end).contains(line)));
            let state = CardState {
                active: active || (card && marks.focused == Some(block.start)),
                hovered: hovered == Some(index),
                dimmed: dimmed && !active,
                traced: card && marks.traced == Some(block.start),
                change: marks.changed.filter(|_| card).and_then(|changed| changed.get(&block.start).copied()),
                ..CardState::default()
            };
            // A type's card says how many impls of the file go with it.
            let note = file.owners.get(index).copied().flatten().and_then(|at| file.notes.get(&at)).map(String::as_str);
            paint_card(painter, &area, block, construct, rect, header_height, state, note);
        }
    }
}

pub struct CardArea {
    pub file: Rect,
    pub first_line_y: f32,
    pub line_h: f32,
    /// Rows of the file's body: its code lines and its extra rows.
    pub body_rows: f32,
    pub zoom: f32,
    pub mode: CanvasMode,
}

impl CardArea {
    fn module_rect(&self) -> Rect {
        Rect::from_min_max(
            Pos2::new(self.file.left(), self.first_line_y - 12.0 * self.zoom),
            Pos2::new(
                self.file.right(),
                self.first_line_y + self.line_h * self.body_rows,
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
    /// The row after the code rows, where a long file's marker is.
    pub tail_row: f32,
}

impl CodeRows<'_> {
    pub fn row(&self, line: usize) -> Option<Rect> {
        if line >= self.visible_lines {
            return None;
        }
        let area = &self.area;
        let rect = match self.projected {
            Some(rows) => rows.get(line).copied().unwrap_or_else(|| {
                // The marker row of a long file, below the cards.
                let y = self.tail_row + (line - rows.len().min(line)) as f32;
                Rect::from_min_max(Pos2::new(0.0, y), Pos2::new(1.0, y + 1.0))
            }),
            None => Rect::from_min_max(Pos2::new(0.0, line as f32), Pos2::new(1.0, line as f32 + 1.0)),
        };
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

/// What the selection or the trace says of the cards of one file.
#[derive(Debug, Default, Clone, Copy)]
pub struct CardMarks<'a> {
    /// The lines that are part of what is being read; `None` when nothing
    /// is. A card that holds none of them is veiled.
    pub related: Option<&'a HashSet<usize>>,
    /// The first line of the card being traced.
    pub traced: Option<usize>,
    /// The first line of the card in focus in the trace tray.
    pub focused: Option<usize>,
    /// The cards that changed in the comparison of the Changes panel, by
    /// their first line.
    pub changed: Option<&'a HashMap<usize, crate::git::structural::ChangeState>>,
}

/// How a card is shown besides what it is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CardState {
    /// It is the selection: it has the focus ring.
    pub active: bool,
    /// The pointer is on it: its outline is brighter.
    pub hovered: bool,
    /// It is not part of what is being read: it is veiled.
    pub dimmed: bool,
    /// It is not written in the code: its outline is dashed.
    pub inferred: bool,
    /// It is the construct the trace tray reads: it has a gold ring.
    pub traced: bool,
    /// It changed in the comparison being read: it has a diff dot.
    pub change: Option<crate::git::structural::ChangeState>,
}

#[allow(clippy::too_many_arguments)]
fn paint_card(
    painter: &egui::Painter,
    area: &CardArea,
    block: &Block,
    construct: Option<&Construct>,
    rect: Rect,
    header_height: f32,
    state: CardState,
    note: Option<&str>,
) {
    if !rect.is_positive() || !painter.clip_rect().intersects(rect) || rect.height() < 2.0 {
        return;
    }
    let code = area.mode == CanvasMode::Code;
    let palette = scope_palette(construct.and_then(|c| c.hue).unwrap_or_else(|| block_hue(block.kind)));
    let geometry = LevelGeometry::for_mode(area.mode);
    let outline_width = geometry.px(geometry.scope_border, area.zoom).max(1.0);
    let header = Rect::from_min_max(rect.min, Pos2::new(rect.right(), (rect.top() + header_height).min(rect.bottom())));
    let label = match construct {
        Some(construct) => card_style::HeaderLabel::of(construct),
        None => card_style::HeaderLabel { icon: None, name: &block.name, kind: block.label, access: None, note: None, gate: None },
    }
    .with_note(note);
    // The largest size that fits the header, or none when that cannot be read.
    let name_size = (if code { 12.5 } else { 11.0 } * area.zoom).max(MIN_LABEL_PX);
    let readable = header.height() >= name_size * 1.15;
    if block.kind == BlockKind::Statement {
        // A statement is a light tint of the Module map, not a card.
        let stroke = egui::Stroke::new(outline_width, palette.color.gamma_multiply(0.56));
        painter.rect(rect, 2.0, palette.color.gamma_multiply(0.06), stroke, egui::StrokeKind::Inside);
        if readable {
            let clip = painter.with_clip_rect(header.intersect(painter.clip_rect()));
            card_style::paint_header(&clip, header, name_size, area.zoom, !code, label, palette);
        }
        return;
    }
    let outline = egui::Stroke::new(outline_width, if state.hovered { palette.color } else { palette.border });
    if state.inferred {
        painter.rect_filled(rect, 2.0, palette.bg);
        card_style::paint_dashed_rect(painter, rect.shrink(outline_width * 0.5), outline);
    } else {
        painter.rect(rect, 2.0, palette.bg, outline, egui::StrokeKind::Inside);
    }
    // A function has a stripe on both edges, a field on the left, a container none.
    let (stripe, sides) = match construct {
        Some(construct) => (card_style::stripe_width(construct.kind, geometry, area.zoom), card_style::StripeSides::of(construct.kind)),
        None => (
            geometry.px(geometry.stripe, area.zoom),
            match block.kind {
                BlockKind::Callable => card_style::StripeSides::Both,
                BlockKind::Value => card_style::StripeSides::Left,
                BlockKind::Type | BlockKind::Statement => card_style::StripeSides::None,
            },
        ),
    };
    let (stripe_left, stripe_right) = sides.insets(stripe);
    // A constructor is hatched over its whole card, under its code.
    if construct.is_some_and(card_style::is_constructor) {
        card_style::paint_hatch(painter, rect.shrink(outline_width), area.zoom, card_style::hatch_color(palette));
    }
    // The code sits in a darker well under the title.
    if code && rect.height() > header_height * 1.25 {
        let inset = geometry.px(geometry.inset, area.zoom) * 0.5;
        let well = Rect::from_min_max(
            Pos2::new(rect.left() + stripe_left.max(outline_width) + inset, header.bottom()),
            Pos2::new(rect.right() - stripe_right.max(outline_width) - inset, rect.bottom() - inset),
        );
        if well.is_positive() {
            painter.rect_filled(well, 2.0, palette.well);
        }
    }
    card_style::paint_stripe(painter, rect, stripe, sides, palette.border);
    if readable {
        let text = Rect::from_min_max(Pos2::new(header.left() + stripe_left, header.top()), Pos2::new(header.right() - stripe_right, header.bottom()));
        let clip = painter.with_clip_rect(text.intersect(painter.clip_rect()));
        card_style::paint_header(&clip, text, name_size, area.zoom, !code, label, palette);
    }
    if state.dimmed {
        card_style::paint_veil(painter, rect);
    }
    if let Some(change) = state.change {
        card_style::paint_diff_dot(painter, rect, geometry.px(geometry.diff_dot, area.zoom), change);
    }
    if state.traced {
        card_style::paint_ring(painter, rect, area.zoom, crate::ui::tokens::tokens().trace_gold);
    } else if state.active {
        card_style::paint_focus_ring(painter, rect, area.zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockKind, CanvasMode, CodeLayout, ConstructKind, FileBlocks, SemanticCache, TITLE_ROWS, Tiles, link_blocks};
    use std::path::Path;

    fn rust_node(source: &str) -> crate::nodes::file_node::FileNode {
        crate::nodes::file_node::FileNode::new(1, "lib.rs".into(), source.into(), egui::Pos2::ZERO)
    }

    #[test]
    fn preparing_many_files_at_once_gives_what_preparing_each_gives() {
        use crate::nodes::file_node::FileNode;
        let sources = [
            "impl Counter {\n    fn count(&self) -> usize {\n        1\n    }\n}\n",
            "fn a() {}\nstruct B;\n",
            "// nothing\n",
        ];
        let nodes: Vec<FileNode> = sources
            .iter()
            .enumerate()
            .map(|(at, source)| FileNode::new(at as u64 + 1, format!("f{at}.rs").into(), (*source).into(), egui::Pos2::ZERO))
            .collect();
        let (mut one_by_one, mut at_once) = (SemanticCache::default(), SemanticCache::default());
        for node in &nodes {
            one_by_one.prepare(node, 400.0, 7.0);
        }
        at_once.prepare_all(&nodes[..2], 400.0, 7.0);
        at_once.prepare_all(&nodes, 400.0, 7.0);
        for node in &nodes {
            assert_eq!(at_once.extra_rows(node.id), one_by_one.extra_rows(node.id), "{}", node.path.display());
            assert_eq!(at_once.has_blocks(node.id), one_by_one.has_blocks(node.id));
        }
        assert!(at_once.extra_rows(1) > 0.0, "the impl is a card with a title");
    }

    #[test]
    fn a_card_has_a_title_above_its_first_line_and_holds_the_cards_inside_it() {
        let node = rust_node("impl Counter {\n    fn count(&self) -> usize {\n        let n = 1;\n        n\n    }\n}\n");
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let layout = CodeLayout::new(&blocks.0, &node, 700.0, 7.0);
        let (outer, inner) = (layout.cards[0], layout.cards[1]);
        // The title is the room between the top of a card and its first row.
        assert_eq!(layout.rows[0].top() - outer.top(), TITLE_ROWS);
        assert_eq!(layout.rows[1].top() - inner.top(), TITLE_ROWS);
        assert!(outer.contains_rect(inner), "{outer:?} holds {inner:?}");
        assert!(inner.left() > outer.left() && inner.right() < outer.right(), "the card inside is inset");
        // Rows stay in source order and never share a place.
        assert!(layout.rows.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()));
        // Two titles and the padding of two cards make the file taller.
        assert!(layout.height >= node.line_count as f32 + TITLE_ROWS * 2.0);
        assert!(layout.rows.iter().all(|row| row.bottom() <= layout.height));
    }

    #[test]
    fn a_statement_is_a_row_of_its_function_not_a_card() {
        let node = rust_node("fn count() -> usize {\n    let n = 1;\n    if n > 0 {\n        return n;\n    }\n    0\n}\n");
        let blocks = FileBlocks::parse(&node.path, &node.content);
        assert!(blocks.0.iter().any(|block| block.kind == BlockKind::Statement));
        let layout = CodeLayout::new(&blocks.0, &node, 700.0, 7.0);
        let tiles = Tiles::new(&blocks.0, node.line_count);
        for (index, block) in blocks.0.iter().enumerate() {
            let is_card = block.kind != BlockKind::Statement;
            assert_eq!(layout.cards[index].is_positive(), is_card, "{} at Code", block.label);
            assert_eq!(tiles.0[index].is_positive(), is_card, "{} at Module", block.label);
        }
        // Its lines are as wide as the function's other rows.
        assert_eq!(layout.rows[1].left(), layout.rows[0].left());
        assert_eq!(layout.rows[3].left(), layout.rows[0].left());
    }

    #[test]
    fn a_file_is_taller_by_what_its_cards_add_and_a_file_without_cards_is_not() {
        let mut cache = SemanticCache::default();
        let cards = rust_node("pub struct S {\n    n: u8,\n}\n");
        cache.prepare(&cards, 700.0, 7.0);
        assert!(cache.extra_rows(1) >= TITLE_ROWS * 2.0, "{}", cache.extra_rows(1));
        let mut plain = crate::nodes::file_node::FileNode::new(2, "notes.txt".into(), "one\ntwo\n".into(), egui::Pos2::ZERO);
        cache.prepare(&plain, 700.0, 7.0);
        assert_eq!(cache.extra_rows(2), 0.0);
        assert_eq!(cache.extra_rows(3), 0.0, "a file that was not read");
        // The node is drawn taller only while a level is on; a layout keeps
        // the same room for it either way.
        plain.extra_rows = 4.0;
        let classic = plain.size(700.0, 11.0);
        assert_eq!(plain.slot_size(700.0, 11.0).y - classic.y, 4.0 * crate::nodes::file_node::line_height(11.0));
        plain.titled = true;
        assert_eq!(plain.size(700.0, 11.0), plain.slot_size(700.0, 11.0));
    }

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
