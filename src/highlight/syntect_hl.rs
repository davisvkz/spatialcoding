use std::collections::HashMap;
use std::path::Path;

use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use super::palette::{HighlightedLine, Paint};
use super::treesitter_hl::TreeSitterHighlighter;

pub struct Highlighter {
    tree_sitter: TreeSitterHighlighter,
    syntax_set: SyntaxSet,
    theme_set: ThemeSet,
    cache: HashMap<String, Vec<HighlightedLine>>,
    /// Files highlighted since the start: a test reads it to see that
    /// nothing is highlighted again.
    highlighted: usize,
}

impl Highlighter {
    pub fn new() -> Self {
        Self {
            tree_sitter: TreeSitterHighlighter::default(),
            syntax_set: SyntaxSet::load_defaults_newlines(),
            theme_set: ThemeSet::load_defaults(),
            cache: HashMap::new(),
            highlighted: 0,
        }
    }

    /// The lines of a file as spans with what each one is. The color of a
    /// span comes from the palette of whoever paints it.
    pub fn highlight_file(&mut self, path: &Path, content: &str) -> &[HighlightedLine] {
        profiling::function_scope!();
        let key = path.to_string_lossy().into_owned();
        if !self.cache.contains_key(&key) {
            self.highlighted += 1;
        }

        if !self.cache.contains_key(&key)
            && let Some(lines) = self.tree_sitter.highlight(path, content)
        {
            self.cache.insert(key.clone(), lines);
        }

        if !self.cache.contains_key(&key) {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");

            let syntax = self
                .syntax_set
                .find_syntax_by_extension(ext)
                .unwrap_or_else(|| self.syntax_set.find_syntax_plain_text());

            let theme = self
                .theme_set
                .themes
                .get("base16-ocean.dark")
                .or_else(|| self.theme_set.themes.get("InspiredGitHub"))
                .expect("no suitable theme found");

            let mut highlighter = HighlightLines::new(syntax, theme);
            let mut lines = Vec::new();

            for line in LinesWithEndings::from(content) {
                let ranges = highlighter
                    .highlight_line(line, &self.syntax_set)
                    .unwrap_or_default();
                let owned: HighlightedLine = ranges
                    .into_iter()
                    .map(|(s, t)| {
                        let c = s.foreground;
                        (Paint::Fixed(egui::Color32::from_rgba_premultiplied(c.r, c.g, c.b, c.a)), t.to_string())
                    })
                    .collect();
                lines.push(owned);
            }

            self.cache.insert(key.clone(), lines);
        }

        &self.cache[&key]
    }

    /// Forgets the colored lines of one file (its text changed).
    pub fn invalidate(&mut self, path: &Path) {
        self.cache.remove(path.to_string_lossy().as_ref());
    }

    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// How many files were highlighted since the start.
    pub fn highlighted_files(&self) -> usize {
        self.highlighted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(lines: &[HighlightedLine]) -> String {
        lines.iter().flatten().map(|(_, text)| text.as_str()).collect()
    }

    #[test]
    fn highlight_file_returns_one_entry_per_line_preserving_text() {
        let mut hl = Highlighter::new();
        let content = "fn main() {\n    let x = 1;\n}\n";
        let lines = hl.highlight_file(Path::new("main.rs"), content);

        assert_eq!(lines.len(), 3);
        assert_eq!(joined(lines), content);
        assert!(lines[0].len() > 1, "Rust code should get several styled spans");
    }

    #[test]
    fn unknown_extension_falls_back_to_plain_text() {
        let mut hl = Highlighter::new();
        let content = "just some text\nmore\n";
        let lines = hl.highlight_file(Path::new("notes.unknownext"), content);
        assert_eq!(lines.len(), 2);
        assert_eq!(joined(lines), content);
    }

    #[test]
    fn results_are_cached_by_path_until_cleared() {
        let mut hl = Highlighter::new();
        let path = Path::new("a.py");
        hl.highlight_file(path, "x = 1\n");

        assert_eq!(joined(hl.highlight_file(path, "y = 2\n")), "x = 1\n");
        hl.clear_cache();
        assert_eq!(joined(hl.highlight_file(path, "y = 2\n")), "y = 2\n");
    }

    #[test]
    fn the_fallback_gives_fixed_colors_and_a_bundled_grammar_gives_classes() {
        let mut hl = Highlighter::new();
        let fallback = hl.highlight_file(Path::new("a.json"), "{\"a\": 1}\n").to_vec();
        assert!(fallback.iter().flatten().all(|(paint, _)| matches!(paint, Paint::Fixed(_))));
        let classed = hl.highlight_file(Path::new("a.rs"), "fn a() {}\n").to_vec();
        assert!(classed.iter().flatten().all(|(paint, _)| matches!(paint, Paint::Class(_))));
    }

    #[test]
    fn a_file_is_highlighted_once_until_it_is_invalidated() {
        let mut hl = Highlighter::new();
        let path = Path::new("a.rs");
        hl.highlight_file(path, "fn a() {}\n");
        hl.highlight_file(path, "fn a() {}\n");
        assert_eq!(hl.highlighted_files(), 1);
        hl.invalidate(path);
        hl.highlight_file(path, "fn b() {}\n");
        assert_eq!(hl.highlighted_files(), 2);
    }
}
