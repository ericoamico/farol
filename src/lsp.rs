//! Language server processes and the JSON-RPC plumbing. All protocol state lives on
//! the UI thread; background threads only move bytes.

use crate::servers::{self, ResolveError, ServerDef};
use crate::settings::LanguageServers;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

pub type Key = (&'static str, PathBuf);

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Looking for the server or downloading it, with what is going on.
    Preparing(String),
    Starting,
    Ready,
    /// There is no server to run, and why.
    Missing(String),
    Failed(String),
}

impl Status {
    pub fn text(&self, name: &str) -> String {
        match self {
            Status::Preparing(s) => s.clone(),
            Status::Starting => format!("Starting {name}…"),
            Status::Ready => format!("{name} is ready"),
            Status::Missing(s) => s.clone(),
            Status::Failed(s) => format!("{name}: {s}"),
        }
    }
}

enum Msg {
    Status(Status),
    Started(Child, Sender<Vec<u8>>),
    Json(Value),
    Log(String),
    Exited,
}

/// What we were asking for when a reply arrives.
#[derive(Clone, Debug)]
pub enum Ask {
    Initialize,
    Completion { path: PathBuf, seq: u64, explicit: bool },
    ResolveCompletion { path: PathBuf, before_line: usize },
    Hover { path: PathBuf, seq: u64, explicit: bool },
    Definition,
    References,
    Rename,
    Format { path: PathBuf, version: u64, save: bool },
    Symbols { path: PathBuf },
    Diagnostics { path: PathBuf },
}

pub enum Event {
    StatusChanged(Key),
    Ready(Key),
    Reply(Ask, Result<Value, String>),
    Diagnostics { path: PathBuf, items: Vec<Value> },
    ApplyEdit(Value),
    Message(String),
}

pub struct Server {
    pub def: &'static ServerDef,
    pub root: PathBuf,
    pub status: Status,
    pub progress: Option<String>,
    pub log: VecDeque<String>,
    generation: u64,
    child: Option<Child>,
    out: Option<Sender<Vec<u8>>>,
    pending: HashMap<i64, Ask>,
    caps: Value,
    opened: HashSet<PathBuf>,
    settings: Value,
    /// The latest diagnostics request of each file; replies to older ones are ignored.
    pulls: HashMap<PathBuf, i64>,
}

impl Server {
    fn send(&self, v: Value) {
        if let Some(out) = &self.out {
            let body = v.to_string();
            let _ = out.send(format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes());
        }
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub fn has(&self, capability: &str) -> bool {
        self.status == Status::Ready && !matches!(self.caps[capability], Value::Null | Value::Bool(false))
    }

    pub fn completion_resolves(&self) -> bool {
        self.caps["completionProvider"]["resolveProvider"] == true
    }

    pub fn trigger_chars(&self) -> String {
        self.caps["completionProvider"]["triggerCharacters"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Ask politely first; servers also watch our process id and exit on their own.
        self.send(json!({ "jsonrpc": "2.0", "id": -1, "method": "shutdown" }));
        self.notify("exit", Value::Null);
        if let Some(mut c) = self.child.take() {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                let _ = c.kill();
                let _ = c.wait();
            });
        }
    }
}

pub struct Lsp {
    pub servers: HashMap<Key, Server>,
    tx: Sender<(Key, u64, Msg)>,
    rx: Receiver<(Key, u64, Msg)>,
    wake: egui::Context,
    next_id: i64,
    generation: u64,
}

impl Lsp {
    pub fn new(wake: egui::Context) -> Self {
        let (tx, rx) = channel();
        Self { servers: HashMap::new(), tx, rx, wake, next_id: 1, generation: 0 }
    }

