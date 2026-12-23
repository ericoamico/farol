//! Text operations on (text, selection). Selections are char offsets (anchor, head).

pub type Sel = (usize, usize);

pub fn byte_of(text: &str, ch: usize) -> usize {
    text.char_indices().nth(ch).map_or(text.len(), |(i, _)| i)
}

pub fn char_of(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

fn bytes(text: &str, sel: Sel) -> (usize, usize) {
    (byte_of(text, sel.0.min(sel.1)), byte_of(text, sel.0.max(sel.1)))
}

/// Byte range of the full lines touched by the selection, without the last newline.
fn line_block(text: &str, sel: Sel) -> (usize, usize) {
    let (a, mut b) = bytes(text, sel);
    // A selection that ends at the start of a line doesn't include that line.
    if b > a && text[..b].ends_with('\n') {
        b -= 1;
    }
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let end = text[b..].find('\n').map_or(text.len(), |i| b + i);
    (start, end.max(start))
}

fn map_lines(text: &str, sel: Sel, f: impl Fn(&str) -> String) -> (String, Sel) {
    let (s, e) = line_block(text, sel);
    let block: Vec<String> = text[s..e].split('\n').map(&f).collect();
    let block = block.join("\n");
    let new = format!("{}{}{}", &text[..s], block, &text[e..]);
    let sel = if sel.0 == sel.1 {
        // Keep the caret on the same character of the line.
        let caret = byte_of(text, sel.0);
        let from_end = e - caret.min(e);
        let b = (s + block.len()).saturating_sub(from_end).max(s);
        let c = char_of(&new, b);
        (c, c)
    } else {
        (char_of(&new, s), char_of(&new, s + block.len()))
    };
    (new, sel)
}

pub fn indent(text: &str, sel: Sel, unit: &str) -> (String, Sel) {
    map_lines(text, sel, |l| if l.is_empty() && sel.0 != sel.1 { String::new() } else { format!("{unit}{l}") })
}

pub fn outdent(text: &str, sel: Sel, tab: usize) -> (String, Sel) {
    map_lines(text, sel, |l| {
        if let Some(r) = l.strip_prefix('\t') {
            return r.to_string();
        }
        let n = l.bytes().take(tab).take_while(|b| *b == b' ').count();
        l[n..].to_string()
    })
}

pub fn toggle_comment(text: &str, sel: Sel, line: Option<&str>, block: Option<(&str, &str)>) -> Option<(String, Sel)> {
    let (s, e) = line_block(text, sel);
    let lines: Vec<&str> = text[s..e].split('\n').collect();
    let blank = |l: &str| l.trim().is_empty();
    let only_blank = lines.iter().all(|l| blank(l));
    if let Some(m) = line {
        let all = !only_blank && lines.iter().filter(|l| !blank(l)).all(|l| l.trim_start().starts_with(m));
        if all {
            return Some(map_lines(text, sel, |l| {
                let ind = l.len() - l.trim_start().len();
                match l[ind..].strip_prefix(m) {
                    Some(r) => format!("{}{}", &l[..ind], r.strip_prefix(' ').unwrap_or(r)),
                    None => l.to_string(),
                }
            }));
        }
        let col = lines.iter().filter(|l| only_blank || !blank(l)).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
        return Some(map_lines(text, sel, |l| {
            if blank(l) && !only_blank { l.to_string() } else { format!("{}{m} {}", &l[..col], &l[col..]) }
        }));
    }
    let (open, close) = block?;
    let wrapped = lines.iter().filter(|l| !blank(l)).all(|l| l.trim().starts_with(open) && l.trim().ends_with(close) && l.trim().len() >= open.len() + close.len()) && !only_blank;
    Some(map_lines(text, sel, |l| {
        let t = l.trim();
        let ind = &l[..l.len() - l.trim_start().len()];
        if t.is_empty() {
            l.to_string()
        } else if wrapped {
            format!("{ind}{}", t[open.len()..t.len() - close.len()].trim())
        } else {
            format!("{ind}{open} {t} {close}")
        }
    }))
}

pub fn duplicate(text: &str, sel: Sel) -> (String, Sel) {
    if sel.0 != sel.1 {
        let (a, b) = bytes(text, sel);
        let n = sel.0.abs_diff(sel.1);
        let new = format!("{}{}{}", &text[..b], &text[a..b], &text[b..]);
        let end = sel.0.max(sel.1);
        return (new, (end, end + n));
    }
    let (s, e) = line_block(text, sel);
    let line = &text[s..e];
    let new = format!("{}\n{}{}", &text[..e], line, &text[e..]);
    let c = sel.0 + line.chars().count() + 1;
    (new, (c, c))
}

pub fn delete_lines(text: &str, sel: Sel) -> (String, Sel) {
    let (s, e) = line_block(text, sel);
    let (s2, e2) = if e < text.len() { (s, e + 1) } else { (s.saturating_sub(1), e) };
    let new = format!("{}{}", &text[..s2], &text[e2..]);
    let at = new[..s.min(new.len())].rfind('\n').map_or(0, |i| i + 1);
    let c = char_of(&new, if e < text.len() { s } else { at });
    (new, (c, c))
}

pub fn select_line(text: &str, sel: Sel) -> Sel {
    let (s, e) = line_block(text, sel);
    let e = if e < text.len() { e + 1 } else { e };
    // Pressing it again extends to the next line.
    let (a, b) = bytes(text, sel);
    if (a, b) == (s, e) && e < text.len() {
        let e = text[e..].find('\n').map_or(text.len(), |i| e + i + 1);
        return (char_of(text, s), char_of(text, e));
    }
    (char_of(text, s), char_of(text, e))
}

pub fn move_lines(text: &str, sel: Sel, up: bool) -> Option<(String, Sel)> {
    let (s, e) = line_block(text, sel);
    let block = &text[s..e];
    if up {
        if s == 0 {
            return None;
        }
        let ps = text[..s - 1].rfind('\n').map_or(0, |i| i + 1);
        let prev = &text[ps..s - 1];
        let d = prev.chars().count() + 1;
        Some((format!("{}{}\n{}{}", &text[..ps], block, prev, &text[e..]), (sel.0 - d, sel.1 - d)))
    } else {
        if e == text.len() {
            return None;
        }
        let ne = text[e + 1..].find('\n').map_or(text.len(), |i| e + 1 + i);
        let next = &text[e + 1..ne];
        let d = next.chars().count() + 1;
        let new = format!("{}{}\n{}{}", &text[..s], next, block, &text[ne..]);
        let max = new.chars().count();
        Some((new, ((sel.0 + d).min(max), (sel.1 + d).min(max))))
    }
}

/// What Enter should insert: a newline plus the right indentation.
pub fn newline_indent(text: &str, sel: Sel, unit: &str, lang: &str) -> String {
    let (a, _) = bytes(text, sel);
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[start..a];
    let ws: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let t = before.trim();
    let opens = t.ends_with(['{', '(', '['])
        || (matches!(lang, "python" | "yaml") && t.ends_with(':'))
        || (lang == "ruby"
            && (t.ends_with(" do") || t.ends_with('|') && t.contains(" do ")
                || ["def ", "class ", "module ", "if ", "unless ", "while ", "case "].iter().any(|k| t.starts_with(k))
                || matches!(t, "else" | "begin" | "ensure" | "rescue")))
        || (lang == "lua" && (t.ends_with(" then") || t.ends_with(" do") || t.contains("function")))
        || (lang == "shellscript" && (t.ends_with("then") || t.ends_with("do") || t == "else"));
    format!("\n{ws}{}", if opens { unit } else { "" })
}

/// Text to insert for Tab at a given column.
pub fn tab_text(text: &str, caret: usize, tab: usize, spaces: bool) -> String {
    if !spaces {
        return "\t".into();
    }
    let b = byte_of(text, caret);
    let start = text[..b].rfind('\n').map_or(0, |i| i + 1);
    let col = text[start..b].chars().count();
    " ".repeat(tab - col % tab)
}

/// Guess indentation from a file's contents: `Some((insert_spaces, size))`.
pub fn detect_indent(text: &str) -> Option<(bool, usize)> {
    let (mut tabs, mut widths, mut prev) = (0, [0usize; 9], 0usize);
    for l in text.lines().take(2000).filter(|l| !l.trim().is_empty()) {
        if l.starts_with('\t') {
            tabs += 1;
            continue;
        }
        let n = l.len() - l.trim_start_matches(' ').len();
        let d = n.abs_diff(prev);
        if (2..=8).contains(&d) {
            widths[d] += 1;
        }
        prev = n;
    }
    let (w, c) = widths.iter().enumerate().max_by_key(|(_, c)| **c)?;
    if tabs > *c {
        Some((false, 4))
    } else if *c > 0 && matches!(w, 2 | 3 | 4 | 8) {
        Some((true, w))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_toggle_both_ways() {
        let t = "fn a() {\n    é();\n\n    b();\n}";
        let sel = (9, 25);
        let (c, s) = toggle_comment(t, sel, Some("//"), None).unwrap();
        assert_eq!(c, "fn a() {\n    // é();\n\n    // b();\n}");
        assert_eq!(toggle_comment(&c, s, Some("//"), None).unwrap().0, t);
        let (h, s) = toggle_comment("  <b>", (3, 3), None, Some(("<!--", "-->"))).unwrap();
        assert_eq!(h, "  <!-- <b> -->");
        assert_eq!(toggle_comment(&h, s, None, Some(("<!--", "-->"))).unwrap().0, "  <b>");
    }

    #[test]
    fn caret_follows_text_when_commenting() {
        let (c, s) = toggle_comment("ab", (1, 1), Some("#"), None).unwrap();
        assert_eq!((c.as_str(), s), ("# ab", (3, 3)));
    }

    #[test]
    fn indent_outdent() {
        let (t, s) = indent("a\nb\n", (0, 3), "  ");
        assert_eq!(t, "  a\n  b\n");
        assert_eq!(outdent(&t, s, 2).0, "a\nb\n");
        assert_eq!(outdent("\ta", (2, 2), 4), ("a".into(), (1, 1)));
        assert_eq!(outdent(" a", (0, 0), 4), ("a".into(), (0, 0)));
    }

    #[test]
    fn lines() {
        assert_eq!(duplicate("é\nb", (0, 0)), ("é\né\nb".into(), (2, 2)));
        assert_eq!(duplicate("abc", (0, 2)), ("ababc".into(), (2, 4)));
        assert_eq!(delete_lines("a\nb\nc", (2, 2)), ("a\nc".into(), (2, 2)));
        assert_eq!(delete_lines("a\nb", (2, 2)), ("a".into(), (0, 0)));
        assert_eq!(delete_lines("a", (0, 0)), ("".into(), (0, 0)));
        assert_eq!(move_lines("a\nb\nc", (2, 2), true), Some(("b\na\nc".into(), (0, 0))));
        assert_eq!(move_lines("a\nb\nc", (2, 2), false), Some(("a\nc\nb".into(), (4, 4))));
        assert_eq!(move_lines("a\nb", (0, 0), true), None);
        assert_eq!(select_line("a\nb\nc", (0, 0)), (0, 2));
        assert_eq!(select_line("a\nb\nc", (0, 2)), (0, 4));
    }

    #[test]
    fn enter() {
        assert_eq!(newline_indent("  if x:", (7, 7), "    ", "python"), "\n      ");
        assert_eq!(newline_indent("  x", (3, 3), "    ", "python"), "\n  ");
        assert_eq!(newline_indent("def a", (5, 5), "  ", "ruby"), "\n  ");
    }

    #[test]
    fn detects() {
        assert_eq!(detect_indent("a\n  b\n    c\n  d\n"), Some((true, 2)));
        assert_eq!(detect_indent("a\n\tb\n"), Some((false, 4)));
        assert_eq!(detect_indent("a\nb\n"), None);
    }
}
