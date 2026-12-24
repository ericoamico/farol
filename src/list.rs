//! One keyboard-friendly list used for the file tree, search results, problems and more.
//! The list is a single Tab stop; arrows move inside it. Only visible rows are built,
//! and the selected row is reported to screen readers as the active item.

use crate::theme::Theme;
use egui::accesskit::Role;
use egui::{Event, EventFilter, Id, Key, Rect, Response, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};

#[derive(Default, Clone)]
pub struct ListState {
    pub selected: usize,
    pub reveal: bool,
}

impl ListState {
    pub fn select(&mut self, i: usize) {
        self.selected = i;
        self.reveal = true;
    }
}

pub struct Row {
    /// What a screen reader says.
    pub label: String,
    pub level: usize,
    pub expanded: Option<bool>,
}

impl Row {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), level: 0, expanded: None }
    }
}

#[derive(Default)]
pub struct ListOut {
    pub activated: Option<usize>,
    pub key: Option<Key>,
    /// Response of a right-clicked row's context menu host.
    pub rows: Vec<(usize, Response)>,
    pub focused: bool,
}

pub struct List<'a> {
    pub id: Id,
    pub label: &'a str,
    pub tree: bool,
    pub count: usize,
    pub row_height: f32,
    pub theme: &'a Theme,
}

impl List<'_> {
    pub fn show(self, ui: &mut Ui, state: &mut ListState, info: impl Fn(usize) -> Row, mut paint: impl FnMut(&Ui, usize, Rect, bool)) -> ListOut {
        let mut out = ListOut::default();
        let area = ui.available_rect_before_wrap();
        let host = ui.interact(area, self.id, Sense::focusable_noninteractive());
        host.widget_info(|| WidgetInfo::labeled(if self.tree { Role::Tree } else { Role::ListBox }, true, self.label));
        ui.ctx().accesskit_node_builder(self.id, |n| n.set_size_of_set(self.count));
        out.focused = host.has_focus();
        if self.count == 0 {
            return out;
        }
        state.selected = state.selected.min(self.count - 1);
        if out.focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(self.id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() })
            });
            let page = ((area.height() / self.row_height) as usize).max(2) - 1;
            // Taken out of the queue so whatever gets focus next doesn't see them again.
            let keys = ui.input_mut(|i| {
                let mut keys = vec![];
                i.events.retain(|e| match e {
                    Event::Key { key, pressed: true, modifiers, .. } if !modifiers.any() && *key != Key::Tab && *key != Key::Escape => {
                        keys.push(*key);
                        false
                    }
                    _ => true,
                });
                keys
            });
            for key in keys {
                let s = state.selected;
                match key {
                    Key::ArrowUp => state.select(s.saturating_sub(1)),
                    Key::ArrowDown => state.select((s + 1).min(self.count - 1)),
                    Key::PageUp => state.select(s.saturating_sub(page)),
                    Key::PageDown => state.select((s + page).min(self.count - 1)),
                    Key::Home => state.select(0),
                    Key::End => state.select(self.count - 1),
                    Key::Enter | Key::Space => out.activated = Some(s),
                    k => out.key = Some(k),
                }
            }
        }
        ui.allocate_rect(area, Sense::hover());
        // Rows are children of the list for screen readers.
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(self.id).max_rect(area).accessibility_parent(self.id));
        let ui = &mut inner;
        let row_id = |i: usize| self.id.with(("row", i));
        let mut scroll = ScrollArea::vertical().id_salt(self.id).auto_shrink([false, false]).min_scrolled_height(0.0);
        if std::mem::take(&mut state.reveal) {
            let sid = ui.make_persistent_id(self.id);
            let off = egui::scroll_area::State::load(ui.ctx(), sid).map_or(0.0, |s| s.clamped_offset().y);
            let (top, bottom) = (state.selected as f32 * self.row_height, (state.selected + 1) as f32 * self.row_height);
            if top < off {
                scroll = scroll.vertical_scroll_offset(top);
            } else if bottom > off + area.height() {
                scroll = scroll.vertical_scroll_offset(bottom - area.height());
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        scroll.show_rows(ui, self.row_height, self.count, |ui, range| {
            for i in range {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), self.row_height), Sense::hover());
                // Rows take clicks but not focus: focus stays on the list.
                let resp = ui.interact(rect, row_id(i), Sense::CLICK);
                let selected = i == state.selected;
                if resp.clicked() {
                    state.selected = i;
                    host.request_focus();
                    out.activated = Some(i);
                }
                if resp.secondary_clicked() {
                    state.selected = i;
                    host.request_focus();
                }
                if selected || resp.hovered() {
                    let t = self.theme;
                    ui.painter().rect_filled(rect, 3.0, if selected { t.control } else { t.line });
                    if selected {
                        // Shape as well as color marks the selection.
                        let bar = Rect::from_min_max(rect.min, pos2(rect.min.x + 3.0, rect.max.y));
                        ui.painter().rect_filled(bar, 1.0, t.accent);
                    }
                    if selected && out.focused {
                        ui.painter().rect_stroke(rect, 3.0, (2.0, t.accent), egui::StrokeKind::Inside);
                    }
                }
                let row = info(i);
                resp.widget_info(|| WidgetInfo::labeled(if self.tree { Role::TreeItem } else { Role::ListBoxOption }, true, &row.label));
                ui.ctx().accesskit_node_builder(resp.id, |n| {
                    n.set_selected(selected);
                    n.set_position_in_set(i); // from zero
                    if self.tree {
                        n.set_level(row.level + 1);
                        if let Some(e) = row.expanded {
                            n.set_expanded(e);
                        }
                    }
                });
                paint(ui, i, rect, selected);
                out.rows.push((i, resp));
            }
        });
        if out.rows.iter().any(|(i, _)| *i == state.selected) {
            ui.ctx().accesskit_node_builder(self.id, |n| n.set_active_descendant(row_id(state.selected).accesskit_id()));
        }
        out
    }
}
