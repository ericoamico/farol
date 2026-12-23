//! A small, fast, single-pass tokenizer. It re-reads the whole file on every edit,
//! which takes about a millisecond per few thousand lines.

use crate::lang::Lang;
use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Comment,
    Str,
    Number,
    Keyword,
    Constant,
    Type,
    Function,
    Punct,
    Heading,
}

pub type Span = (Range<usize>, Kind);

/// Returns spans that cover `text` exactly, in order.
pub fn highlight(text: &str, lang: &Lang) -> Vec<Span> {
    let mut out = Out { spans: Vec::new() };
    match lang.id {
        "plaintext" => out.push(0..text.len(), Kind::Text),
        "markdown" => markdown(text, &mut out),
        "html" | "xml" => markup(text, &mut out),
        _ => code(text, lang, &mut out),
    }
    out.spans
}

struct Out {
    spans: Vec<Span>,
}

impl Out {
    fn push(&mut self, r: Range<usize>, k: Kind) {
        if r.is_empty() {
            return;
        }
        if let Some((last, lk)) = self.spans.last_mut()
            && *lk == k
            && last.end == r.start
        {
            last.end = r.end;
            return;
        }
        self.spans.push((r, k));
    }
}

/// End of a string starting at `i` (which points at `delim`).
fn string_end(b: &[u8], i: usize, delim: &str, multiline: bool) -> usize {
    let d = delim.as_bytes();
    let mut j = i + d.len();
    while j < b.len() {
        if b[j] == b'\\' {
            j += 2;
        } else if b[j..].starts_with(d) {
            return j + d.len();
        } else if b[j] == b'\n' && !multiline {
            return j;
        } else {
            j += 1;
        }
    }
    b.len()
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// Moves `i` forward to a char boundary (escapes may have skipped into one).
fn boundary(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn code(text: &str, lang: &Lang, out: &mut Out) {
    let keywords: HashSet<&str> = lang.keywords.split(' ').collect();
    let constants: HashSet<&str> = lang.constants.split(' ').collect();
    let b = text.as_bytes();
    let data = matches!(lang.id, "json" | "jsonc" | "yaml" | "toml" | "ini");
    let css = matches!(lang.id, "css" | "scss" | "less");
    let js = lang.id.starts_with("javascript") || lang.id.starts_with("typescript");
    let hash_needs_space = matches!(lang.id, "yaml" | "shellscript");
    let mut i = 0;
    let mut prev = b'\n'; // last significant byte, to tell a regex from a division
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            let s = i;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push(s..i, Kind::Text);
            continue;
        }
        let start = i;
        if let Some((open, close)) = lang.block_comment
            && b[i..].starts_with(open.as_bytes())
        {
            i = text[i + open.len()..].find(close).map_or(b.len(), |p| i + open.len() + p + close.len());
            out.push(start..i, Kind::Comment);
            continue;
        }
        if lang.line_comment.iter().any(|m| b[i..].starts_with(m.as_bytes()))
            && !(hash_needs_space && i > 0 && !b[i - 1].is_ascii_whitespace())
        {
            i = text[i..].find('\n').map_or(b.len(), |p| i + p);
            out.push(start..i, Kind::Comment);
            continue;
        }
        if let Some(d) = lang.multiline.iter().find(|d| b[i..].starts_with(d.as_bytes())) {
            i = boundary(text, string_end(b, i, d, true));
            out.push(start..i, data_key(text, i, data));
            prev = b'"';
            continue;
        }
        if lang.quotes.as_bytes().contains(&c) {
            i = boundary(text, string_end(b, i, &text[i..i + 1], false));
            out.push(start..i, data_key(text, i, data));
            prev = b'"';
            continue;
        }
        if lang.id == "rust" && c == b'\'' {
            // 'a' is a char, 'a is a lifetime
            let rest: Vec<char> = text[i + 1..].chars().take(2).collect();
            if rest.first() == Some(&'\\') || rest.get(1) == Some(&'\'') {
                i = boundary(text, string_end(b, i, "'", false));
                out.push(start..i, Kind::Str);
                continue;
            }
        }
        if js && c == b'/' && b"\n(,=:[!&|?{};".contains(&prev) && text[i + 1..].find('/').is_some() {
            let (mut j, mut class) = (i + 1, false);
            while j < b.len() && b[j] != b'\n' && (class || b[j] != b'/') {
                match b[j] {
                    b'\\' => j += 1,
                    b'[' => class = true,
                    b']' => class = false,
                    _ => {}
                }
                j += 1;
            }
            if j < b.len() && b[j] == b'/' {
                i = boundary(text, j + 1);
                out.push(start..i, Kind::Str);
                prev = b'"';
                continue;
            }
        }
        if c.is_ascii_digit() || (css && c == b'#' && b.get(i + 1).is_some_and(u8::is_ascii_hexdigit)) {
            i += 1;
            while i < b.len()
                && (is_ident(b[i])
                    || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
                    || (css && b[i] == b'%'))
            {
                i += 1;
            }
            out.push(start..i, Kind::Number);
            prev = b'0';
            continue;
        }
        let sigil = matches!(c, b'@' | b'#' | b'$' | b':') && b.get(i + 1).is_some_and(|n| is_ident(*n) && !n.is_ascii_digit());
        if is_ident(c) || (sigil && (c != b':' || lang.id == "ruby")) {
            i += 1;
            while i < b.len() && (is_ident(b[i]) || (css && b[i] == b'-')) {
                i += 1;
            }
            if lang.id == "ruby" && i < b.len() && matches!(b[i], b'?' | b'!') && b.get(i + 1) != Some(&b'=') {
                i += 1;
            }
            let word = &text[start..i];
            let next = b[i..].iter().find(|c| !matches!(c, b' ' | b'\t')).copied();
            let kind = if constants.contains(word) || (c == b':' && lang.id == "ruby") {
                Kind::Constant
            } else if keywords.contains(word) {
                Kind::Keyword
            } else if data && matches!(next, Some(b':') | Some(b'=')) || css && next == Some(b':') {
                Kind::Function
            } else if matches!(c, b'@' | b'#') {
                Kind::Type
            } else if b.get(i) == Some(&b'(') || (lang.id == "rust" && b.get(i) == Some(&b'!')) {
                Kind::Function
            } else if c.is_ascii_uppercase() && !data {
                if word.len() > 1 && word.bytes().all(|c| c.is_ascii_uppercase() || c == b'_' || c.is_ascii_digit()) {
                    Kind::Constant
                } else {
                    Kind::Type
                }
            } else {
                Kind::Text
            };
            out.push(start..i, kind);
            // After `return` a slash starts a regex; after a name it divides.
            prev = if kind == Kind::Keyword { b'(' } else { b'a' };
            continue;
        }
        i += 1;
        out.push(start..i, Kind::Punct);
        prev = c;
    }
}

