//! Typing helpers of the editor: closes brackets and quotes, and indents new lines.
//!
//! This sits between the text box and the text, because only there is the exact position of
//! every character known, also when several keys arrive in one frame.

use crate::highlight::{self, Kind};
use crate::lang::Lang;
use crate::ops::{self, Sel};
use egui::TextBuffer;
use egui::text::{CCursor, CCursorRange, CharIndex};
use std::ops::Range;

/// Longer files skip the check for strings and comments, which reads everything before the caret.
const MAX_CHECK: usize = 1_000_000;

/// An opening char and the closing char that was added for it, as char offsets.
pub type Pair = (usize, usize);

pub struct Typing<'a> {
    pub text: &'a mut String,
    /// Closing chars we added and the caret has not left yet.
    pub pairs: &'a mut Vec<Pair>,
    pub lang: &'static Lang,
    pub indent: String,
    pub auto_close: bool,
    /// Whether text replaced by typing may be put between the new pair.
    pub surround: bool,
    replaced: Option<(usize, String)>,
    /// What to select after a selection was put between a pair.
    pub wrapped: Option<Sel>,
}

impl<'a> Typing<'a> {
    pub fn new(text: &'a mut String, pairs: &'a mut Vec<Pair>, lang: &'static Lang, indent: String) -> Self {
        Self { text, pairs, lang, indent, auto_close: true, surround: true, replaced: None, wrapped: None }
    }

    fn put(&mut self, at: usize, new: &str) -> usize {
        let n = new.chars().count();
        self.text.insert_str(ops::byte_of(self.text, at), new);
        for p in self.pairs.iter_mut() {
            p.0 += if p.0 >= at { n } else { 0 };
            p.1 += if p.1 >= at { n } else { 0 };
        }
        n
    }

    fn enter(&mut self, at: usize) -> usize {
        let new = ops::newline_indent(self.text, (at, at), &self.indent, self.lang.id);
        let b = ops::byte_of(self.text, at);
        let (before, after) = self.text.split_at(b);
        let between = before.chars().next_back().and_then(bracket).is_some_and(|c| after.starts_with(c));
        let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
        let same: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let n = self.put(at, &new);
        if self.auto_close && between {
            // The closing bracket gets a line of its own.
            self.put(at + n, &format!("\n{same}"));
        }
        n
    }

    fn typed(&mut self, c: char, at: usize, replaced: Option<(usize, String)>) -> usize {
        if let Some((_, old)) = replaced.filter(|r| r.0 == at)
            && let Some(close) = bracket(c).or_else(|| quotes(self.lang).contains(c).then_some(c))
        {
            let n = old.chars().count();
            self.put(at, &format!("{c}{old}{close}"));
            self.wrapped = Some((at + 1, at + 1 + n));
            return n + 1;
        }
        let b = ops::byte_of(self.text, at);
        if self.text[b..].starts_with(c)
            && let Some(i) = self.pairs.iter().position(|p| p.1 == at)
        {
            self.pairs.remove(i);
            return 1; // step over the one that is already there
        }
        let close = closing(self.text, b, c, self.lang);
        self.put(at, &c.to_string());
        if let Some(close) = close {
            let n = self.put(at + 1, &close);
            self.pairs.extend((0..n).map(|i| (at, at + 1 + i)));
        }
        1
    }
}

impl TextBuffer for Typing<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        self.text
    }

    fn insert_text(&mut self, text: &str, at: CharIndex) -> usize {
        let replaced = self.replaced.take();
        self.wrapped = None;
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some('\n'), None) => self.enter(at.0),
            (Some(c), None) if self.auto_close => self.typed(c, at.0, replaced),
            _ => self.put(at.0, text),
        }
    }

    fn delete_char_range(&mut self, r: Range<CharIndex>) {
        let (a, b) = (r.start.0, r.end.0);
        let bytes = ops::byte_of(self.text, a)..ops::byte_of(self.text, b);
        self.text.drain(bytes);
        self.wrapped = None;
        let gone = a..b;
        self.pairs.retain(|p| !gone.contains(&p.0) && !gone.contains(&p.1));
        for p in self.pairs.iter_mut() {
            p.0 -= if p.0 >= b { b - a } else { 0 };
            p.1 -= if p.1 >= b { b - a } else { 0 };
        }
    }

    fn delete_selected(&mut self, r: &CCursorRange) -> CCursor {
        let [a, b] = r.sorted_cursors();
        let old = (self.surround && a.index < b.index).then(|| (a.index.0, self.char_range(a.index..b.index).to_string()));
        let c = self.delete_selected_ccursor_range([a, b]);
        self.replaced = old;
        c
    }

    fn delete_previous_char(&mut self, c: CCursor) -> CCursor {
        let at = c.index.0;
        if at == 0 {
            return c;
        }
        // Right after the opening char, its unused partner goes too.
        let n = self.pairs.iter().filter(|p| p.0 + 1 == at).count();
        let empty = n > 0 && self.pairs.iter().any(|p| *p == (at - 1, at));
        self.delete_selected_ccursor_range([c - 1, if empty { c + n } else { c }])
    }

    fn replace_with(&mut self, text: &str) {
        self.pairs.clear();
        text.clone_into(self.text);
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Typing<'static>>()
    }
}

