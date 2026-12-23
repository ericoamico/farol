//! Finds a language server for a file type, downloading it when it isn't installed.
//!
//! Order: command from settings, then PATH, then our own data folder, then download.
//! Nothing is ever installed system-wide.

use crate::settings::{ServerOverride, data_dir};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub enum Install {
    /// npm packages, and the script to run with Node.
    Npm { packages: &'static [&'static str], script: &'static str },
    /// The `clangd` wheel from PyPI, which is just the binary in a zip.
    Clangd,
    RustAnalyzer,
    Gem(&'static str),
    Go(&'static str),
    Jdtls,
    /// Used when present, never downloaded.
    PathOnly,
}

pub struct ServerDef {
    pub id: &'static str,
    pub name: &'static str,
    pub langs: &'static [&'static str],
    /// Program to look for on PATH.
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub install: Install,
}

const VSCODE_SERVERS: &[&str] = &["vscode-langservers-extracted@4"];

pub static SERVERS: &[ServerDef] = &[
    ServerDef {
        id: "typescript",
        name: "TypeScript Language Server",
        langs: &["typescript", "typescriptreact", "javascript", "javascriptreact"],
        program: "typescript-language-server",
        args: &["--stdio"],
        // TypeScript 7 no longer ships the tsserver this server drives.
        install: Install::Npm {
            packages: &["typescript-language-server@5", "typescript@5"],
            script: "typescript-language-server/lib/cli.mjs",
        },
    },
    ServerDef {
        id: "pyright",
        name: "Pyright",
        langs: &["python"],
        program: "pyright-langserver",
        args: &["--stdio"],
        install: Install::Npm { packages: &["pyright@1"], script: "pyright/langserver.index.js" },
    },
    ServerDef { id: "jdtls", name: "Eclipse JDT Language Server", langs: &["java"], program: "jdtls", args: &[], install: Install::Jdtls },
    ServerDef { id: "ruby-lsp", name: "Ruby LSP", langs: &["ruby"], program: "ruby-lsp", args: &[], install: Install::Gem("ruby-lsp") },
    ServerDef { id: "rust-analyzer", name: "rust-analyzer", langs: &["rust"], program: "rust-analyzer", args: &[], install: Install::RustAnalyzer },
    ServerDef { id: "gopls", name: "gopls", langs: &["go"], program: "gopls", args: &[], install: Install::Go("golang.org/x/tools/gopls@latest") },
    ServerDef { id: "clangd", name: "clangd", langs: &["c", "cpp"], program: "clangd", args: &[], install: Install::Clangd },
    ServerDef {
        id: "html",
        name: "HTML Language Server",
        langs: &["html"],
        program: "vscode-html-language-server",
        args: &["--stdio"],
        install: Install::Npm { packages: VSCODE_SERVERS, script: "vscode-langservers-extracted/bin/vscode-html-language-server" },
    },
    ServerDef {
        id: "css",
        name: "CSS Language Server",
        langs: &["css", "scss", "less"],
        program: "vscode-css-language-server",
        args: &["--stdio"],
        install: Install::Npm { packages: VSCODE_SERVERS, script: "vscode-langservers-extracted/bin/vscode-css-language-server" },
    },
    ServerDef {
        id: "json",
        name: "JSON Language Server",
        langs: &["json", "jsonc"],
        program: "vscode-json-language-server",
        args: &["--stdio"],
        install: Install::Npm { packages: VSCODE_SERVERS, script: "vscode-langservers-extracted/bin/vscode-json-language-server" },
    },
    ServerDef {
        id: "yaml",
        name: "YAML Language Server",
        langs: &["yaml"],
        program: "yaml-language-server",
        args: &["--stdio"],
        install: Install::Npm { packages: &["yaml-language-server@1"], script: "yaml-language-server/bin/yaml-language-server" },
    },
    ServerDef {
        id: "bash",
        name: "Bash Language Server",
        langs: &["shellscript"],
        program: "bash-language-server",
        args: &["start"],
        install: Install::Npm { packages: &["bash-language-server@5"], script: "bash-language-server/out/cli.js" },
    },
    ServerDef { id: "lua", name: "Lua Language Server", langs: &["lua"], program: "lua-language-server", args: &[], install: Install::PathOnly },
    ServerDef { id: "zls", name: "Zig Language Server", langs: &["zig"], program: "zls", args: &[], install: Install::PathOnly },
    ServerDef { id: "phpactor", name: "Phpactor", langs: &["php"], program: "phpactor", args: &["language-server"], install: Install::PathOnly },
    ServerDef { id: "csharp-ls", name: "csharp-ls", langs: &["csharp"], program: "csharp-ls", args: &[], install: Install::PathOnly },
    ServerDef { id: "kotlin", name: "Kotlin Language Server", langs: &["kotlin"], program: "kotlin-language-server", args: &[], install: Install::PathOnly },
];

pub fn for_lang(lang: &str) -> Option<&'static ServerDef> {
    SERVERS.iter().find(|s| s.langs.contains(&lang))
}