/// In data files, a string followed by ":" is a key.
fn data_key(text: &str, end: usize, data: bool) -> Kind {
    if data && text[end..].trim_start_matches([' ', '\t']).starts_with(':') { Kind::Function } else { Kind::Str }
}

fn markup(text: &str, out: &mut Out) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if text[i..].starts_with("<!--") {
            let e = text[i..].find("-->").map_or(b.len(), |p| i + p + 3);
            out.push(i..e, Kind::Comment);
            i = e;
        } else if b[i] == b'<' && b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || b"/!?".contains(c)) {
            let mut s = i;
            i += 1;
            while i < b.len() && b"/!?".contains(&b[i]) {
                i += 1;
            }
            out.push(s..i, Kind::Punct);
            s = i;
            while i < b.len() && (is_ident(b[i]) || b"-:.".contains(&b[i])) {
                i += 1;
            }
            out.push(s..i, Kind::Keyword);
            while i < b.len() && b[i] != b'>' {
                s = i;
                if matches!(b[i], b'"' | b'\'') {
                    i = text[i + 1..].find(b[i] as char).map_or(b.len(), |p| i + p + 2);
                    out.push(s..i, Kind::Str);
                } else if is_ident(b[i]) {
                    while i < b.len() && (is_ident(b[i]) || b"-:.".contains(&b[i])) {
                        i += 1;
                    }
                    out.push(s..i, Kind::Function);
                } else {
                    i += 1;
                    out.push(s..i, Kind::Punct);
                }
            }
            if i < b.len() {
                out.push(i..i + 1, Kind::Punct);
                i += 1;
            }
        } else {
            let next = boundary(text, i + 1);
            let e = text[next..].find('<').map_or(b.len(), |p| next + p);
            out.push(i..e, Kind::Text);
            i = e;
        }
    }
}

fn markdown(text: &str, out: &mut Out) {
    let mut fence = false;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        let end = pos + line.len();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            out.push(pos..end, Kind::Punct);
        } else if fence {
            out.push(pos..end, Kind::Str);
        } else if t.starts_with('#') {
            out.push(pos..end, Kind::Heading);
        } else if t.starts_with('>') {
            out.push(pos..end, Kind::Comment);
        } else {
            let mut i = pos;
            while let Some(p) = text[i..end].find('`') {
                let a = i + p;
                let Some(q) = text[a + 1..end].find('`') else { break };
                out.push(i..a, Kind::Text);
                out.push(a..a + q + 2, Kind::Str);
                i = a + q + 2;
            }
            out.push(i..end, Kind::Text);
        }
        pos = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::LANGS;

    fn kinds(id: &str, text: &str) -> Vec<(String, Kind)> {
        let l = LANGS.iter().find(|l| l.id == id).unwrap();
        highlight(text, l).into_iter().map(|(r, k)| (text[r].to_string(), k)).collect()
    }

    #[test]
    fn covers_everything_in_every_language() {
        let nasty = "é \\é \"ab\\é\n'x 😀` /* unterminated <a é='😀' b> <!-- ``` \"\"\" # @é $ç :é 12.5px 'é' '\\";
        for l in LANGS {
            for cut in (0..=nasty.len()).filter(|i| nasty.is_char_boundary(*i)) {
                for t in [&nasty[..cut], &nasty[cut..]] {
                    let mut at = 0;
                    for (r, _) in highlight(t, l) {
                        assert_eq!(r.start, at, "{}", l.id);
                        assert!(t.is_char_boundary(r.end));
                        at = r.end;
                    }
                    assert_eq!(at, t.len(), "{}", l.id);
                }
            }
        }
    }

    #[test]
    fn typescript() {
        let k = kinds("typescript", "const x: Foo = bar(/a\\/b/, `t\n`); // hi");
        for want in [("const", Kind::Keyword), ("Foo", Kind::Type), ("bar", Kind::Function), ("/a\\/b/", Kind::Str), ("`t\n`", Kind::Str), ("// hi", Kind::Comment)] {
            assert!(k.contains(&(want.0.into(), want.1)), "{want:?} in {k:?}");
        }
    }

    #[test]
    fn division_is_not_a_regex() {
        assert!(!kinds("javascript", "a / b / c").iter().any(|(_, k)| *k == Kind::Str));
    }

    #[test]
    fn rust_lifetimes_and_python_docstrings() {
        assert!(!kinds("rust", "fn f<'a>(x: &'a str)").iter().any(|(_, k)| *k == Kind::Str));
        assert!(kinds("python", "\"\"\"a\nb\"\"\" x").contains(&("\"\"\"a\nb\"\"\"".into(), Kind::Str)));
    }
}
