//! Everything on screen.

use crate::app::*;
use crate::commands::{Cmd, Combo};
use crate::document::{self, EditorArgs};
use crate::list::{List, Row};
use crate::lsp::Status;
use crate::search::Place;
use crate::servers::SERVERS;
use crate::settings::{AiProvider, ThemeName};
use crate::terminal;
use crate::theme::Theme;
use egui::accesskit::{Live, Role};
use egui::{Align, Align2, Button, CentralPanel, Context, FontFamily, FontId, Frame, Id, Key, Layout, Margin, Panel, Rect, Response, RichText, ScrollArea, TextEdit, Ui, WidgetInfo, pos2, vec2};
use std::path::PathBuf;

pub fn find_id() -> Id { Id::unique("find-query") }
pub fn search_id() -> Id { Id::unique("search-query") }
pub fn tree_id() -> Id { Id::unique("file-tree") }
fn open_id() -> Id { Id::unique("open-files") }
fn dock_list_id() -> Id { Id::unique("dock-list") }
fn settings_id() -> Id { Id::unique("settings-first") }
fn filter_id() -> Id { Id::unique("settings-filter") }
fn menu_id() -> Id { Id::unique("menu-first") }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Region { Sidebar, Main, Dock }

fn set_region(ctx: &Context, r: Region, rect: Option<Rect>) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(("region", r as u8)), rect));
}

pub fn focused_region(ctx: &Context) -> Option<Region> {
    let at = ctx.read_response(ctx.memory(|m| m.focused())?)?.rect.center();
    [Region::Sidebar, Region::Dock, Region::Main]
        .into_iter()
        .find(|r| ctx.data(|d| d.get_temp::<Option<Rect>>(Id::unique(("region", *r as u8)))).flatten().is_some_and(|x| x.contains(at)))
}

fn name(ui: &Ui, r: &Response, label: &str) {
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(label));
}

fn strong(s: impl Into<String>) -> RichText {
    RichText::new(s).family(bold())
}

/// A button that reads as chosen by more than its color.
fn tab(ui: &mut Ui, t: &Theme, label: &str, on: bool) -> Response {
    let text = if on { strong(label) } else { RichText::new(label).color(t.weak) };
    let r = ui.add(Button::new(text).fill(egui::Color32::TRANSPARENT).stroke(egui::Stroke::NONE));
    if on {
        ui.painter().hline(r.rect.x_range().shrink(8.0), r.rect.bottom() - 1.0, (2.5, t.accent));
    }
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, 4.0, (2.0, t.accent), egui::StrokeKind::Inside);
    }
    r.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, label));
    r
}

fn elide(ui: &Ui, rect: Rect, text: &str, font: FontId, color: egui::Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(0.0));
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let w = g.size().x;
    ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, color);
    w
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &Context, raw: &mut egui::RawInput) {
        self.filter_input(&mut raw.events);
    }

    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.update();
        if ctx.input(|i| i.viewport().close_requested()) && !self.may_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request_quit();
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.exists()).collect());
        for p in dropped {
            if p.is_dir() { self.request_folder(p) } else { self.open(&p, None); }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let title = match (self.doc(), &self.folder) {
            (Some(d), Some(f)) => format!("{}{} - {} - Farol", if d.dirty { "● " } else { "" }, d.title, short(f)),
            (Some(d), None) => format!("{}{} - Farol", if d.dirty { "● " } else { "" }, d.title),
            (None, Some(f)) => format!("{} - Farol", short(f)),
            _ => "Farol".into(),
        };
        let shown: Option<String> = ui.data(|d| d.get_temp(Id::unique("title")));
        if shown.as_ref() != Some(&title) {
            ui.data_mut(|d| d.insert_temp(Id::unique("title"), title.clone()));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
        }
        ui.ctx().accesskit_node_builder(egui::accesskit_root_id(), |n| n.set_label(title));
        let bar = Frame::new().fill(self.theme.panel).inner_margin(Margin::symmetric(8, 3));
        Panel::top("menu").frame(bar).show(ui, |ui| self.menu(ui));
        Panel::bottom("status").frame(bar).show(ui, |ui| self.status_bar(ui));
        if self.sidebar {
            let r = Panel::left("sidebar")
                .default_size(250.0)
                .size_range(160.0..=600.0)
                .frame(Frame::new().fill(self.theme.panel).inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 4 }))
                .show(ui, |ui| self.sidebar(ui));
            set_region(ui.ctx(), Region::Sidebar, Some(r.response.rect));
        } else {
            set_region(ui.ctx(), Region::Sidebar, None);
        }
        if let Some(d) = self.dock {
            let max = (ui.available_height() - 120.0).max(120.0);
            let r = Panel::bottom("dock")
                .resizable(true)
                .default_size(260.0)
                .size_range(110.0..=max)
                .frame(Frame::new().fill(self.theme.panel))
                .show(ui, |ui| self.dock_ui(ui, d));
            set_region(ui.ctx(), Region::Dock, Some(r.response.rect));
        } else {
            set_region(ui.ctx(), Region::Dock, None);
        }
        let r = CentralPanel::default().frame(Frame::new().fill(self.theme.bg)).show(ui, |ui| {
            if let Some(t) = self.settings_page {
                self.settings_ui(ui, t);
            } else if self.docs.is_empty() {
                self.welcome(ui);
            } else {
                self.editor(ui);
            }
        });
        set_region(ui.ctx(), Region::Main, Some(r.response.rect));
        self.picker_ui(ui.ctx());
        self.modal_ui(ui.ctx());
        self.move_focus(ui.ctx());
    }
}

impl App {
    /// Carries out a focus change once the target is on screen.
    fn move_focus(&mut self, ctx: &Context) {
        if self.modal.is_some() || self.picker.is_some() {
            return;
        }
        let Some(f) = self.focus.take() else { return };
        let settings = || match self.settings_page {
            Some(SettingsTab::Shortcuts) if self.settings_error.is_none() => filter_id(),
            _ => ctx.data(|d| d.get_temp(settings_id())).unwrap_or(settings_id()),
        };
        let id = match f {
            Focus::Editor => match self.doc() {
                _ if self.settings_page.is_some() => settings(),
                Some(d) => d.widget_id(),
                None => Id::unique("welcome-first"),
            },
            Focus::Files if self.folder.is_some() => tree_id(),
            Focus::Files => Id::unique("welcome-first"),
            Focus::Dock if self.dock == Some(Dock::Terminal) => terminal::widget_id(),
            Focus::Dock => dock_list_id(),
            Focus::Find => find_id(),
            Focus::SearchBox => search_id(),
            Focus::Menu => ctx.data(|d| d.get_temp(menu_id())).unwrap_or(menu_id()),
            Focus::Settings => settings(),
        };
        ctx.memory_mut(|m| m.request_focus(id));
        if matches!(f, Focus::Find | Focus::SearchBox) {
            // Select what's there so typing replaces it.
            let n = if f == Focus::Find { &self.find.query.text } else { &self.search.query.text }.chars().count();
            select_all(ctx, id, n);
        }
        ctx.request_repaint();
    }