#[derive(Debug, Clone, Default)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(String, OsString)>,
}

impl Launch {
    fn new(program: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self { program: program.into(), args: args.iter().map(Into::into).collect(), env: vec![] }
    }
    pub fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args).envs(self.env.iter().map(|(k, v)| (k, v)));
        hide_console(&mut c);
        c
    }
}

/// Keeps a console window from flashing up on Windows.
fn hide_console(_c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _c.creation_flags(0x0800_0000);
    }
}

pub enum ResolveError {
    /// Nothing went wrong: there is just no server to run.
    NotInstalled(String),
    Failed(String),
}

impl From<String> for ResolveError {
    fn from(s: String) -> Self {
        ResolveError::Failed(s)
    }
}

type Progress<'a> = &'a dyn Fn(String);
type Res<T> = Result<T, String>;

/// One download at a time, so two servers never race to install the same thing.
static INSTALL_LOCK: Mutex<()> = Mutex::new(());

pub fn servers_dir() -> PathBuf {
    data_dir().join("servers")
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.into() }
}

pub fn resolve(def: &ServerDef, over: Option<&ServerOverride>, auto: bool, root: &Path, progress: Progress) -> Result<Launch, ResolveError> {
    if let Some([prog, args @ ..]) = over.map(|o| o.command.as_slice()) {
        let program = which::which(prog).map_err(|_| format!("the command in settings was not found: {prog}"))?;
        return Ok(Launch { program, args: args.iter().map(Into::into).collect(), env: vec![] });
    }
    if let Ok(p) = which::which(def.program) {
        // rustup leaves a rust-analyzer stub on PATH even when the component is missing.
        if def.id != "rust-analyzer" || run_ok(&p, &["--version"]) {
            return Ok(Launch::new(p, def.args));
        }
    }
    let lock = || INSTALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let may_install = |what: &str| -> Result<(), ResolveError> {
        if auto {
            Ok(())
        } else {
            Err(ResolveError::NotInstalled(format!("{what} is not installed and automatic downloads are off")))
        }
    };
    match def.install {
        Install::PathOnly => Err(ResolveError::NotInstalled(format!("Install {} and it will be used automatically", def.program))),
        Install::Npm { packages, script } => {
            let _g = lock();
            // Servers from the same package share one folder.
            let dir = servers_dir().join(if packages == VSCODE_SERVERS { "vscode-langservers" } else { def.id });
            let entry = dir.join("node_modules").join(script);
            let have_node = system_node().is_some() || managed_node().is_some();
            if !entry.exists() || !have_node {
                may_install(def.name)?;
            }
            let node = ensure_node(progress)?;
            if !entry.exists() {
                progress(format!("Downloading {}…", def.name));
                install_into(&dir, |tmp| {
                    let mut c = node.npm();
                    c.args(["install", "--no-audit", "--no-fund", "--ignore-scripts", "--loglevel=error", "--prefix"]).arg(tmp).args(packages);
                    run(c, "npm")
                })?;
            }
            let mut l = Launch::new(&node.node, &[]);
            l.args.push(entry.into());
            l.args.extend(def.args.iter().map(Into::into));
            Ok(l)
        }
        Install::Clangd => {
            let _g = lock();
            let dir = servers_dir().join(def.id);
            let bin = dir.join("clangd/data/bin").join(exe("clangd"));
            if !bin.exists() {
                may_install(def.name)?;
                progress(format!("Downloading {}…", def.name));
                let (url, sha) = pypi_wheel("clangd")?;
                let data = download(&url, Some(&sha), def.name, progress)?;
                install_into(&dir, |tmp| unzip(&data, tmp))?;
                make_executable(&bin)?;
            }
            Ok(Launch::new(bin, def.args))
        }
        Install::RustAnalyzer => {
            let _g = lock();
            let dir = servers_dir().join(def.id);
            let bin = dir.join(exe("rust-analyzer"));
            if bin.exists() {
                return Ok(Launch::new(bin, def.args));
            }
            may_install(def.name)?;
            if let Ok(rustup) = which::which("rustup") {
                progress("Adding rust-analyzer with rustup…".into());
                let mut c = Command::new(&rustup);
                c.args(["component", "add", "rust-analyzer"]).current_dir(root);
                if run(c, "rustup").is_ok() {
                    let mut c = Command::new(&rustup);
                    c.args(["which", "rust-analyzer"]).current_dir(root);
                    if let Ok(out) = run_output(c, "rustup") {
                        return Ok(Launch::new(out.trim(), def.args));
                    }
                }
            }
            progress(format!("Downloading {}…", def.name));
            let arch = std::env::consts::ARCH;
            let base = "https://github.com/rust-lang/rust-analyzer/releases/latest/download/rust-analyzer-";
            if cfg!(windows) {
                let data = download(&format!("{base}{arch}-pc-windows-msvc.zip"), None, def.name, progress)?;
                install_into(&dir, |tmp| unzip(&data, tmp))?;
            } else {
                let data = download(&format!("{base}{arch}-unknown-linux-gnu.gz"), None, def.name, progress)?;
                install_into(&dir, |tmp| {
                    let mut out = std::fs::File::create(tmp.join("rust-analyzer")).map_err(err)?;
                    std::io::copy(&mut flate2::read::GzDecoder::new(&data[..]), &mut out).map(|_| ()).map_err(err)
                })?;
                make_executable(&bin)?;
            }
            Ok(Launch::new(bin, def.args))
        }
        Install::Gem(gem) => {
            let _g = lock();
            let dir = servers_dir().join(def.id);
            let script = dir.join("bin").join(gem);
            let ruby = which::which("ruby").map_err(|_| {
                ResolveError::NotInstalled(if cfg!(windows) {
                    "Ruby is not installed. Install it from rubyinstaller.org and Ruby LSP will be set up automatically".into()
                } else {
                    "Ruby is not installed. Install ruby (and ruby-dev) and Ruby LSP will be set up automatically".into()
                })
            })?;
            if !script.exists() {
                may_install(def.name)?;
                progress(format!("Downloading {}…", def.name));
                let gem_cmd = which::which("gem").map_err(|_| "Ruby is installed but the gem command was not found".to_string())?;
                install_into(&dir, |tmp| {
                    let mut c = Command::new(&gem_cmd);
                    c.args(["install", gem, "--no-document", "--install-dir"]).arg(tmp).arg("--bindir").arg(tmp.join("bin"));
                    run(c, "gem install")
                })?;
            }
            let mut l = Launch::new(ruby, &[]);
            l.args.push(script.into());
            l.env.push(("GEM_HOME".into(), dir.clone().into()));
            l.env.push(("GEM_PATH".into(), dir.into()));
            Ok(l)
        }
        Install::Go(pkg) => {
            let _g = lock();
            let dir = servers_dir().join(def.id);
            let bin = dir.join(exe(def.program));
            if !bin.exists() {
                may_install(def.name)?;
                let go = which::which("go").map_err(|_| {
                    ResolveError::NotInstalled("Go is not installed. Install it from go.dev and gopls will be set up automatically".into())
                })?;
                progress(format!("Building {}…", def.name));
                install_into(&dir, |tmp| {
                    let mut c = Command::new(&go);
                    c.args(["install", pkg]).env("GOBIN", tmp).current_dir(tmp);
                    run(c, "go install")
                })?;
            }
            Ok(Launch::new(bin, def.args))
        }
        Install::Jdtls => {
            let _g = lock();
            let dir = servers_dir().join(def.id);
            let plugins = dir.join("plugins");
            if !plugins.exists() || find_java().is_none() {
                may_install(def.name)?;
            }
            let java = ensure_java(progress)?;
            if !plugins.exists() {
                progress(format!("Downloading {}…", def.name));
                let data = download(JDTLS_URL, Some(JDTLS_SHA256), def.name, progress)?;
                install_into(&dir, |tmp| untar(&data, tmp, 0))?;
            }
            let launcher = std::fs::read_dir(&plugins)
                .map_err(err)?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("org.eclipse.equinox.launcher_")))
                .ok_or("the Java server download is incomplete".to_string())?;
            let config = match (std::env::consts::OS, std::env::consts::ARCH) {
                ("windows", _) => "config_win",
                (_, "aarch64") => "config_linux_arm",
                _ => "config_linux",
            };
            // Each project gets its own index.
            let ws = data_dir().join("java-workspaces").join(&hex(&Sha256::digest(root.to_string_lossy().as_bytes()))[..16]);
            let mut l = Launch::new(
                java,
                &[
                    "-Declipse.application=org.eclipse.jdt.ls.core.id1",
                    "-Dosgi.bundles.defaultStartLevel=4",
                    "-Declipse.product=org.eclipse.jdt.ls.core.product",
                    "-Xmx1G",
                    "--add-modules=ALL-SYSTEM",
                    "--add-opens",
                    "java.base/java.util=ALL-UNNAMED",
                    "--add-opens",
                    "java.base/java.lang=ALL-UNNAMED",
                    "-jar",
                ],
            );
            l.args.extend([launcher.into(), "-configuration".into(), dir.join(config).into(), "-data".into(), OsString::from(ws)]);
            Ok(l)
        }
    }
}

