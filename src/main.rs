#![cfg_attr(windows, windows_subsystem = "windows")]

mod ai;
mod app;
mod commands;
mod document;
mod highlight;
mod lang;
mod list;
mod lsp;
mod ops;
mod pairs;
mod search;
mod servers;
mod settings;
mod terminal;
mod theme;
mod ui;

use std::path::PathBuf;

const HELP: &str = "Farol, an accessible code editor

Usage: farol [FOLDER] [FILE]...

  -h, --help     Show this help
  -V, --version  Show the version";

/// Takes the current folder out of the DLL search, so a DLL planted in a project is never loaded.
#[cfg(windows)]
fn harden() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetDllDirectoryW(path: *const u16) -> i32;
    }
    let empty = [0u16];
    unsafe { SetDllDirectoryW(empty.as_ptr()) };
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    harden();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Farol {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let paths: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Farol")
            .with_app_id("farol")
            .with_icon(icon)
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([560.0, 380.0]),
        ..Default::default()
    };
    eframe::run_native("Farol", options, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, paths)))))
}