    /// Makes sure a server for this language is running or on its way.
    pub fn ensure(&mut self, lang: &str, root: &Path, cfg: &LanguageServers) -> Option<Key> {
        if !cfg.enabled {
            return None;
        }
        let def = servers::for_lang(lang)?;
        let over = cfg.servers.get(def.id);
        if over.is_some_and(|o| o.disabled) {
            return None;
        }
        let key = (def.id, root.to_path_buf());
        if self.servers.contains_key(&key) {
            return Some(key);
        }
        self.generation += 1;
        let generation = self.generation;
        self.servers.insert(
            key.clone(),
            Server {
                def,
                root: root.to_path_buf(),
                status: Status::Preparing(format!("Looking for {}…", def.name)),
                progress: None,
                log: VecDeque::new(),
                generation,
                child: None,
                out: None,
                pending: HashMap::new(),
                caps: Value::Null,
                opened: HashSet::new(),
                settings: over.map(|o| o.settings.clone()).unwrap_or_default(),
                pulls: HashMap::new(),
            },
        );
        let (tx, wake, k) = (self.tx.clone(), self.wake.clone(), key.clone());
        let (over, auto, root) = (over.cloned(), cfg.auto_download, root.to_path_buf());
        std::thread::spawn(move || {
            let post = |m: Msg| {
                let _ = tx.send((k.clone(), generation, m));
                wake.request_repaint();
            };
            let launch = match servers::resolve(def, over.as_ref(), auto, &root, &|s| post(Msg::Status(Status::Preparing(s)))) {
                Ok(l) => l,
                Err(ResolveError::NotInstalled(e)) => return post(Msg::Status(Status::Missing(e))),
                Err(ResolveError::Failed(e)) => return post(Msg::Status(Status::Failed(e))),
            };
            post(Msg::Log(format!("Starting {} {:?}", launch.program.display(), launch.args)));
            let mut cmd = launch.command();
            cmd.current_dir(&root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => return post(Msg::Status(Status::Failed(format!("could not start: {e}")))),
            };
            let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
            let (out_tx, out_rx) = channel::<Vec<u8>>();
            post(Msg::Started(child, out_tx));
            if let Some(mut stdin) = stdin {
                std::thread::spawn(move || {
                    while let Ok(b) = out_rx.recv() {
                        if stdin.write_all(&b).and_then(|_| stdin.flush()).is_err() {
                            break;
                        }
                    }
                });
            }
            if let Some(stderr) = stderr {
                let (tx, wake, k) = (tx.clone(), wake.clone(), k.clone());
                std::thread::spawn(move || {
                    for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                        let _ = tx.send((k.clone(), generation, Msg::Log(String::from_utf8_lossy(&line).trim_end().into())));
                        wake.request_repaint();
                    }
                });
            }
            if let Some(stdout) = stdout {
                let mut r = BufReader::new(stdout);
                while let Some(v) = read_message(&mut r) {
                    post(Msg::Json(v));
                }
            }
            post(Msg::Exited);
        });
        Some(key)
    }

    pub fn stop_all(&mut self) {
        self.servers.clear();
    }

    pub fn request(&mut self, key: &Key, method: &str, params: Value, ask: Ask) -> bool {
        let id = self.next_id;
        self.next_id += 1;
        let Some(s) = self.servers.get_mut(key) else { return false };
        s.pending.insert(id, ask);
        s.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        true
    }

    pub fn did_open(&mut self, key: &Key, path: &Path, lang: &str, version: u64, text: &str) {
        if let Some(s) = self.servers.get_mut(key)
            && s.status == Status::Ready
            && s.opened.insert(path.to_path_buf())
        {
            s.notify("textDocument/didOpen", json!({ "textDocument": { "uri": uri(path), "languageId": lang, "version": version, "text": text } }));
            self.pull_diagnostics(key, Some(path));
        }
    }

    /// Asks for diagnostics, for servers that wait to be asked instead of sending them.
    fn pull_diagnostics(&mut self, key: &Key, changed: Option<&Path>) {
        let Some(s) = self.servers.get(key).filter(|s| s.has("diagnosticProvider")) else { return };
        let provider = &s.caps["diagnosticProvider"];
        let all = changed.is_none() || provider["interFileDependencies"] == true;
        let id = provider["identifier"].clone();
        let paths: Vec<_> = s.opened.iter().filter(|p| all || Some(p.as_path()) == changed).cloned().collect();
        for path in paths {
            let mut params = json!({ "textDocument": { "uri": uri(&path) } });
            if !id.is_null() {
                params["identifier"] = id.clone();
            }
            let request = self.next_id;
            self.request(key, "textDocument/diagnostic", params, Ask::Diagnostics { path: path.clone() });
            if let Some(s) = self.servers.get_mut(key) {
                s.pulls.insert(path, request);
            }
        }
    }

    pub fn did_change(&mut self, key: &Key, path: &Path, version: u64, text: &str) {
        if let Some(s) = self.servers.get(key)
            && s.opened.contains(path)
        {
            s.notify("textDocument/didChange", json!({ "textDocument": { "uri": uri(path), "version": version }, "contentChanges": [{ "text": text }] }));
            self.pull_diagnostics(key, Some(path));
        }
    }

    pub fn did_save(&mut self, key: &Key, path: &Path, text: &str) {
        if let Some(s) = self.servers.get(key)
            && s.opened.contains(path)
        {
            s.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri(path) }, "text": text }));
        }
    }

    pub fn did_close(&mut self, key: &Key, path: &Path) {
        if let Some(s) = self.servers.get_mut(key)
            && s.opened.remove(path)
        {
            s.notify("textDocument/didClose", json!({ "textDocument": { "uri": uri(path) } }));
        }
    }

    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = vec![];
        while let Ok((key, generation, msg)) = self.rx.try_recv() {
            let Some(s) = self.servers.get_mut(&key).filter(|s| s.generation == generation) else {
                if let Msg::Started(mut c, _) = msg {
                    let _ = c.kill();
                }
                continue;
            };
            match msg {
                Msg::Status(st) => {
                    push_log(s, st.text(s.def.name));
                    s.status = st;
                    events.push(Event::StatusChanged(key));
                }
                Msg::Log(l) => push_log(s, l),
                Msg::Started(child, out) => {
                    s.child = Some(child);
                    s.out = Some(out);
                    s.status = Status::Starting;
                    let params = initialize_params(s);
                    events.push(Event::StatusChanged(key.clone()));
                    self.request(&key, "initialize", params, Ask::Initialize);
                }
                Msg::Exited => {
                    s.out = None;
                    s.opened.clear();
                    s.pending.clear();
                    let last = s.log.iter().rev().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
                    s.status = Status::Failed(format!("stopped unexpectedly. {last}"));
                    events.push(Event::StatusChanged(key));
                }
                Msg::Json(v) => {
                    let refresh = v["method"] == "workspace/diagnostic/refresh";
                    handle(s, key.clone(), v, &mut events);
                    if refresh {
                        self.pull_diagnostics(&key, None);
                    }
                }
            }
        }
        events
    }
}