/// Removes our copy of a server, so the next start downloads a fresh one.
pub fn uninstall(def: &ServerDef) {
    let _g = INSTALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let name = if matches!(def.install, Install::Npm { packages, .. } if packages == VSCODE_SERVERS) { "vscode-langservers" } else { def.id };
    let _ = std::fs::remove_dir_all(servers_dir().join(name));
}

/// Settings some servers need at start-up.
pub fn init_options(def: &ServerDef) -> Value {
    match def.id {
        "typescript" => {
            let bundled = servers_dir().join("typescript/node_modules/typescript/lib");
            if bundled.exists() { json!({ "tsserver": { "fallbackPath": bundled } }) } else { json!({}) }
        }
        "html" | "css" | "json" => json!({ "provideFormatter": true }),
        _ => json!({}),
    }
}

// ---------------------------------------------------------------- runtimes

struct Node {
    node: PathBuf,
    npm_js: Option<PathBuf>,
}

impl Node {
    fn npm(&self) -> Command {
        match &self.npm_js {
            Some(js) => {
                let mut c = Command::new(&self.node);
                c.arg(js);
                // npm runs `node` itself for some packages.
                if let (Some(bin), Some(path)) = (self.node.parent(), std::env::var_os("PATH")) {
                    let paths = std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&path));
                    if let Ok(p) = std::env::join_paths(paths) {
                        c.env("PATH", p);
                    }
                }
                c
            }
            None => Command::new(which::which("npm").unwrap_or_else(|_| "npm".into())),
        }
    }
}