    fn menu(&mut self, ui: &mut Ui) {
        const MENUS: &[(&str, &[&str])] = &[("File", &["File"]), ("Edit", &["Edit", "Find"]), ("Go", &["Go"]), ("Code", &["Code"]), ("Terminal", &["Terminal"]), ("View", &["View"]), ("Settings", &["Settings"])];
        egui::MenuBar::new().ui(ui, |ui| {
            for (i, (title, cats)) in MENUS.iter().enumerate() {
                let r = ui.menu_button(*title, |ui| {
                    ui.set_min_width(270.0);
                    for (n, cat) in cats.iter().enumerate() {
                        if n > 0 {
                            ui.separator();
                        }
                        for &c in Cmd::ALL.iter().filter(|c| c.category() == *cat) {
                            if c == Cmd::Quit {
                                self.recent_menu(ui);
                            }
                            let key = self.keymap.label(c);
                            if ui.add(Button::new(c.title()).shortcut_text(key)).clicked() {
                                self.queue.push(c);
                                ui.close();
                            }
                        }
                    }
                });
                if i == 0 {
                    let id = r.response.id;
                    ui.data_mut(|d| d.insert_temp(menu_id(), id));
                }
            }
        });
    }

    fn recent_menu(&mut self, ui: &mut Ui) {
        let recent: Vec<PathBuf> = self.session.recent_folders.iter().filter(|f| Some(*f) != self.folder.as_ref()).cloned().collect();
        ui.menu_button("Recent folders", |ui| {
            if recent.is_empty() {
                ui.label("None yet");
            }
            for f in recent {
                if ui.button(f.display().to_string()).clicked() {
                    self.request_folder(f);
                    ui.close();
                }
            }
        });
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(d) = self.doc() {
                let (l, c) = d.line_col(d.sel.1);
                let sel = d.sel.0.abs_diff(d.sel.1);
                let mut bits = vec![format!("Line {}, column {}", l + 1, c + 1)];
                if sel > 0 {
                    bits.push(format!("{sel} selected"));
                }
                bits.push(d.lang.name.into());
                bits.push(if d.insert_spaces { format!("{} spaces", d.tab_size) } else { "Tabs".into() });
                bits.push(format!("{} {}", d.encoding_name(), if d.crlf { "CRLF" } else { "LF" }));
                if self.settings.editor.tab_moves_focus {
                    bits.push("Tab moves focus".into());
                }
                for b in bits.iter().rev() {
                    ui.label(RichText::new(b).small().color(t.weak));
                }
            }
            if let Some(s) = self.server_key(self.active).and_then(|k| self.lsp.servers.get(&k)) {
                let text = match (&s.status, &s.progress) {
                    (Status::Ready, Some(p)) => p.clone(),
                    (Status::Ready, None) => s.def.name.into(),
                    (Status::Failed(_), _) => format!("{} failed", s.def.name),
                    (Status::Missing(_), _) => format!("{} not installed", s.def.name),
                    (st, _) => st.text(s.def.name),
                };
                let text: String = text.chars().take(48).collect();
                let col = if matches!(s.status, Status::Failed(_)) { t.error } else { t.weak };
                ui.label(RichText::new(text).small().color(col)).on_hover_text(s.status.text(s.def.name));
            }
            if self.settings.ai_completion.enabled {
                let (text, col) = match () {
                    _ if self.ai.is_paused() => ("AI paused", t.error),
                    _ if self.ai.running > 0 => ("AI working…", t.weak),
                    _ => ("AI on", t.weak),
                };
                let r = ui.label(RichText::new(text).small().color(col));
                if let Some(e) = &self.ai.told {
                    r.on_hover_text(e);
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // Repeating a message must still count as a change, hence the odd/even space.
                let live = format!("{}{}", self.status, if self.announced % 2 == 1 { "\u{a0}" } else { "" });
                let one_line = self.status.lines().next().unwrap_or("").to_string();
                let col = if self.status_error { t.error } else { t.text };
                let r = ui.add(egui::Label::new(RichText::new(one_line).small().color(col)).truncate());
                let urgent = self.status_error;
                ui.ctx().accesskit_node_builder(r.id, |n| {
                    n.set_role(Role::Status);
                    n.set_label(live.clone());
                    n.set_value(live);
                    n.set_live(if urgent { Live::Assertive } else { Live::Polite });
                });
            });
        });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let body = FontId::proportional(15.0);
        let row = 27.0;
        if !self.docs.is_empty() {
            ui.label(strong("Open"));
            let h = (self.docs.len() as f32 * row).min(ui.available_height() * 0.35).max(row);
            let mut close = None;
            let mut list = self.open_list.clone();
            let out = ui
                .allocate_ui(vec2(ui.available_width(), h), |ui| {
                    ui.set_height(h);
                    List { id: open_id(), label: "Open files", tree: false, count: self.docs.len(), row_height: row, theme: &t }.show(
                        ui,
                        &mut list,
                        |i| {
                            let d = &self.docs[i];
                            Row::new(format!("{}{}", d.title, if d.dirty { ", unsaved" } else { "" }))
                        },
                        |ui, i, r, _| {
                            let d = &self.docs[i];
                            let c = if i == self.active { t.text } else { t.weak };
                            let mut area = r.shrink2(vec2(12.0, 0.0));
                            if d.dirty {
                                ui.painter().circle_filled(pos2(area.right() - 4.0, r.center().y), 4.0, t.accent);
                                area.max.x -= 16.0;
                            }
                            let font = if i == self.active { FontId::new(15.0, bold()) } else { body.clone() };
                            elide(ui, area, &d.title, font, c);
                        },
                    )
                })
                .inner;
            self.open_list = list;
            for (i, r) in &out.rows {
                if r.middle_clicked() {
                    close = Some(*i);
                }
                r.context_menu(|ui| {
                    if ui.button("Close").clicked() {
                        close = Some(*i);
                        ui.close();
                    }
                });
            }
            if out.key == Some(Key::Delete) {
                close = Some(self.open_list.selected);
            }
            if let Some(i) = out.activated {
                self.switch(i);
                self.focus = Some(Focus::Editor);
            }
            if let Some(i) = close {
                self.close(i);
            }
            ui.add_space(8.0);
        }

        let Some(folder) = self.folder.clone() else {
            ui.label(RichText::new("No folder open").color(t.weak));
            if ui.button("Open folder…").clicked() {
                self.queue.push(Cmd::FolderOpen);
            }
            return;
        };
        ui.horizontal(|ui| {
            let dir = self.tree_target().unwrap_or(folder.clone());
            let font = egui::TextStyle::Button.resolve(ui.style());
            let text: f32 = ["New file", "New folder"].iter().map(|s| ui.fonts_mut(|f| f.layout_no_wrap(s.to_string(), font.clone(), t.weak)).size().x).sum();
            let buttons = text + 4.0 * ui.spacing().button_padding.x + 2.0 * ui.spacing().item_spacing.x + 4.0;
            let width = (ui.available_width() - buttons).max(20.0);
            ui.allocate_ui_with_layout(vec2(width, 24.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(width);
                ui.add(egui::Label::new(strong(short(&folder))).truncate()).on_hover_text(folder.display().to_string());
            });
            if ui.small_button("New file").clicked() {
                self.prompt("New file", "Name", String::new(), PromptAction::NewFile(dir.clone()));
            }
            if ui.small_button("New folder").clicked() {
                self.prompt("New folder", "Name", String::new(), PromptAction::NewFolder(dir));
            }
        });
        self.refresh_tree();
        let mut list = self.tree.list.clone();
        let current = self.doc().and_then(|d| d.path.clone());
        let out = List { id: tree_id(), label: &format!("Files in {}", short(&folder)), tree: true, count: self.tree.rows.len(), row_height: row, theme: &t }.show(
            ui,
            &mut list,
            |i| {
                let r = &self.tree.rows[i];
                let n = self.diags.get(&r.path).map_or(0, |d| d.iter().filter(|d| d.severity <= 2).count());
                let label = if n > 0 { format!("{}, {n} problems", r.name) } else { r.name.clone() };
                Row { label, level: r.level, expanded: r.dir.then(|| self.tree.expanded.contains(&r.path)) }
            },
            |ui, i, rect, _| {
                let r = &self.tree.rows[i];
                let x = rect.left() + 10.0 + r.level as f32 * 15.0;
                let y = rect.center().y;
                if r.dir {
                    let open = self.tree.expanded.contains(&r.path);
                    let p = if open { vec![pos2(x, y - 2.5), pos2(x + 9.0, y - 2.5), pos2(x + 4.5, y + 3.5)] } else { vec![pos2(x + 1.5, y - 4.5), pos2(x + 7.5, y), pos2(x + 1.5, y + 4.5)] };
                    ui.painter().add(egui::Shape::convex_polygon(p, t.weak, egui::Stroke::NONE));
                }
                let worst = self.diags.get(&r.path).and_then(|d| d.iter().map(|d| d.severity).filter(|s| *s <= 2).min());
                let mut area = Rect::from_min_max(pos2(x + 15.0, rect.top()), pos2(rect.right() - 6.0, rect.bottom()));
                if let Some(s) = worst {
                    document::severity_mark(ui.painter(), pos2(area.right() - 6.0, y), s, &t);
                    area.max.x -= 18.0;
                }
                let font = if Some(&r.path) == current.as_ref() { FontId::new(15.0, bold()) } else { body.clone() };
                elide(ui, area, &r.name, font, t.text);
            },
        );
        self.tree.list = list;
        let sel = |a: &App, i: usize| a.tree.rows.get(i).map(|r| (r.path.clone(), r.dir, r.name.clone(), r.level));
        for (i, r) in &out.rows {
            let Some((path, dir, name, _)) = sel(self, *i) else { continue };
            r.context_menu(|ui| {
                let parent = if dir { path.clone() } else { path.parent().map(Into::into).unwrap_or_default() };
                if ui.button("New file…").clicked() {
                    self.prompt("New file", "Name", String::new(), PromptAction::NewFile(parent.clone()));
                    ui.close();
                }
                if ui.button("New folder…").clicked() {
                    self.prompt("New folder", "Name", String::new(), PromptAction::NewFolder(parent));
                    ui.close();
                }
                if ui.button("Rename…").clicked() {
                    self.prompt("Rename", "New name", name, PromptAction::RenamePath(path.clone()));
                    ui.close();
                }
                if ui.button("Copy path").clicked() {
                    ui.copy_text(path.display().to_string());
                    ui.close();
                }
                if ui.button("Move to trash…").clicked() {
                    self.modal = Some(Modal::Delete(path));
                    ui.close();
                }
            });
        }
        let i = self.tree.list.selected;
        if let Some((path, dir, name, level)) = sel(self, i) {
            let open = self.tree.expanded.contains(&path);
            let fold = |a: &mut App| {
                a.toggle_dir(&path);
                a.say(format!("{name}, {}", if open { "collapsed" } else { "expanded" }));
            };
            match out.key {
                Some(Key::ArrowRight) if dir && !open => fold(self),
                Some(Key::ArrowRight) if dir => self.tree.list.select(i + 1),
                Some(Key::ArrowLeft) if dir && open => fold(self),
                Some(Key::ArrowLeft) => {
                    if let Some(p) = self.tree.rows[..i].iter().rposition(|r| r.level < level) {
                        self.tree.list.select(p);
                    }
                }
                Some(Key::Delete) => self.modal = Some(Modal::Delete(path.clone())),
                _ => {}
            }
            if let Some(a) = out.activated
                && let Some((path, dir, name, _)) = sel(self, a)
            {
                if dir {
                    let open = self.tree.expanded.contains(&path);
                    self.toggle_dir(&path);
                    self.say(format!("{name}, {}", if open { "collapsed" } else { "expanded" }));
                } else {
                    self.open(&path, None);
                }
            }
        }
    }

    fn welcome(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        Frame::new().inner_margin(40.0).show(ui, |ui| {
            ui.label(RichText::new("Farol").font(FontId::new(40.0, bold())));
            ui.label(RichText::new("Open a folder and start editing. Language support is set up the first time you open a file.").color(t.weak));
            ui.add_space(14.0);
            for (i, c) in [Cmd::FolderOpen, Cmd::FileOpen, Cmd::FileNew, Cmd::ToggleTerminal, Cmd::Settings, Cmd::Shortcuts].into_iter().enumerate() {
                let key = self.keymap.label(c);
                let b = Button::new(c.title()).shortcut_text(key).min_size(vec2(330.0, 34.0));
                let r = if i == 0 { ui.push_id("w", |ui| ui.add(b)).inner } else { ui.add(b) };
                if i == 0 {
                    let id = r.id;
                    // The first button is where the keyboard lands when nothing is open.
                    if ui.memory(|m| m.has_focus(Id::unique("welcome-first"))) {
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                }
                if r.clicked() {
                    self.queue.push(c);
                }
            }
            let recent: Vec<PathBuf> = self.session.recent_folders.iter().filter(|f| Some(*f) != self.folder.as_ref() && f.is_dir()).take(5).cloned().collect();
            if !recent.is_empty() {
                ui.add_space(14.0);
                ui.label(strong("Recent folders"));
                for f in recent {
                    if ui.link(f.display().to_string()).clicked() {
                        self.request_folder(f);
                    }
                }
            }
        });
    }

    fn editor(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let i = self.active;
        Frame::new().fill(t.bg).inner_margin(Margin::symmetric(14, 7)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let d = &self.docs[i];
                ui.label(strong(&d.title).size(17.0));
                if d.dirty {
                    ui.label(RichText::new("Unsaved").small().color(t.accent));
                }
                if d.read_only {
                    ui.label(RichText::new("Read only").small().color(t.weak));
                }
                let dir = d.path.as_ref().and_then(|p| p.parent()).map(|p| match &self.folder {
                    Some(f) => p.strip_prefix(f).unwrap_or(p).display().to_string(),
                    None => p.display().to_string(),
                });
                let (e, w) = self.doc_diags().iter().fold((0, 0), |(e, w), d| (e + (d.severity == 1) as usize, w + (d.severity == 2) as usize));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if e + w > 0 {
                        let s = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
                        let text = match (e, w) {
                            (e, 0) => s(e, "error"),
                            (0, w) => s(w, "warning"),
                            (e, w) => format!("{}, {}", s(e, "error"), s(w, "warning")),
                        };
                        if ui.small_button(RichText::new(text).color(t.severity(if e > 0 { 1 } else { 2 }))).clicked() {
                            self.queue.push(Cmd::Problems);
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if let Some(d) = dir.filter(|d| !d.is_empty()) {
                            ui.add(egui::Label::new(RichText::new(d).color(t.weak)).truncate());
                        }
                    });
                });
            });
        });
        if self.find.open {
            self.find_bar(ui);
        }
        let empty = vec![];
        let diags = self.docs[i].path.as_ref().and_then(|p| self.diags.get(p)).unwrap_or(&empty);
        let args = EditorArgs {
            theme: &t,
            cfg: &self.settings.editor,
            matches: if self.find.open { &self.find.matches } else { &[] },
            current_match: self.find.current,
            diags,
            ghost: self.ai.ghost.as_ref(),
        };
        let out = self.docs[i].show(ui, args);
        self.after_editor(&out);
        self.completion_ui(ui.ctx(), out.caret, out.focused);
        self.hover_ui(ui.ctx(), out.caret);
    }

    fn find_bar(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        Frame::new().fill(t.panel).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let r = ui.add(TextEdit::singleline(&mut self.find.query.text).id(find_id()).hint_text("Find in file").desired_width(260.0));
                name(ui, &r, "Find in file");
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    let back = ui.input(|i| i.modifiers.shift);
                    self.step_find(!back, false);
                    self.focus = Some(Focus::Find);
                }
                let mut changed = ui.checkbox(&mut self.find.query.case, "Match case").changed();
                changed |= ui.checkbox(&mut self.find.query.word, "Whole word").changed();
                changed |= ui.checkbox(&mut self.find.query.regex, "Regex").changed();
                if changed || r.changed() {
                    ui.ctx().request_repaint();
                }
                if ui.button("Previous").clicked() {
                    self.step_find(false, false);
                }
                if ui.button("Next").clicked() {
                    self.step_find(true, false);
                }
                if ui.button("Close").clicked() {
                    self.close_find();
                }
                let s = self.find_status();
                ui.label(RichText::new(s).color(if self.find.error.is_some() { t.error } else { t.weak }));
            });
            if self.find.replacing {
                ui.horizontal_wrapped(|ui| {
                    let r = ui.add(TextEdit::singleline(&mut self.find.replace).id(Id::unique("replace-with")).hint_text("Replace with").desired_width(260.0));
                    name(ui, &r, "Replace with");
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.replace(false);
                        r.request_focus();
                    }
                    if ui.button("Replace").clicked() {
                        self.replace(false);
                    }
                    if ui.button("Replace all").clicked() {
                        self.replace(true);
                    }
                });
            }
            let inside = ui.memory(|m| m.focused()).and_then(|f| ui.ctx().read_response(f)).is_some_and(|r| ui.min_rect().contains(r.rect.center()));
            let was: bool = ui.data(|d| d.get_temp(Id::unique("in-find"))).unwrap_or(false);
            // Escape drops focus before we see it, so remember where it was.
            if (inside || was) && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.close_find();
            }
            ui.data_mut(|d| d.insert_temp(Id::unique("in-find"), inside));
        });
    }

    /// The list of suggestions. The keyboard stays in the editor so typing narrows the list, while
    /// the chosen row is the editor's active item, which is where screen readers put their focus.
    fn completion_ui(&mut self, ctx: &Context, caret: Rect, focused: bool) {
        let (Some(c), Some(editor)) = (&self.completion, self.doc().map(|d| d.widget_id())) else { return };
        let t = &self.theme;
        let mut pick = None;
        const ROWS: usize = 9;
        let first = c.selected.saturating_sub(ROWS - 1);
        let h = 24.0;
        let n = c.shown.len().min(ROWS);
        let below = caret.bottom() + 6.0 + n as f32 * h + 16.0 < ctx.content_rect().bottom();
        let (pos, pivot) = if below { (caret.left_bottom() + vec2(-8.0, 4.0), Align2::LEFT_TOP) } else { (caret.left_top() + vec2(-8.0, -4.0), Align2::LEFT_BOTTOM) };
        egui::Area::new(Id::unique("completion")).order(egui::Order::Foreground).pivot(pivot).fixed_pos(pos).show(ctx, |ui| {
            Frame::popup(ui.style()).inner_margin(4.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let list = Id::unique("completion-list");
                let area = Rect::from_min_size(ui.cursor().min, vec2(460.0, n as f32 * h));
                ui.interact(area, list, egui::Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::ListBox, true, "Suggestions"));
                ui.ctx().accesskit_node_builder(list, |n| n.set_size_of_set(c.shown.len()));
                let mut rows = ui.new_child(egui::UiBuilder::new().id_salt(list).max_rect(area).accessibility_parent(list));
                ui.allocate_rect(area, egui::Sense::hover());
                let ui = &mut rows;
                for (row, &i) in c.shown.iter().enumerate().skip(first).take(ROWS) {
                    let it = &c.items[i];
                    let (rect, _) = ui.allocate_exact_size(vec2(460.0, h), egui::Sense::hover());
                    let r = ui.interact(rect, Id::unique(("completion", &it.label, &it.detail, it.kind, it.nth)), egui::Sense::CLICK);
                    if row == c.selected {
                        ui.painter().rect_filled(rect, 3.0, t.selection);
                        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, h)), 1.0, t.accent);
                    }
                    let left = Rect::from_min_max(rect.min + vec2(10.0, 0.0), pos2(rect.left() + 260.0, rect.bottom()));
                    elide(ui, left, &it.label, FontId::monospace(14.0), t.text);
                    let info = if it.detail.is_empty() { it.kind } else { &it.detail };
                    let right = Rect::from_min_max(pos2(rect.left() + 270.0, rect.top()), rect.max - vec2(8.0, 0.0));
                    elide(ui, right, info, FontId::proportional(13.0), if row == c.selected { t.text } else { t.weak });
                    r.widget_info(|| WidgetInfo::labeled(Role::ListBoxOption, true, it.spoken()));
                    ui.ctx().accesskit_node_builder(r.id, |n| {
                        n.set_selected(row == c.selected);
                        n.set_position_in_set(row); // from zero
                    });
                    if row == c.selected && c.entered && focused {
                        ui.ctx().accesskit_node_builder(editor, |n| n.set_active_descendant(r.id.accesskit_id()));
                    }
                    if r.clicked() {
                        pick = Some(row);
                    }
                }
            });
        });
        if pick.is_some() {
            self.accept_completion(pick);
        }
    }

    fn hover_ui(&mut self, ctx: &Context, caret: Rect) {
        let Some(h) = &self.hover else { return };
        let pos = if h.at_caret { caret.left_bottom() } else { ctx.pointer_hover_pos().unwrap_or(caret.left_bottom()) + vec2(0.0, 14.0) };
        let keep: Option<(usize, egui::Pos2)> = ctx.data(|d| d.get_temp(Id::unique("hover-pos")));
        let pos = match keep {
            Some((ch, p)) if ch == h.ch && !h.at_caret => p,
            _ => pos,
        };
        ctx.data_mut(|d| d.insert_temp(Id::unique("hover-pos"), (h.ch, pos)));
        egui::Area::new(Id::unique("hover")).order(egui::Order::Foreground).interactable(false).fixed_pos(pos + vec2(0.0, 4.0)).constrain(true).show(ctx, |ui| {
            Frame::popup(ui.style()).inner_margin(10.0).show(ui, |ui| {
                ui.set_max_width(560.0);
                let text: String = h.text.lines().take(18).collect::<Vec<_>>().join("\n");
                ui.label(RichText::new(text).font(FontId::new(14.0, FontFamily::Monospace)));
            });
        });
    }

    fn dock_ui(&mut self, ui: &mut Ui, d: Dock) {
        // Fill the panel, or it would shrink to fit its contents.
        ui.set_min_height(ui.available_height());
        let t = self.theme.clone();
        Frame::new().inner_margin(Margin { left: 8, right: 8, top: 4, bottom: 2 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let n = self.diags.values().flatten().filter(|d| d.severity <= 3).count();
                let problems = if n > 0 { format!("Problems ({n})") } else { "Problems".into() };
                let mut tabs = vec![(Dock::Terminal, "Terminal".to_string()), (Dock::Problems, problems), (Dock::Search, "Search".into())];
                if !self.refs.is_empty() {
                    tabs.push((Dock::References, "References".into()));
                }
                for (k, label) in tabs {
                    if tab(ui, &t, &label, d == k).clicked() {
                        if k == Dock::Terminal && self.terminals.is_empty() {
                            self.new_terminal();
                        } else {
                            self.dock = Some(k);
                            self.focus = Some(if k == Dock::Search { Focus::SearchBox } else { Focus::Dock });
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Hide").clicked() {
                        self.dock = None;
                        self.focus = Some(Focus::Editor);
                    }
                    if d == Dock::Terminal {
                        if ui.small_button("New").clicked() {
                            self.new_terminal();
                        }
                        if ui.small_button("Close").clicked() {
                            self.close_terminal(self.term_active);
                        }
                        if self.terminals.len() > 1 {
                            for i in (0..self.terminals.len()).rev() {
                                let label = format!("{} {}", i + 1, self.terminals[i].name);
                                if tab(ui, &t, &label, i == self.term_active).clicked() {
                                    self.term_active = i;
                                    self.focus = Some(Focus::Dock);
                                }
                            }
                        }
                    }
                });
            });
        });
        match d {
            Dock::Terminal => {
                let font = FontId::monospace(self.settings.terminal.font_size);
                let free = self.modal.is_none() && self.picker.is_none();
                if let Some(term) = self.terminals.get_mut(self.term_active) {
                    term.ui(ui, font, &t, free);
                }
            }
            Dock::Problems => self.problems_ui(ui),
            Dock::Search => self.search_ui(ui),
            Dock::References => {
                let (refs, mut st) = (std::mem::take(&mut self.refs), self.refs_list.clone());
                let hit = self.places_ui(ui, &refs, &mut st, "References");
                self.refs = refs;
                self.refs_list = st;
                if let Some(p) = hit {
                    self.jump(&p.path, p.line, p.col);
                }
            }
        }
    }

    fn rel(&self, p: &std::path::Path) -> String {
        self.folder.as_ref().and_then(|f| p.strip_prefix(f).ok()).unwrap_or(p).display().to_string()
    }

    fn problems_ui(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let v = self.problems();
        if v.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new("No problems found in open files").color(t.weak));
            });
        }
        let mut st = self.problems_list.clone();
        let out = Frame::new().inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
            List { id: dock_list_id(), label: "Problems", tree: false, count: v.len(), row_height: 26.0, theme: &t }.show(
                ui,
                &mut st,
                |i| {
                    let (p, d) = &v[i];
                    Row::new(format!("{}: {}. {}, line {}", d.kind(), d.message, self.rel(p), d.start.0 + 1))
                },
                |ui, i, r, _| {
                    let (p, d) = &v[i];
                    document::severity_mark(ui.painter(), pos2(r.left() + 16.0, r.center().y), d.severity, &t);
                    let place = format!("{}:{}", self.rel(p), d.start.0 + 1);
                    let split = r.right() - (r.width() * 0.35).min(320.0);
                    elide(ui, Rect::from_min_max(pos2(r.left() + 30.0, r.top()), pos2(split - 10.0, r.bottom())), &d.message.replace('\n', " "), FontId::proportional(15.0), t.text);
                    elide(ui, Rect::from_min_max(pos2(split, r.top()), r.max - vec2(8.0, 0.0)), &place, FontId::proportional(14.0), t.weak);
                },
            )
        });
        self.problems_list = st;
        if let Some((p, d)) = out.inner.activated.and_then(|i| v.get(i)) {
            // Columns are UTF-16 here; close enough to land on, then corrected below.
            self.jump(p, d.start.0, d.start.1);
            let i = self.active;
            let ch = self.docs[i].from_lsp(d.start.0, d.start.1);
            self.docs[i].select((ch, ch), true);
            let s = format!("{}, line {}: {}", d.kind(), d.start.0 + 1, d.message);
            self.say(s);
        }
    }

    fn search_ui(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        Frame::new().inner_margin(Margin::symmetric(16, 4)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let enter = |ui: &Ui, r: &Response| r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let r = ui.add(TextEdit::singleline(&mut self.search.query.text).id(search_id()).hint_text("Find in all files").desired_width(260.0));
                name(ui, &r, "Find in all files of the folder");
                let mut go = enter(ui, &r);
                if go {
                    r.request_focus();
                }
                let r = ui.add(TextEdit::singleline(&mut self.search.include).hint_text("Only in, such as *.ts, src/**").desired_width(210.0));
                name(ui, &r, "Only in files matching these patterns, separated by commas");
                go |= enter(ui, &r);
                ui.checkbox(&mut self.search.query.case, "Match case");
                ui.checkbox(&mut self.search.query.word, "Whole word");
                ui.checkbox(&mut self.search.query.regex, "Regex");
                go |= ui.button("Search").clicked();
                ui.add(egui::Label::new(RichText::new(&self.search.status).color(t.weak)).extend());
                if go {
                    self.run_search();
                }
            });
        });
        let (results, mut st) = (std::mem::take(&mut self.search.results), self.search.list.clone());
        let hit = self.places_ui(ui, &results, &mut st, "Search results");
        self.search.results = results;
        self.search.list = st;
        if let Some(p) = hit {
            self.jump(&p.path, p.line, p.col);
            if let Some(d) = self.docs.get_mut(self.active).filter(|d| d.path.as_ref() == Some(&p.path)) {
                let a = d.char_at(p.line, p.col);
                d.select((a, a + p.len), true);
            }
        }
    }

    fn places_ui(&self, ui: &mut Ui, v: &[Place], st: &mut crate::list::ListState, label: &str) -> Option<Place> {
        let t = &self.theme;
        let out = Frame::new().inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
            List { id: dock_list_id(), label, tree: false, count: v.len(), row_height: 25.0, theme: t }.show(
                ui,
                st,
                |i| Row::new(format!("{}. {}, line {}", v[i].text, self.rel(&v[i].path), v[i].line + 1)),
                |ui, i, r, _| {
                    let split = r.left() + (r.width() * 0.35).min(340.0);
                    let place = format!("{}:{}", self.rel(&v[i].path), v[i].line + 1);
                    elide(ui, Rect::from_min_max(r.min + vec2(12.0, 0.0), pos2(split - 10.0, r.bottom())), &place, FontId::proportional(14.0), t.weak);
                    elide(ui, Rect::from_min_max(pos2(split, r.top()), r.max - vec2(8.0, 0.0)), &v[i].text, FontId::monospace(14.0), t.text);
                },
            )
        });
        out.inner.activated.and_then(|i| v.get(i)).cloned()
    }

    fn picker_ui(&mut self, ctx: &Context) {
        let t = self.theme.clone();
        let Some(mut p) = self.picker.take() else { return };
        let (mut changed, mut pick) = (false, None);
        let area = egui::Area::new(Id::unique("picker-area")).anchor(Align2::CENTER_TOP, vec2(0.0, 60.0)).order(egui::Order::Foreground);
        let m = egui::Modal::new(Id::unique("picker")).area(area).show(ctx, |ui| {
            ui.set_width(620.0_f32.min(ctx.content_rect().width() - 40.0));
            ui.label(strong(p.title));
            let r = ui.add(TextEdit::singleline(&mut p.query).id(Id::unique("picker-query")).desired_width(f32::INFINITY).hint_text("Type to filter"));
            name(ui, &r, p.title);
            if std::mem::take(&mut p.fresh) || !r.has_focus() {
                r.request_focus();
            }
            if r.changed() {
                p.filter();
                changed = true;
            }
            let h = (p.shown.len() as f32 * 28.0).clamp(28.0, 392.0);
            ui.allocate_ui(vec2(ui.available_width(), h), |ui| {
                ui.set_height(h);
                if p.shown.is_empty() {
                    ui.label(RichText::new(if p.loading { "Loading…" } else { "No matches" }).color(t.weak));
                    return;
                }
                let (items, shown) = (&p.items, &p.shown);
                let out = List { id: Id::unique("picker-list"), label: p.title, tree: false, count: shown.len(), row_height: 28.0, theme: &t }.show(
                    ui,
                    &mut p.list,
                    |i| Row::new(format!("{} {}", items[shown[i]].label, items[shown[i]].detail)),
                    |ui, i, r, _| {
                        let it = &items[shown[i]];
                        let mut area = r.shrink2(vec2(12.0, 0.0));
                        if !it.detail.is_empty() {
                            let g = ui.fonts_mut(|f| f.layout_no_wrap(it.detail.clone(), FontId::proportional(14.0), t.weak));
                            area.max.x -= g.size().x + 12.0;
                            ui.painter().galley(pos2(area.right() + 12.0, r.center().y - g.size().y / 2.0), g, t.weak);
                        }
                        elide(ui, area, &it.label, FontId::proportional(15.0), t.text);
                    },
                );
                pick = out.activated;
            });
        });
        let close = m.should_close();
        self.picker = Some(p);
        if changed {
            self.say_pick();
        }
        if pick.is_some() {
            self.accept_pick(pick);
        } else if close {
            self.picker = None;
            self.focus = Some(Focus::Editor);
        }
    }

    fn modal_ui(&mut self, ctx: &Context) {
        let Some(mut m) = self.modal.take() else { return };
        let t = self.theme.clone();
        let primary = |s: &str| Button::new(strong(s).color(t.on_accent)).fill(t.accent);
        let first_time = {
            let k = Id::unique("modal-shown");
            let seen: bool = ctx.data(|d| d.get_temp(k)).unwrap_or(false);
            ctx.data_mut(|d| d.insert_temp(k, true));
            !seen
        };
        let mut done = false;
        let r = egui::Modal::new(Id::unique("modal")).show(ctx, |ui| {
            ui.set_width(440.0);
            match &mut m {
                Modal::Unsaved { docs, then } => {
                    let names: Vec<String> = self.docs.iter().filter(|d| docs.contains(&d.id)).map(|d| d.title.clone()).collect();
                    let title = if names.len() == 1 { format!("Save changes to {}?", names[0]) } else { format!("Save changes to {} files?", names.len()) };
                    ui.heading(&title);
                    if names.len() > 1 {
                        ui.label(names.join(", "));
                    }
                    ui.label(RichText::new("Changes you don't save are lost.").color(t.weak));
                    if first_time {
                        self.say(title);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let save = ui.add(primary("Save"));
                        if first_time {
                            save.request_focus();
                        }
                        if save.clicked() {
                            done = true;
                            let ok = docs.iter().all(|id| self.docs.iter().position(|d| d.id == *id).is_none_or(|i| self.save(i, false)));
                            if ok {
                                self.after_unsaved(docs, then);
                            }
                        }
                        if ui.button("Don't save").clicked() {
                            done = true;
                            self.after_unsaved(docs, then);
                        }
                        if ui.button("Cancel").clicked() {
                            done = true;
                        }
                    });
                }
                Modal::Overwrite { doc } => {
                    let i = self.docs.iter().position(|d| d.id == *doc);
                    let name = i.map(|i| self.docs[i].title.clone()).unwrap_or_default();
                    let title = format!("{name} was changed by another program");
                    ui.heading(&title);
                    ui.label("Replace it with your version, or load the version on disk? Loading can be undone.");
                    if first_time {
                        self.say(title);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let load = ui.add(primary("Load from disk"));
                        if first_time {
                            load.request_focus();
                        }
                        if load.clicked() {
                            done = true;
                            if let Some(i) = i
                                && let Err(e) = self.docs[i].reload()
                            {
                                self.fail(e);
                            }
                        }
                        if ui.button("Replace").clicked() {
                            done = true;
                            if let Some(i) = i {
                                self.save(i, true);
                            }
                        }
                        done |= ui.button("Cancel").clicked();
                    });
                }
                Modal::Delete(p) => {
                    let title = format!("Move {} to the trash?", short(p));
                    ui.heading(&title);
                    if first_time {
                        self.say(title);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let del = ui.add(primary("Move to trash"));
                        if first_time {
                            del.request_focus();
                        }
                        if del.clicked() {
                            done = true;
                            self.delete_path(p);
                        }
                        done |= ui.button("Cancel").clicked();
                    });
                }
                Modal::Prompt { title, label, value, action, error, fresh } => {
                    ui.heading(*title);
                    let l = ui.label(*label);
                    let id = Id::unique("prompt-value");
                    let e = ui.add(TextEdit::singleline(value).id(id).desired_width(f32::INFINITY)).labelled_by(l.id);
                    name(ui, &e, label);
                    if std::mem::take(fresh) {
                        e.request_focus();
                        // For a file name, leave the extension out of the selection.
                        let n = match action {
                            PromptAction::RenamePath(_) => value.rfind('.').filter(|i| *i > 0).unwrap_or(value.len()),
                            _ => value.len(),
                        };
                        select_all(ctx, id, value[..n].chars().count());
                        self.say(format!("{title}. {label}"));
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(t.error));
                    }
                    ui.add_space(8.0);
                    let mut ok = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        ok |= ui.add(primary("OK")).clicked();
                        done |= ui.button("Cancel").clicked();
                    });
                    if ok {
                        match self.answer(action.clone(), value) {
                            Ok(()) => done = true,
                            Err(x) => {
                                self.fail(x.clone());
                                *error = Some(x);
                                e.request_focus();
                            }
                        }
                    }
                }
            }
        });
        let done = done || r.should_close();
        if done {
            ctx.data_mut(|d| d.insert_temp(Id::unique("modal-shown"), false));
            self.focus.get_or_insert(Focus::Editor);
        } else if self.modal.is_none() {
            self.modal = Some(m);
        }
        // A new dialog opened by an answer must announce itself too.
        if done && self.modal.is_some() {
            ctx.request_repaint();
        }
    }

    fn after_unsaved(&mut self, docs: &[u64], then: &AfterClose) {
        match then {
            AfterClose::Nothing => docs.iter().for_each(|d| self.drop_doc(*d)),
            other => self.finish(other.clone()),
        }
    }

    // ------------------------------------------------------------ settings

    fn settings_ui(&mut self, ui: &mut Ui, on: SettingsTab) {
        let t = self.theme.clone();
        Frame::new().inner_margin(Margin { left: 32, right: 24, top: 18, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Settings");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        self.settings_page = None;
                        self.focus = Some(Focus::Editor);
                    }
                    let key = self.keymap.label(Cmd::SettingsJson);
                    if ui.add(Button::new("Edit settings.json").shortcut_text(key)).clicked() {
                        self.queue.push(Cmd::SettingsJson);
                    }
                });
            });
            ui.horizontal(|ui| {
                for (k, l) in [(SettingsTab::General, "General"), (SettingsTab::Servers, "Language servers"), (SettingsTab::Ai, "AI suggestions"), (SettingsTab::Shortcuts, "Keyboard shortcuts")] {
                    let r = tab(ui, &t, l, on == k);
                    if on == k {
                        ui.data_mut(|d| d.insert_temp(settings_id(), r.id));
                    }
                    if r.clicked() {
                        self.show_settings(k);
                    }
                }
            });
            ui.separator();
            if let Some(e) = self.settings_error.clone() {
                ui.label(RichText::new(format!("settings.json has a mistake: {e}")).color(t.error));
                ui.label("Fix the file to change settings here again.");
                return;
            }
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match on {
                SettingsTab::General => self.general_ui(ui),
                SettingsTab::Servers => self.servers_ui(ui),
                SettingsTab::Ai => self.ai_ui(ui),
                SettingsTab::Shortcuts => self.shortcuts_ui(ui),
            });
        });
        if self.modal.is_none() && self.picker.is_none() && self.capture.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) && self.queue.is_empty() {
            self.settings_page = None;
            self.focus = Some(Focus::Editor);
        }
    }

    fn general_ui(&mut self, ui: &mut Ui) {
        let mut s = self.settings.clone();
        let num = |ui: &mut Ui, label: &str, v: &mut f32, r: std::ops::RangeInclusive<f32>| {
            ui.horizontal(|ui| {
                let l = side_label(ui, 210.0, label);
                let r = ui.add(egui::DragValue::new(v).range(r).speed(0.2).min_decimals(0).max_decimals(1)).labelled_by(l.id);
                name(ui, &r, label);
            });
        };
        let int = |ui: &mut Ui, label: &str, v: &mut usize, r: std::ops::RangeInclusive<usize>| {
            ui.horizontal(|ui| {
                let l = side_label(ui, 210.0, label);
                let r = ui.add(egui::DragValue::new(v).range(r)).labelled_by(l.id);
                name(ui, &r, label);
            });
        };
        let head = |ui: &mut Ui, s: &str| {
            ui.add_space(12.0);
            ui.label(strong(s).size(17.0));
        };
        head(ui, "Appearance");
        ui.horizontal(|ui| {
            side_label(ui, 210.0, "Color theme");
            for n in ThemeName::ALL {
                ui.radio_value(&mut s.theme, n, n.label());
            }
        });
        let mut pct = s.zoom * 100.0;
        num(ui, "Zoom (%)", &mut pct, 50.0..=400.0);
        s.zoom = (pct / 10.0).round() / 10.0;
        head(ui, "Editor");
        num(ui, "Font size", &mut s.editor.font_size, 8.0..=72.0);
        text_setting(ui, "Font", "Atkinson Hyperlegible Mono", &mut s.editor.font_family);
        int(ui, "Tab size", &mut s.editor.tab_size, 1..=16);
        ui.checkbox(&mut s.editor.insert_spaces, "Indent with spaces");
        ui.checkbox(&mut s.editor.word_wrap, "Wrap long lines");
        ui.checkbox(&mut s.editor.line_numbers, "Show line numbers");
        ui.checkbox(&mut s.editor.auto_close_pairs, "Close brackets and quotes automatically");
        ui.checkbox(&mut s.editor.format_on_save, "Format on save");
        head(ui, "Terminal");
        num(ui, "Terminal font size", &mut s.terminal.font_size, 8.0..=72.0);
        text_setting(ui, "Shell", "System default", &mut s.terminal.shell);
        int(ui, "Lines of history", &mut s.terminal.scrollback_lines, 100..=100_000);
        head(ui, "Accessibility");
        ui.checkbox(&mut s.editor.tab_moves_focus, "Tab moves focus instead of indenting");
        ui.checkbox(&mut s.accessibility.announce_problems, "Announce errors and warnings when moving to their line");
        ui.checkbox(&mut s.accessibility.announce_terminal_output, "Announce new terminal output");
        ui.checkbox(&mut s.accessibility.announce_ai_suggestions, "Announce AI suggestions that appear while typing");
        ui.checkbox(&mut s.accessibility.reduce_motion, "Reduce motion");
        ui.add_space(20.0);
        if s != self.settings {
            self.settings = s;
            self.store_settings();
        }
    }

    fn servers_ui(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let mut s = self.settings.clone();
        ui.add_space(8.0);
        ui.checkbox(&mut s.language_servers.enabled, "Use language servers");
        ui.checkbox(&mut s.language_servers.auto_download, "Download missing language servers automatically");
        ui.label(RichText::new(format!("Downloads are kept in {}", crate::servers::servers_dir().display())).small().color(t.weak));
        ui.add_space(8.0);
        for d in SERVERS {
            let o = s.language_servers.servers.get(d.id).cloned().unwrap_or_default();
            let mut on = !o.disabled;
            ui.horizontal(|ui| {
                if ui.checkbox(&mut on, d.name).changed() {
                    let mut o = o;
                    o.disabled = !on;
                    if o == Default::default() { s.language_servers.servers.remove(d.id); } else { s.language_servers.servers.insert(d.id.into(), o); }
                }
                let langs: Vec<&str> = crate::lang::LANGS.iter().filter(|l| d.langs.contains(&l.id)).map(|l| l.name).collect();
                let state = self.lsp.servers.values().find(|x| x.def.id == d.id).map(|x| x.status.text(d.name));
                let text = state.unwrap_or_else(|| langs.join(", "));
                ui.add(egui::Label::new(RichText::new(text).small().color(t.weak)).truncate());
            });
        }
        ui.add_space(10.0);
        if ui.button("Restart, and reinstall any that failed").clicked() {
            self.queue.push(Cmd::RestartServer);
        }
        ui.add_space(20.0);
        if s != self.settings {
            self.settings = s;
            self.store_settings();
            self.restart_servers(false);
        }
    }

    fn ai_ui(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let mut s = self.settings.clone();
        let c = &mut s.ai_completion;
        let note = |ui: &mut Ui, s: String| ui.add(egui::Label::new(RichText::new(s).small().color(t.weak)).wrap());
        ui.add_space(8.0);
        ui.checkbox(&mut c.enabled, "Suggest code with AI");
        note(ui, "While this is on, the code around the cursor is sent to the service you choose, which may charge for it. Files that usually hold passwords or keys, such as .env, are not sent.".into());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            side_label(ui, 210.0, "Service");
            for p in AiProvider::ALL {
                if ui.radio_value(&mut c.provider, p, p.label()).changed() {
                    c.model.clear(); // each service has its own models
                    self.ai.draft.clear();
                }
            }
        });
        let p = c.provider;
        if p == AiProvider::Custom {
            text_setting(ui, "Address", "http://localhost:11434/v1", &mut c.url);
            note(ui, "Any service with an OpenAI-style chat API, such as Ollama, OpenRouter or Mistral. Services on your own computer usually need no key.".into());
        }
        let mut key = None;
        ui.horizontal(|ui| {
            let l = side_label(ui, 210.0, "API key");
            let saved = self.ai.keys.saved(p);
            let hint = if saved { "Saved. Type to replace it" } else { "Paste your key" };
            let r = ui.add(TextEdit::singleline(&mut self.ai.draft).password(true).hint_text(hint).desired_width(260.0)).labelled_by(l.id);
            name(ui, &r, if saved { "API key, saved" } else { "API key" });
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (ui.button("Save key").clicked() || enter) && !self.ai.draft.trim().is_empty() {
                key = Some(std::mem::take(&mut self.ai.draft));
            }
            if saved && ui.button("Remove key").clicked() {
                key = Some(String::new());
            }
        });
        if !self.ai.keys.saved(p)
            && let Some(v) = p.env_var()
        {
            note(ui, if self.ai.keys.get(p).is_some() { format!("Using the key in the {v} environment variable.") } else { format!("The {v} environment variable also works.") });
        }
        note(ui, format!("Keys are kept as plain text in {}.", crate::ai::keys_path().display()));
        text_setting(ui, "Model", if p == AiProvider::Custom { "Name of the model" } else { p.default_model() }, &mut c.model);
        ui.add_space(8.0);
        ui.checkbox(&mut c.automatic, "Suggest when I pause typing");
        ui.horizontal(|ui| {
            let l = side_label(ui, 210.0, "Pause (milliseconds)");
            let r = ui.add(egui::DragValue::new(&mut c.delay_ms).range(100..=5000)).labelled_by(l.id);
            name(ui, &r, "Pause (milliseconds)");
        });
        ui.checkbox(&mut c.open_files, "Also send the start of other open files in the same language");
        ui.checkbox(&mut s.accessibility.announce_ai_suggestions, "Announce suggestions that appear while typing");
        let label = |c| self.keymap.label(c);
        note(ui, format!("Tab or {} inserts the suggestion and Escape dismisses it. {} asks for one, or reads all of the one shown.", label(Cmd::AiAccept), label(Cmd::AiComplete)));
        ui.add_space(10.0);
        let test = ui.button("Test connection").clicked();
        ui.add_space(20.0);
        if s != self.settings {
            self.settings = s;
            self.ai.dismiss();
            self.store_settings();
        }
        if let Some(k) = key {
            match self.ai.keys.set(p, &k) {
                Ok(()) => {
                    (self.ai.paused, self.ai.told) = (None, None);
                    self.say(if k.is_empty() { "Key removed" } else { "Key saved" });
                }
                Err(e) => self.fail(format!("Could not save the key: {e}")),
            }
        }
        if test {
            self.test_ai();
        }
    }

    fn shortcuts_ui(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let r = ui.add(TextEdit::singleline(&mut self.shortcut_filter).id(filter_id()).hint_text("Filter commands or keys").desired_width(300.0));
            name(ui, &r, "Filter commands or keys");
            if ui.button("Reset all to defaults").clicked() {
                self.settings.keybindings.clear();
                self.store_settings();
                self.say("All shortcuts reset");
            }
        });
        ui.label(RichText::new("Copy, cut, paste and select all always use the system keys. In the terminal, only shortcuts that don't clash with the shell are active.").small().color(t.weak));
        let f = self.shortcut_filter.to_lowercase();
        let mut last = "";
        for &c in Cmd::ALL {
            let key = self.keymap.label(c);
            if !f.is_empty() && !format!("{} {} {}", c.category(), c.title(), key).to_lowercase().contains(&f) {
                continue;
            }
            if c.category() != last {
                last = c.category();
                ui.add_space(10.0);
                ui.label(strong(last).size(17.0));
            }
            ui.horizontal(|ui| {
                let wide = (ui.available_width() - 330.0).clamp(120.0, 330.0);
                side_label(ui, wide, c.title()).on_hover_text(c.id());
                let waiting = self.capture == Some(c);
                let label = if waiting { "Press the new keys, or Escape" } else if key.is_empty() { "Not set" } else { &key };
                let b = Button::new(if waiting { strong(label).color(t.on_accent) } else { RichText::new(label) }).min_size(vec2(150.0, 28.0));
                let r = ui.add(if waiting { b.fill(t.accent) } else { b });
                name(ui, &r, &format!("{}: {label}. Change shortcut", c.title()));
                if r.clicked() {
                    self.capture = Some(c);
                    self.say(format!("Press the new keys for {}, or Escape to cancel", c.title()));
                }
                if !key.is_empty() {
                    let r = ui.small_button("Remove");
                    name(ui, &r, &format!("Remove shortcut of {}", c.title()));
                    if r.clicked() {
                        self.set_binding(c, String::new());
                        self.store_settings();
                        self.say(format!("{} has no shortcut now", c.title()));
                    }
                }
                let default = Combo::parse(c.default_key()).map(|c| c.to_string()).unwrap_or_default();
                if key != default {
                    let r = ui.small_button("Reset");
                    name(ui, &r, &format!("Reset shortcut of {}", c.title()));
                    if r.clicked() {
                        self.reset_binding(c);
                    }
                }
            });
        }
        ui.add_space(20.0);
    }
}

/// A text setting, applied when leaving the field.
fn text_setting(ui: &mut Ui, label: &str, hint: &str, v: &mut String) {
    ui.horizontal(|ui| {
        let l = side_label(ui, 210.0, label);
        let id = Id::unique(("setting", label));
        let mut draft = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| v.clone());
        let r = ui.add(TextEdit::singleline(&mut draft).hint_text(hint).desired_width(260.0)).labelled_by(l.id);
        name(ui, &r, label);
        // Applied when leaving the field, not on every letter.
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, draft));
        } else {
            if r.lost_focus() {
                *v = draft;
            }
            ui.data_mut(|d| d.remove_temp::<String>(id));
        }
    });
}

/// A label in a column of fixed width.
fn side_label(ui: &mut Ui, width: f32, text: &str) -> Response {
    ui.allocate_ui_with_layout(vec2(width, 28.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(width);
        ui.add(egui::Label::new(text).truncate())
    })
    .inner
}

fn select_all(ctx: &Context, id: Id, n: usize) {
    use egui::text::{CCursor, CCursorRange};
    let mut s = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
    s.store(ctx, id);
}