fn bracket(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// Quotes that come in pairs. A lone ' is a lifetime in Rust and an apostrophe in prose.
fn quotes(lang: &Lang) -> &'static str {
    match lang.id {
        "plaintext" | "rust" | "json" | "jsonc" => "\"",
        "markdown" => "\"`",
        "typescript" | "typescriptreact" | "javascript" | "javascriptreact" | "go" | "shellscript" | "ruby" | "php" => "\"'`",
        _ => "\"'",
    }
}

/// Letters that may stand right before a string, as in f"…".
fn string_prefix(lang: &Lang, word: &str, quote: char) -> bool {
    match lang.id {
        "python" => matches!(word.to_ascii_lowercase().as_str(), "r" | "b" | "f" | "u" | "t" | "br" | "rb" | "fr" | "rf" | "tr" | "rt"),
        "rust" => matches!(word, "b" | "r" | "c" | "br" | "cr"),
        "c" | "cpp" => matches!(word, "L" | "u" | "U" | "u8" | "R"),
        "typescript" | "typescriptreact" | "javascript" | "javascriptreact" => quote == '`',
        _ => false,
    }
}

/// What to add after `c` when it is typed at byte `at`.
fn closing(text: &str, at: usize, c: char, lang: &Lang) -> Option<String> {
    let (before, after) = text.split_at(at);
    // In front of a word the pair would most likely be in the way.
    if after.chars().next().is_some_and(|n| n == c || !(n.is_whitespace() || ";:.,=}])>`".contains(n))) {
        return None;
    }
    if let Some(close) = bracket(c) {
        return Some(close.to_string());
    }
    if !quotes(lang).contains(c) {
        return None;
    }
    let in_code = |before: &str| {
        if before.len() > MAX_CHECK {
            return true;
        }
        // A letter at the end shows what the next character would be part of.
        let spans = highlight::highlight(&format!("{before}a"), lang);
        !matches!(spans.last(), Some((_, Kind::Str | Kind::Comment)))
    };
    let triple = c.to_string().repeat(3);
    if lang.multiline.contains(&triple.as_str())
        && let Some(rest) = before.strip_suffix(&triple[1..])
        && !rest.ends_with(c)
        && in_code(rest)
    {
        return Some(triple);
    }
    let last = before.chars().next_back();
    if last == Some(c) || last == Some('\\') {
        return None;
    }
    let word = before.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("");
    if !word.is_empty() && !string_prefix(lang, word, c) {
        return None;
    }
    in_code(before).then(|| c.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Types into a file. `|` is the caret, `[[…]]` a selection, `<` is Backspace.
    fn run(file: &str, start: &str, keys: &str) -> String {
        let (mut text, mut range) = (start.replace('|', ""), None);
        if let (Some(a), Some(b)) = (start.find("[["), start.find("]]")) {
            text = start.replace("[[", "").replace("]]", "");
            range = Some((ops::char_of(start, a), ops::char_of(start, b) - 2));
        }
        let at = start.find('|').map(|b| ops::char_of(start, b)).unwrap_or(0);
        let mut c = range.map_or(CCursorRange::one(CCursor::new(at)), |(a, b)| CCursorRange::two(CCursor::new(a), CCursor::new(b)));
        let mut pairs = vec![];
        let mut t = Typing::new(&mut text, &mut pairs, Lang::for_path(Path::new(file), ""), "  ".into());
        for k in keys.chars() {
            let mut at = c.primary;
            if k == '<' {
                at = t.delete_previous_char(at);
            } else {
                at = t.delete_selected(&c);
                t.insert_text_at(&mut at, &k.to_string(), usize::MAX);
            }
            c = CCursorRange::one(at);
        }
        let (a, b) = t.wrapped.unwrap_or((c.primary.index.0, c.primary.index.0));
        let (x, y) = (ops::byte_of(&text, a), ops::byte_of(&text, b));
        if a == b { format!("{}|{}", &text[..x], &text[x..]) } else { format!("{}[[{}]]{}", &text[..x], &text[x..y], &text[y..]) }
    }

    #[test]
    fn closes_and_steps_over() {
        assert_eq!(run("a.ts", "|", "f("), "f(|)");
        assert_eq!(run("a.ts", "|", "f([{"), "f([{|}])");
        assert_eq!(run("a.ts", "|", "f(é)"), "f(é)|");
        assert_eq!(run("a.ts", "|", "f(g(1));"), "f(g(1));|");
        assert_eq!(run("a.ts", "|", "x = [\"a\", 'b', `c`];"), "x = [\"a\", 'b', `c`];|");
        // A bracket that was already there is not ours to skip.
        assert_eq!(run("a.ts", "f(g(1|)", ")"), "f(g(1)|)");
    }

    #[test]
    fn stays_out_of_the_way() {
        assert_eq!(run("a.ts", "|name", "("), "(|name");
        assert_eq!(run("a.ts", "|\"s\"", "("), "(|\"s\"");
        assert_eq!(run("a.md", "|", "don't \"x\""), "don't \"x\"|");
        assert_eq!(run("a.rs", "|", "&'a"), "&'a|");
        assert_eq!(run("a.py", "# it |", "'"), "# it '|");
        assert_eq!(run("a.py", "s = 'one |", "'"), "s = 'one '|");
        assert_eq!(run("a.ts", "s = \"a |\"", "'"), "s = \"a '|\"");
        assert_eq!(run("a.ts", "|", "\"\\\"\""), "\"\\\"\"|");
        assert_eq!(run("a.md", "|", "```"), "```|");
    }

    #[test]
    fn string_prefixes_and_triple_quotes() {
        assert_eq!(run("a.py", "|", "f\""), "f\"|\"");
        assert_eq!(run("a.py", "|", "\"\"\"Doc.\"\"\""), "\"\"\"Doc.\"\"\"|");
        assert_eq!(run("a.py", "|", "'''"), "'''|'''");
        assert_eq!(run("a.py", "\"\"\"Doc.|", "\"\"\""), "\"\"\"Doc.\"\"\"|");
        assert_eq!(run("a.ts", "|", "html`"), "html`|`");
    }

    #[test]
    fn backspace_removes_the_empty_pair() {
        assert_eq!(run("a.ts", "|", "f(<"), "f|");
        assert_eq!(run("a.ts", "|", "f([<"), "f(|)");
        assert_eq!(run("a.ts", "|", "f(x<<"), "f|");
        assert_eq!(run("a.ts", "f(|)", "<"), "f|)");
        assert_eq!(run("a.ts", "|", "<"), "|");
    }

    #[test]
    fn surrounds_the_selection() {
        assert_eq!(run("a.ts", "a [[bé c]] d", "("), "a ([[bé c]]) d");
        assert_eq!(run("a.ts", "[[b]]", "\""), "\"[[b]]\"");
        assert_eq!(run("a.ts", "[[b]]", "x"), "x|");
    }

    #[test]
    fn enter_between_brackets() {
        assert_eq!(run("a.ts", "|", "f() {\n"), "f() {\n  |\n}");
        assert_eq!(run("a.ts", "  if (a) {|}", "\n"), "  if (a) {\n    |\n  }");
        assert_eq!(run("a.ts", "  a|", "\n"), "  a\n  |");
    }

    #[test]
    fn multi_char_text_is_left_alone() {
        let (mut text, mut pairs) = (String::new(), vec![]);
        let mut t = Typing::new(&mut text, &mut pairs, Lang::plain(), "  ".into());
        assert_eq!(t.insert_text("f(\n", CharIndex(0)), 3);
        assert_eq!(text, "f(\n");
        assert!(pairs.is_empty());
    }
}