fn system_node() -> Option<Node> {
    let node = which::which("node").ok()?;
    which::which("npm").ok()?;
    let mut c = Command::new(&node);
    c.arg("--version");
    let v = run_output(c, "node").ok()?;
    let major: u32 = v.trim().trim_start_matches('v').split('.').next()?.parse().ok()?;
    (major >= 20).then_some(Node { node, npm_js: None })
}

fn managed_node() -> Option<Node> {
    let dir = data_dir().join("runtimes/node");
    let (node, npm) = if cfg!(windows) {
        (dir.join("node.exe"), dir.join("node_modules/npm/bin/npm-cli.js"))
    } else {
        (dir.join("bin/node"), dir.join("lib/node_modules/npm/bin/npm-cli.js"))
    };
    (node.exists() && npm.exists()).then_some(Node { node, npm_js: Some(npm) })
}

fn arch() -> Res<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Ok("x64"),
        "aarch64" => Ok("arm64"),
        a => Err(format!("no download is available for {a} processors")),
    }
}

fn ensure_node(progress: Progress) -> Res<Node> {
    if let Some(n) = system_node().or_else(managed_node) {
        return Ok(n);
    }
    progress("Downloading Node.js…".into());
    let index: Value = serde_json::from_str(&get_text("https://nodejs.org/dist/index.json")?).map_err(err)?;
    let version = index
        .as_array()
        .and_then(|a| a.iter().find(|v| v["lts"].is_string()))
        .and_then(|v| v["version"].as_str())
        .ok_or("could not find a Node.js release")?
        .to_string();
    let file = if cfg!(windows) { format!("node-{version}-win-{}.zip", arch()?) } else { format!("node-{version}-linux-{}.tar.gz", arch()?) };
    let sums = get_text(&format!("https://nodejs.org/dist/{version}/SHASUMS256.txt"))?;
    let sha = sums
        .lines()
        .find_map(|l| l.split_once("  ").filter(|(_, f)| *f == file).map(|(s, _)| s))
        .ok_or("Node.js has no build for this computer")?;
    let data = download(&format!("https://nodejs.org/dist/{version}/{file}"), Some(sha), "Node.js", progress)?;
    install_into(&data_dir().join("runtimes/node"), |tmp| {
        if cfg!(windows) {
            unzip(&data, tmp)?;
            flatten(tmp)
        } else {
            untar(&data, tmp, 1)
        }
    })?;
    managed_node().ok_or("the Node.js download is incomplete".into())
}

