//! Colours after vedal.ai: plum-black panels, Neuro pink accents, soft rounded corners.

use eframe::egui::{self, Color32, CornerRadius, Stroke};

pub const PANEL: Color32 = Color32::from_rgb(0x15, 0x13, 0x1A);
pub const DARK: Color32 = Color32::from_rgb(0x0E, 0x0C, 0x10);
pub const BAR: Color32 = Color32::from_rgb(0x0E, 0x0C, 0x10);
pub const HEADER: Color32 = Color32::from_rgb(0x1E, 0x1B, 0x24);
pub const FIELD: Color32 = Color32::from_rgb(0x0B, 0x0A, 0x0D);
pub const BUTTON: Color32 = Color32::from_rgb(0x1E, 0x1B, 0x24);
pub const LINE: Color32 = Color32::from_rgb(0x2A, 0x26, 0x30);
pub const SELECT: Color32 = Color32::from_rgb(0x8B, 0x45, 0x67);
pub const HOVER: Color32 = Color32::from_rgb(0x2A, 0x21, 0x2D);
pub const TEXT: Color32 = Color32::from_rgb(0xF0, 0xEC, 0xE8);
pub const BRIGHT: Color32 = Color32::from_rgb(0xF2, 0xA5, 0xB6);
pub const DIM: Color32 = Color32::from_rgb(0x8A, 0x84, 0x90);
pub const CYAN: Color32 = Color32::from_rgb(0xBC, 0xA6, 0xF5);
pub const RED: Color32 = Color32::from_rgb(0xE8, 0x63, 0x6B);
pub const YELLOW: Color32 = Color32::from_rgb(0xF5, 0xC9, 0x7A);
/// Behind the play bar while the game runs.
pub const PLAY: Color32 = Color32::from_rgb(0x35, 0x18, 0x28);
const ROUND: CornerRadius = CornerRadius::same(6);

pub fn apply(ctx: &egui::Context) {
    // Use the fixed-width font for everything.
    let mut f = egui::FontDefinitions::default();
    let mono = f.families[&egui::FontFamily::Monospace].clone();
    f.families.insert(egui::FontFamily::Proportional, mono);
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0_f32, LINE);
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.extreme_bg_color = FIELD;
        v.code_bg_color = FIELD;
        v.faint_bg_color = HEADER;
        v.hyperlink_color = CYAN;
        v.selection.bg_fill = SELECT;
        v.selection.stroke = Stroke::new(1.0_f32, BRIGHT);
        v.text_cursor.stroke = Stroke::new(2.0_f32, BRIGHT);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = ROUND;
        v.collapsing_header_frame = false;
        for (w, bg, line, fg) in [
            (&mut v.widgets.inactive, BUTTON, LINE, TEXT),
            (&mut v.widgets.hovered, HOVER, BRIGHT, BRIGHT),
            (&mut v.widgets.active, SELECT, BRIGHT, Color32::WHITE),
            (&mut v.widgets.open, HOVER, BRIGHT, BRIGHT),
        ] {
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.fg_stroke = Stroke::new(1.0_f32, fg);
            w.bg_stroke = Stroke::new(1.0_f32, line);
            w.corner_radius = ROUND;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
        v.widgets.noninteractive.corner_radius = ROUND;
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.spacing.interact_size.y = 19.0;
        for (k, f) in s.text_styles.iter_mut() {
            f.size = match k {
                egui::TextStyle::Heading => 14.0,
                egui::TextStyle::Small => 10.0,
                _ => 12.0,
            };
        }
    });
}

pub fn dock(style: &egui::Style) -> egui_dock::Style {
    let mut d = egui_dock::Style::from_egui(style);
    d.separator.width = 3.0;
    d.separator.color_idle = LINE;
    d.separator.color_hovered = BRIGHT;
    d.separator.color_dragged = BRIGHT;
    d.tab_bar.bg_fill = DARK;
    d.tab_bar.height = 23.0;
    d.tab_bar.hline_color = LINE;
    d.tab_bar.corner_radius = CornerRadius::ZERO;
    let t = &mut d.tab;
    t.tab_body.bg_fill = PANEL;
    t.tab_body.inner_margin = egui::Margin::ZERO;
    t.tab_body.stroke = Stroke::NONE;
    t.tab_body.corner_radius = CornerRadius::ZERO;
    for (s, bg, fg) in [
        (&mut t.active, PANEL, TEXT),
        (&mut t.focused, PANEL, BRIGHT),
        (&mut t.inactive, DARK, DIM),
        (&mut t.hovered, HOVER, BRIGHT),
        (&mut t.active_with_kb_focus, PANEL, BRIGHT),
        (&mut t.focused_with_kb_focus, PANEL, BRIGHT),
        (&mut t.inactive_with_kb_focus, DARK, TEXT),
    ] {
        s.bg_fill = bg;
        s.text_color = fg;
        s.outline_color = LINE;
        s.corner_radius = CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        };
    }
    d
}