fn push_log(s: &mut Server, line: String) {
    if s.log.len() >= 1000 {
        s.log.pop_front();
    }
    s.log.push_back(line);
}

fn handle(s: &mut Server, key: Key, v: Value, events: &mut Vec<Event>) {
    let method = v["method"].as_str();
    let id = v.get("id").filter(|i| !i.is_null());
    match (method, id) {
        (None, Some(id)) => {
            let Some(ask) = id.as_i64().and_then(|i| s.pending.remove(&i)) else { return };
            let result = match v.get("error") {
                Some(e) if !e.is_null() => Err(e["message"].as_str().unwrap_or("request failed").to_string()),
                _ => Ok(v["result"].clone()),
            };
            if let Ask::Initialize = ask {
                match result {
                    Ok(r) => {
                        s.caps = r["capabilities"].clone();
                        s.status = Status::Ready;
                        s.notify("initialized", json!({}));
                        if !s.settings.is_null() {
                            s.notify("workspace/didChangeConfiguration", json!({ "settings": s.settings }));
                        }
                        events.push(Event::Ready(key));
                    }
                    Err(e) => {
                        s.status = Status::Failed(e);
                        events.push(Event::StatusChanged(key));
                    }
                }
            } else if let Ask::Diagnostics { path } = ask {
                if s.pulls.get(&path).copied() == id.as_i64()
                    && let Ok(r) = result
                    && let Some(items) = r["items"].as_array()
                {
                    events.push(Event::Diagnostics { path, items: items.clone() });
                }
            } else {
                events.push(Event::Reply(ask, result));
            }
        }
        (Some(m), Some(id)) => {
            // The server is asking us something.
            let result = match m {
                "workspace/configuration" => {
                    let items = v["params"]["items"].as_array().cloned().unwrap_or_default();
                    items
                        .iter()
                        .map(|i| {
                            let section = i["section"].as_str().unwrap_or("");
                            section.split('.').filter(|p| !p.is_empty()).fold(s.settings.clone(), |a, p| a[p].clone())
                        })
                        .collect::<Value>()
                }
                "workspace/applyEdit" => {
                    events.push(Event::ApplyEdit(v["params"]["edit"].clone()));
                    json!({ "applied": true })
                }
                "workspace/workspaceFolders" => folders(&s.root),
                "client/registerCapability" | "client/unregisterCapability" | "window/workDoneProgress/create" | "window/showMessageRequest" => Value::Null,
                m if m.starts_with("workspace/") && m.ends_with("/refresh") => Value::Null,
                _ => {
                    s.send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not supported" } }));
                    return;
                }
            };
            s.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        }
        (Some(m), None) => {
            let p = &v["params"];
            match m {
                "textDocument/publishDiagnostics" => {
                    if let Some(path) = p["uri"].as_str().and_then(from_uri) {
                        events.push(Event::Diagnostics { path, items: p["diagnostics"].as_array().cloned().unwrap_or_default() });
                    }
                }
                "$/progress" => {
                    let val = &p["value"];
                    s.progress = match val["kind"].as_str() {
                        Some("end") => None,
                        _ => {
                            let t = val["title"].as_str().or(val["message"].as_str()).unwrap_or("Working");
                            Some(match val["percentage"].as_u64() {
                                Some(n) => format!("{t} {n}%"),
                                None => t.to_string(),
                            })
                        }
                    };
                }
                "window/logMessage" => push_log(s, p["message"].as_str().unwrap_or("").to_string()),
                "window/showMessage" => {
                    let t = p["message"].as_str().unwrap_or("").to_string();
                    push_log(s, t.clone());
                    if p["type"].as_u64().is_some_and(|t| t <= 2) {
                        events.push(Event::Message(format!("{}: {t}", s.def.name)));
                    }
                }
                _ => {}
            }
        }
        (None, None) => {}
    }
}