/// A fixed release, because the newest ones need a Java that few people have installed.
const JDTLS_URL: &str = "https://download.eclipse.org/jdtls/milestones/1.60.0/jdt-language-server-1.60.0-202606262232.tar.gz";
const JDTLS_SHA256: &str = "e94c303d8198f977930803582738771fd18c52c5492878410bf222b1aa81ef1d";

/// The Java server needs Java 21 or newer to run (your projects can target older versions).
fn java_ok(p: &Path) -> bool {
    let mut c = Command::new(p);
    c.arg("-version").stdin(Stdio::null());
    hide_console(&mut c);
    let Ok(o) = c.output() else { return false };
    let text = String::from_utf8_lossy(&o.stderr).into_owned();
    text.split("version \"").nth(1).and_then(|v| v.split(['.', '"', '-']).next()).and_then(|v| v.parse::<u32>().ok()).is_some_and(|v| v >= 21)
}

fn find_java() -> Option<PathBuf> {
    let home = std::env::var_os("JAVA_HOME").map(|h| PathBuf::from(h).join("bin").join(exe("java")));
    home.into_iter()
        .chain(which::which("java").ok())
        .chain(Some(data_dir().join("runtimes/java/bin").join(exe("java"))))
        .find(|p| p.exists() && java_ok(p))
}

fn ensure_java(progress: Progress) -> Res<PathBuf> {
    if let Some(j) = find_java() {
        return Ok(j);
    }
    progress("Downloading Java 21…".into());
    let os = if cfg!(windows) { "windows" } else { "linux" };
    let api = format!(
        "https://api.adoptium.net/v3/assets/latest/21/hotspot?os={os}&architecture={}&image_type=jdk&vendor=eclipse",
        if arch()? == "x64" { "x64" } else { "aarch64" }
    );
    let v: Value = serde_json::from_str(&get_text(&api)?).map_err(err)?;
    let pkg = &v[0]["binary"]["package"];
    let (Some(link), Some(sha)) = (pkg["link"].as_str(), pkg["checksum"].as_str()) else {
        return Err("could not find a Java download".into());
    };
    let data = download(link, Some(sha), "Java 21", progress)?;
    install_into(&data_dir().join("runtimes/java"), |tmp| {
        if cfg!(windows) {
            unzip(&data, tmp)?;
            flatten(tmp)
        } else {
            untar(&data, tmp, 1)
        }
    })?;
    find_java().ok_or("the Java download is incomplete".into())
}

fn pypi_wheel(pkg: &str) -> Res<(String, String)> {
    let v: Value = serde_json::from_str(&get_text(&format!("https://pypi.org/pypi/{pkg}/json"))?).map_err(err)?;
    let tag = match (cfg!(windows), arch()?) {
        (true, "x64") => "win_amd64",
        (true, _) => "win_arm64",
        (false, "x64") => "_x86_64.whl",
        (false, _) => "_aarch64.whl",
    };
    v["urls"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|u| {
            let f = u["filename"].as_str().unwrap_or("");
            f.contains(tag) && (cfg!(windows) || f.contains("manylinux"))
        })
        .and_then(|u| Some((u["url"].as_str()?.to_string(), u["digests"]["sha256"].as_str()?.to_string())))
        .ok_or(format!("{pkg} has no build for this computer"))
}

// ---------------------------------------------------------------- helpers

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .user_agent("farol-editor")
        .build()
        .into()
}

fn net_err(url: &str, e: ureq::Error) -> String {
    let host = url.split('/').nth(2).unwrap_or(url);
    format!("could not download from {host}: {e}")
}

fn get_text(url: &str) -> Res<String> {
    agent().get(url).call().map_err(|e| net_err(url, e))?.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| net_err(url, e))
}

