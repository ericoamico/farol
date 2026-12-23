//! Finding text: inside one buffer, and across every file of the folder.

use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

impl Query {
    pub fn compile(&self) -> Result<Option<Regex>, String> {
        if self.text.is_empty() {
            return Ok(None);
        }
        let mut p = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        if self.word {
            p = format!(r"\b(?:{p})\b");
        }
        RegexBuilder::new(&p).case_insensitive(!self.case).multi_line(true).build().map(Some).map_err(|_| "Not a valid regular expression".into())
    }
}

/// Matches as char ranges. Empty matches are ignored.
pub fn find_all(text: &str, re: &Regex) -> Vec<(usize, usize)> {
    let (mut out, mut byte, mut ch) = (vec![], 0, 0);
    for m in re.find_iter(text).filter(|m| !m.is_empty()).take(100_000) {
        ch += text[byte..m.start()].chars().count();
        let n = m.as_str().chars().count();
        out.push((ch, ch + n));
        ch += n;
        byte = m.end();
    }
    out
}

/// A place in a file, with the line's text for display. Columns are chars.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub len: usize,
    pub text: String,
}

pub enum Found {
    Batch(u64, Vec<Place>),
    Done { generation: u64, files: usize, truncated: bool },
}

pub const MAX_RESULTS: usize = 5000;
const MAX_FILE: u64 = 5 << 20;

fn walker(root: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root).hidden(false).require_git(false).filter_entry(|e| e.file_name() != ".git").build()
}

pub fn list_files(root: &Path, limit: usize) -> Vec<PathBuf> {
    walker(root).flatten().filter(|e| e.file_type().is_some_and(|t| t.is_file())).take(limit).map(|e| e.into_path()).collect()
}

/// Searches in the background. `unsaved` holds the text of open, modified files.
/// Raising `current` above `generation` cancels.
pub fn in_folder(
    root: PathBuf,
    re: Regex,
    include: String,
    unsaved: HashMap<PathBuf, String>,
    current: Arc<AtomicU64>,
    generation: u64,
    send: impl Fn(Found) + Send + 'static,
) -> Result<(), String> {
    let mut ob = ignore::overrides::OverrideBuilder::new(&root);
    for g in include.split(',').map(str::trim).filter(|g| !g.is_empty()) {
        ob.add(g).map_err(|_| format!("Not a valid file pattern: {g}"))?;
    }
    let globs = ob.build().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let (mut total, mut files, mut truncated) = (0, 0, false);
        for e in walker(&root).flatten() {
            if current.load(Ordering::Relaxed) != generation {
                return;
            }
            let path = e.path();
            if !e.file_type().is_some_and(|t| t.is_file()) || globs.matched(path, false).is_ignore() {
                continue;
            }
            let text = match unsaved.get(path) {
                Some(t) => t.clone(),
                None => {
                    if e.metadata().is_ok_and(|m| m.len() > MAX_FILE) {
                        continue;
                    }
                    let Ok(b) = std::fs::read(path) else { continue };
                    if b[..b.len().min(8000)].contains(&0) {
                        continue; // binary
                    }
                    String::from_utf8_lossy(&b).replace("\r\n", "\n")
                }
            };
            let found = places(path, &text, &re, MAX_RESULTS - total);
            if !found.is_empty() {
                files += 1;
                total += found.len();
                send(Found::Batch(generation, found));
            }
            if total >= MAX_RESULTS {
                truncated = true;
                break;
            }
        }
        send(Found::Done { generation, files, truncated });
    });
    Ok(())
}

fn places(path: &Path, text: &str, re: &Regex, limit: usize) -> Vec<Place> {
    let (mut out, mut line, mut start) = (vec![], 0, 0);
    for m in re.find_iter(text).filter(|m| !m.is_empty()).take(limit) {
        while let Some(n) = text[start..m.start()].find('\n') {
            start += n + 1;
            line += 1;
        }
        let end = text[m.start()..].find('\n').map_or(text.len(), |i| m.start() + i);
        out.push(Place {
            path: path.to_path_buf(),
            line,
            col: text[start..m.start()].chars().count(),
            len: m.as_str().chars().count(),
            text: preview(&text[start..end]),
        });
    }
    out
}

pub fn preview(line: &str) -> String {
    line.trim().chars().take(240).map(|c| if c == '\t' { ' ' } else { c }).collect()
}

/// Subsequence match for pickers. Higher is better; `None` means no match.
pub fn fuzzy(needle: &str, hay: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    let h: Vec<char> = hay.chars().collect();
    let hl: Vec<char> = h.iter().map(|c| c.to_ascii_lowercase()).collect();
    let (mut score, mut at, mut prev) = (0, 0, usize::MAX);
    for n in needle.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_lowercase()) {
        let i = (at..hl.len()).find(|&i| hl[i] == n)?;
        let start = i == 0 || !h[i - 1].is_alphanumeric() || (h[i].is_uppercase() && h[i - 1].is_lowercase());
        score += if prev != usize::MAX && i == prev + 1 { 8 } else { 1 } + if start { 6 } else { 0 };
        prev = i;
        at = i + 1;
    }
    let (nl, hs): (String, String) = (needle.to_ascii_lowercase(), hl.iter().collect());
    if let Some(p) = hs.rfind(&nl) {
        score += 30 + if hs[..p].ends_with('/') || p == 0 { 20 } else { 0 };
    }
    Some(score * 4 - (h.len() / 4) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(t: &str) -> Query {
        Query { text: t.into(), ..Default::default() }
    }

    #[test]
    fn matches_are_char_offsets() {
        let re = q("b").compile().unwrap().unwrap();
        assert_eq!(find_all("éb\nB", &re), vec![(1, 2), (3, 4)]);
        let re = Query { case: true, word: true, ..q("B") }.compile().unwrap().unwrap();
        assert_eq!(find_all("bB B", &re), vec![(3, 4)]);
        assert!(Query { regex: true, ..q("(") }.compile().is_err());
        assert!(q("(").compile().is_ok());
    }

    #[test]
    fn folder_search_respects_gitignore_globs_and_unsaved_text() {
        let d = std::env::temp_dir().join(format!("farol-search-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        for (f, t) in [("a.ts", "x\n  needle é needle"), ("b.py", "needle"), ("sub/c.ts", "old"), ("no.log", "needle"), (".gitignore", "*.log")] {
            std::fs::write(d.join(f), t).unwrap();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let run = |glob: &str| {
            let tx = tx.clone();
            let unsaved = HashMap::from([(d.join("sub/c.ts"), "a needle".to_string())]);
            in_folder(d.clone(), q("NEEDLE").compile().unwrap().unwrap(), glob.into(), unsaved, Arc::new(AtomicU64::new(1)), 1, move |f| {
                let _ = tx.send(f);
            })
            .unwrap();
            let mut all = vec![];
            loop {
                match rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() {
                    Found::Batch(_, b) => all.extend(b),
                    Found::Done { .. } => return all,
                }
            }
        };
        assert_eq!(run("").len(), 4);
        let ts = run("*.ts");
        assert_eq!(ts.len(), 3);
        let second = ts.iter().filter(|p| p.path.ends_with("a.ts")).nth(1).unwrap();
        assert_eq!((second.line, second.col, second.len, second.text.as_str()), (1, 11, 6, "needle é needle"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn fuzzy_prefers_file_names() {
        assert!(fuzzy("app", "src/app.rs") > fuzzy("app", "src/a/p/p.rs"));
        assert!(fuzzy("xyz", "src/app.rs").is_none());
    }
}