fn folders(root: &Path) -> Value {
    json!([{ "uri": uri(root), "name": root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }])
}

fn initialize_params(s: &Server) -> Value {
    json!({
        "processId": std::process::id(),
        "clientInfo": { "name": "Farol", "version": env!("CARGO_PKG_VERSION") },
        "rootUri": uri(&s.root),
        "rootPath": s.root,
        "workspaceFolders": folders(&s.root),
        "initializationOptions": servers::init_options(s.def),
        "capabilities": {
            "general": { "positionEncodings": ["utf-16"] },
            "window": { "workDoneProgress": true, "showMessage": {} },
            "workspace": {
                "diagnostics": { "refreshSupport": true },
                "applyEdit": true, "configuration": true, "workspaceFolders": true,
                "didChangeConfiguration": {}, "workspaceEdit": { "documentChanges": true }
            },
            "textDocument": {
                "synchronization": { "didSave": true },
                "publishDiagnostics": { "relatedInformation": false },
                "diagnostic": { "relatedDocumentSupport": false },
                "completion": {
                    "contextSupport": true,
                    "completionItem": {
                        "snippetSupport": false, "documentationFormat": ["plaintext", "markdown"],
                        "resolveSupport": { "properties": ["documentation", "detail", "additionalTextEdits"] }
                    }
                },
                "hover": { "contentFormat": ["plaintext", "markdown"] },
                "definition": { "linkSupport": true },
                "references": {},
                "rename": {},
                "formatting": {},
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true }
            }
        }
    })
}

fn read_message(r: &mut impl BufRead) -> Option<Value> {
    loop {
        let mut len = None;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let line = line.trim();
            if line.is_empty() {
                if len.is_some() {
                    break;
                }
                continue; // stray output before the header
            }
            if let Some((k, v)) = line.split_once(':')
                && k.eq_ignore_ascii_case("content-length")
            {
                len = v.trim().parse::<usize>().ok();
            }
        }
        let mut buf = vec![0; len?];
        r.read_exact(&mut buf).ok()?;
        if let Ok(v) = serde_json::from_slice(&buf) {
            return Some(v);
        }
    }
}

pub fn uri(p: &Path) -> String {
    url::Url::from_file_path(p).map(|u| u.to_string()).unwrap_or_default()
}

pub fn from_uri(u: &str) -> Option<PathBuf> {
    let p = url::Url::parse(u).ok()?.to_file_path().ok()?;
    Some(normalize(&p))
}

/// Servers disagree on the case of Windows drive letters.
pub fn normalize(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    if cfg!(windows) && b.len() > 1 && b[1] == b':' && b[0].is_ascii_lowercase() {
        return PathBuf::from(format!("{}{}", s[..1].to_ascii_uppercase(), &s[1..]));
    }
    p.to_path_buf()
}

/// Plain text from the many shapes hover and documentation come in.
pub fn markup_text(v: &Value) -> String {
    let raw = match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(markup_text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n"),
        Value::Object(o) => o.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
        _ => String::new(),
    };
    raw.lines()
        .filter(|l| !l.trim_start().starts_with("```") && l.trim() != "---")
        .map(|l| l.replace("&nbsp;", " ").replace("\\_", "_").replace("**", ""))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing() {
        let raw = b"noise\nContent-Length: 7\r\nContent-Type: x\r\n\r\n{\"a\":1}Content-Length: 2\r\n\r\n{}";
        let mut r = BufReader::new(&raw[..]);
        assert_eq!(read_message(&mut r).unwrap()["a"], 1);
        assert_eq!(read_message(&mut r).unwrap(), json!({}));
        assert!(read_message(&mut r).is_none());
    }

    #[test]
    #[cfg(unix)]
    fn uris() {
        let p = Path::new("/tmp/a b/ç.ts");
        assert_eq!(from_uri(&uri(p)).unwrap(), p);
    }

    #[test]
    fn hover_text() {
        assert_eq!(markup_text(&json!({ "kind": "markdown", "value": "```ts\nlet a\n```\n---\n**hi**" })), "let a\nhi");
        assert_eq!(markup_text(&json!(["a", { "language": "java", "value": "b" }])), "a\n\nb");
    }
}
