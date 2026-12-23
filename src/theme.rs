use crate::highlight::Kind;
use crate::settings::ThemeName;
use egui::{Color32, CornerRadius, Stroke, Visuals};

/// Every color in the app. A test checks that text stays readable on its background.
#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    /// Editor surface.
    pub bg: Color32,
    /// Sidebar, bars and dialogs.
    pub panel: Color32,
    /// Fields and buttons.
    pub control: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub selection: Color32,
    pub line: Color32,
    pub find: Color32,
    pub find_current: Color32,
    pub error: Color32,
    pub warning: Color32,
    pub info: Color32,
    pub term_bg: Color32,
    comment: Color32,
    string: Color32,
    number: Color32,
    keyword: Color32,
    constant: Color32,
    type_: Color32,
    function: Color32,
    ansi: [Color32; 16],
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Theme {
    pub fn get(name: ThemeName) -> Theme {
        match name {
            // A harbour at night: deep blue-green water, one warm lamp.
            ThemeName::Dark => Theme {
                dark: true,
                bg: c(0x0F1A20),
                panel: c(0x16242C),
                control: c(0x22343E),
                border: c(0x3A505C),
                text: c(0xDDE6E8),
                weak: c(0x9DB0B8),
                accent: c(0xFFC24B),
                on_accent: c(0x1A1405),
                selection: c(0x2A4E5E),
                line: c(0x16262E),
                find: c(0x4D4420),
                find_current: c(0x8A5A12),
                error: c(0xFF8A7A),
                warning: c(0xF4C35A),
                info: c(0x8CC8F0),
                term_bg: c(0x0A1318),
                comment: c(0x8DA1A9),
                string: c(0xA8D68C),
                number: c(0xF0A67A),
                keyword: c(0x7CC4F2),
                constant: c(0xF0A67A),
                type_: c(0x7ADBC8),
                function: c(0xF2D184),
                ansi: [
                    c(0x3A505C), c(0xFF8A7A), c(0xA8D68C), c(0xF4C35A), c(0x7CC4F2), c(0xD9A8E8), c(0x7ADBC8), c(0xDDE6E8),
                    c(0x8DA1A9), c(0xFFA699), c(0xC0E8A8), c(0xFFD98A), c(0xA3D8FA), c(0xE8C2F2), c(0x9CEBDB), c(0xFFFFFF),
                ],
            },
            ThemeName::Light => Theme {
                dark: false,
                bg: c(0xFBFCFC),
                panel: c(0xEBF0F1),
                control: c(0xFFFFFF),
                border: c(0xA9B8BD),
                text: c(0x16262D),
                weak: c(0x4A5F68),
                accent: c(0x00606E),
                on_accent: c(0xFFFFFF),
                selection: c(0xB5DCE4),
                line: c(0xF0F5F6),
                find: c(0xFBE7A8),
                find_current: c(0xF5BE4A),
                error: c(0xAE2012),
                warning: c(0x7D5200),
                info: c(0x0B5C97),
                term_bg: c(0xFFFFFF),
                comment: c(0x55686F),
                string: c(0x2C6A1C),
                number: c(0x9A3D08),
                keyword: c(0x0B5C97),
                constant: c(0x9A3D08),
                type_: c(0x00655A),
                function: c(0x765000),
                ansi: [
                    c(0x16262D), c(0xAE2012), c(0x2C6A1C), c(0x7D5200), c(0x0B5C97), c(0x7A3A8C), c(0x00655A), c(0x4A5F68),
                    c(0x55686F), c(0xC02A1A), c(0x2F7420), c(0x855A08), c(0x1266A6), c(0x8A469C), c(0x0A6E64), c(0x16262D),
                ],
            },
            ThemeName::HighContrast => Theme {
                dark: true,
                bg: c(0x000000),
                panel: c(0x000000),
                control: c(0x101010),
                border: c(0xFFFFFF),
                text: c(0xFFFFFF),
                weak: c(0xE0E0E0),
                accent: c(0xFFE100),
                on_accent: c(0x000000),
                selection: c(0x0A4FA8),
                line: c(0x1A1A1A),
                find: c(0x5A4A00),
                find_current: c(0x8A4A00),
                error: c(0xFF9C90),
                warning: c(0xFFE100),
                info: c(0x9CD8FF),
                term_bg: c(0x000000),
                comment: c(0xC8C8C8),
                string: c(0x9CFF8A),
                number: c(0xFFBE96),
                keyword: c(0x8AD8FF),
                constant: c(0xFFBE96),
                type_: c(0x7AFFE8),
                function: c(0xFFEB80),
                ansi: [
                    c(0x8A8A8A), c(0xFF9C90), c(0x9CFF8A), c(0xFFE100), c(0x8AD8FF), c(0xFFB8FF), c(0x7AFFE8), c(0xFFFFFF),
                    c(0xB4B4B4), c(0xFFB4AA), c(0xBEFFB2), c(0xFFF07A), c(0xB4E6FF), c(0xFFD0FF), c(0xAAFFF2), c(0xFFFFFF),
                ],
            },
        }
    }

    pub fn code(&self, k: Kind) -> Color32 {
        match k {
            Kind::Text => self.text,
            Kind::Punct => self.weak,
            Kind::Comment => self.comment,
            Kind::Str => self.string,
            Kind::Number => self.number,
            Kind::Keyword => self.keyword,
            Kind::Constant => self.constant,
            Kind::Type => self.type_,
            Kind::Function => self.function,
            Kind::Heading => self.keyword,
        }
    }

    pub fn severity(&self, s: u8) -> Color32 {
        match s {
            1 => self.error,
            2 => self.warning,
            _ => self.info,
        }
    }

    pub fn term_color(&self, col: vt100::Color, fg: bool, bold: bool) -> Color32 {
        match col {
            vt100::Color::Default => if fg { self.text } else { self.term_bg },
            vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
            vt100::Color::Idx(i @ 0..=15) => self.ansi[if bold && i < 8 { i + 8 } else { i } as usize],
            vt100::Color::Idx(i @ 16..=231) => {
                let i = i - 16;
                let v = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
                Color32::from_rgb(v(i / 36), v(i / 6 % 6), v(i % 6))
            }
            vt100::Color::Idx(i) => Color32::from_gray(8 + 10 * (i - 232)),
        }
    }

    pub fn visuals(&self) -> Visuals {
        let mut v = if self.dark { Visuals::dark() } else { Visuals::light() };
        let r = CornerRadius::same(4);
        v.override_text_color = Some(self.text);
        v.weak_text_color = Some(self.weak);
        v.panel_fill = self.panel;
        v.window_fill = self.panel;
        v.window_stroke = Stroke::new(1.0, self.border);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(6);
        v.extreme_bg_color = self.bg;
        v.text_edit_bg_color = Some(self.control);
        v.faint_bg_color = self.line;
        v.hyperlink_color = self.info;
        v.error_fg_color = self.error;
        v.warn_fg_color = self.warning;
        v.selection.bg_fill = self.selection;
        v.selection.stroke = Stroke::new(2.0, self.accent);
        v.text_cursor.stroke = Stroke::new(2.0, self.accent);
        let w = &mut v.widgets;
        for (s, fill, stroke) in [
            (&mut w.noninteractive, self.panel, Stroke::new(1.0, self.border)),
            (&mut w.inactive, self.control, Stroke::new(1.0, self.border)),
            (&mut w.hovered, self.control, Stroke::new(1.0, self.accent)),
            // Also the look of whatever has keyboard focus.
            (&mut w.active, self.control, Stroke::new(2.0, self.accent)),
            (&mut w.open, self.control, Stroke::new(1.0, self.border)),
        ] {
            s.bg_fill = fill;
            s.weak_bg_fill = fill;
            s.bg_stroke = stroke;
            s.fg_stroke = Stroke::new(1.5, self.text);
            s.corner_radius = r;
            s.expansion = 0.0;
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (lum(a) + 0.05, lum(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_is_readable_everywhere() {
        use Kind::*;
        for name in ThemeName::ALL {
            let t = Theme::get(name);
            let need = if name == ThemeName::HighContrast { 7.0 } else { 4.5 };
            let check = |what: &str, fg, bg, need| {
                let r = contrast(fg, bg);
                assert!(r >= need, "{name:?}: {what} is {r:.2}, needs {need}");
            };
            for k in [Text, Comment, Str, Number, Keyword, Constant, Type, Function, Punct, Heading] {
                check(&format!("{k:?}"), t.code(k), t.bg, need);
                check(&format!("{k:?} on line"), t.code(k), t.line, need);
                check(&format!("{k:?} selected"), t.code(k), t.selection, 3.0);
            }
            for (n, bg) in [("panel", t.panel), ("control", t.control), ("bg", t.bg), ("line", t.line)] {
                for (m, fg) in [("text", t.text), ("weak", t.weak), ("error", t.error), ("warning", t.warning), ("info", t.info)] {
                    check(&format!("{m} on {n}"), fg, bg, need);
                }
                check(&format!("focus ring on {n}"), t.accent, bg, 3.0);
            }
            check("selected text", t.text, t.selection, need);
            check("accent button", t.on_accent, t.accent, need);
            check("text on match", t.text, t.find, need);
            check("text on current match", t.text, t.find_current, 4.5);
            for i in 1..16 {
                check(&format!("ansi {i}"), t.ansi[i], t.term_bg, 4.5);
            }
        }
    }
}