fn download(url: &str, sha256: Option<&str>, what: &str, progress: Progress) -> Res<Vec<u8>> {
    let res = agent().get(url).call().map_err(|e| net_err(url, e))?;
    let total: Option<u64> = res.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let mut reader = res.into_body().into_reader();
    let (mut data, mut buf, mut shown) = (Vec::new(), vec![0u8; 1 << 16], 0);
    loop {
        let n = reader.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(t) = total.filter(|t| *t > 0) {
            let pct = data.len() as u64 * 100 / t;
            if pct >= shown + 10 {
                shown = pct - pct % 10;
                progress(format!("Downloading {what}… {shown}%"));
            }
        }
    }
    if let Some(want) = sha256
        && !hex(&Sha256::digest(&data)).eq_ignore_ascii_case(want)
    {
        return Err(format!("the {what} download was damaged (its checksum does not match)"));
    }
    Ok(data)
}

/// Runs `f` on a temporary folder and only then moves it into place,
/// so an interrupted download never looks installed.
fn install_into(dir: &Path, f: impl FnOnce(&Path) -> Res<()>) -> Res<()> {
    let tmp = dir.with_extension("partial");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(err)?;
    let result = f(&tmp).and_then(|_| {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::rename(&tmp, dir).map_err(err)
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    result
}

fn unzip(data: &[u8], to: &Path) -> Res<()> {
    zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(err)?.extract(to).map_err(err)
}

fn untar(data: &[u8], to: &Path, strip: usize) -> Res<()> {
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(data));
    ar.set_preserve_permissions(true);
    for e in ar.entries().map_err(err)? {
        let mut e = e.map_err(err)?;
        let path: PathBuf = e.path().map_err(err)?.components().skip(strip).collect();
        if path.as_os_str().is_empty() || path.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
            continue;
        }
        let dest = to.join(path);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(err)?;
        }
        e.unpack(&dest).map_err(err)?;
    }
    Ok(())
}

/// Moves the contents of a single top-level folder up one level.
fn flatten(dir: &Path) -> Res<()> {
    let items: Vec<PathBuf> = std::fs::read_dir(dir).map_err(err)?.flatten().map(|e| e.path()).collect();
    if let [only] = items.as_slice()
        && only.is_dir()
    {
        for e in std::fs::read_dir(only).map_err(err)?.flatten() {
            std::fs::rename(e.path(), dir.join(e.file_name())).map_err(err)?;
        }
        let _ = std::fs::remove_dir(only);
    }
    Ok(())
}

fn make_executable(_p: &Path) -> Res<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(_p, std::fs::Permissions::from_mode(0o755)).map_err(err)?;
    }
    Ok(())
}

fn run_ok(p: &Path, args: &[&str]) -> bool {
    let mut c = Command::new(p);
    c.args(args);
    run_output(c, "").is_ok()
}

fn run(c: Command, what: &str) -> Res<()> {
    run_output(c, what).map(|_| ())
}

fn run_output(mut c: Command, what: &str) -> Res<String> {
    hide_console(&mut c);
    let o = c.stdin(Stdio::null()).output().map_err(|e| format!("could not run {what}: {e}"))?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    let text = String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr }).into_owned();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(6)..].join("\n");
    Err(format!("{what} failed: {tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_server_language_exists() {
        for s in SERVERS {
            for l in s.langs {
                assert!(crate::lang::LANGS.iter().any(|x| x.id == *l), "{l}");
            }
        }
    }

    #[test]
    fn failed_installs_leave_nothing_behind() {
        let d = std::env::temp_dir().join(format!("farol-test-{}", std::process::id())).join("x");
        assert!(install_into(&d, |t| { std::fs::write(t.join("a"), "a").unwrap(); Err("no".into()) }).is_err());
        assert!(!d.exists() && !d.with_extension("partial").exists());
        install_into(&d, |t| std::fs::write(t.join("a"), "a").map_err(err)).unwrap();
        assert!(d.join("a").exists());
        std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }

    /// Downloads and starts real servers. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn installs_real_servers() {
        let only = std::env::var("FAROL_SERVERS").unwrap_or_default();
        for s in SERVERS.iter().filter(|s| only.split(',').any(|o| o == s.id)) {
            match resolve(s, None, true, Path::new("."), &|p| println!("{}: {p}", s.id)) {
                Ok(l) => println!("{} -> {l:?}", s.id),
                Err(ResolveError::Failed(e) | ResolveError::NotInstalled(e)) => panic!("{}: {e}", s.id),
            }
        }
    }
}
