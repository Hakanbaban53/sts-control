//! Light and dark theme. There are no borders (strokes): surfaces are set apart by a `0 0 0 1px` ring shadow and a soft
//! elevation shadow (like `box-shadow: 0 0 0 1px …, 0 4px 16px …` in CSS).

use egui::{Color32, CornerRadius, FontDefinitions, FontFamily, FontId, Shadow, Stroke, TextStyle, Visuals};

pub const ORANGE: Color32 = Color32::from_rgb(255, 122, 26);
pub const GREEN: Color32 = Color32::from_rgb(34, 197, 94);
pub const RED: Color32 = Color32::from_rgb(239, 68, 68);
pub const YELLOW: Color32 = Color32::from_rgb(250, 189, 20);
pub const BLUE: Color32 = Color32::from_rgb(59, 130, 246);
pub const MAGENTA: Color32 = Color32::from_rgb(217, 70, 239);
pub const X_COL: Color32 = Color32::from_rgb(244, 63, 94);
pub const Y_COL: Color32 = Color32::from_rgb(16, 185, 129);
/// Pierce point (where the torch fires): a colour of its own, apart from cut, rapid and trail.
pub const PIERCE: Color32 = Color32::from_rgb(34, 211, 238);
pub const PIERCE_LIGHT: Color32 = Color32::from_rgb(8, 145, 178);

/// Bold font family (Inter SemiBold).
pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

/// Filled icon family (coloured buttons, selected navigation item).
pub fn fill_family() -> FontFamily {
    FontFamily::Name("icon-filled".into())
}

/// Corner radii
pub const R_CARD: u8 = 16;
pub const R_CTRL: u8 = 10;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// Window background
    pub bg: Color32,
    /// Cards and panels
    pub card: Color32,
    /// Second layer inside a card (field, button)
    pub field: Color32,
    pub field_hover: Color32,
    /// Colour of the `0 0 0 1px` ring (instead of a border)
    pub ring: Color32,
    /// Ring of a selected or focused item
    pub ring_strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    /// Background and grid of the preview
    pub canvas: Color32,
    pub grid_minor: Color32,
    pub grid_major: Color32,
    pub sheet_fill: Color32,
    pub sheet_line: Color32,
    pub rapid: Color32,
    pub cut: Color32,
    pub done: Color32,
    pub pierce: Color32,
    pub accent_soft: Color32,
    /// Translucent surface over the preview
    pub glass: Color32,
}

impl Default for Palette {
    fn default() -> Self {
        Self::new(true)
    }
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                bg: Color32::from_rgb(10, 11, 14),
                card: Color32::from_rgb(21, 23, 28),
                field: Color32::from_rgb(32, 35, 42),
                field_hover: Color32::from_rgb(43, 47, 56),
                ring: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                ring_strong: Color32::from_rgba_unmultiplied(255, 255, 255, 52),
                text: Color32::from_rgb(237, 240, 245),
                muted: Color32::from_rgb(143, 151, 165),
                faint: Color32::from_rgb(104, 112, 126),
                canvas: Color32::from_rgb(13, 15, 19),
                grid_minor: Color32::from_rgb(21, 24, 30),
                grid_major: Color32::from_rgb(32, 36, 44),
                sheet_fill: Color32::from_rgba_unmultiplied(148, 163, 184, 12),
                sheet_line: Color32::from_rgb(74, 84, 100),
                rapid: Color32::from_rgba_unmultiplied(148, 163, 184, 62),
                cut: ORANGE,
                done: GREEN,
                pierce: PIERCE,
                accent_soft: Color32::from_rgba_unmultiplied(255, 122, 26, 38),
                glass: Color32::from_rgba_unmultiplied(22, 24, 30, 230),
            }
        } else {
            Self {
                dark,
                bg: Color32::from_rgb(243, 244, 247),
                card: Color32::from_rgb(255, 255, 255),
                field: Color32::from_rgb(241, 243, 246),
                field_hover: Color32::from_rgb(230, 233, 238),
                ring: Color32::from_rgba_unmultiplied(15, 23, 42, 24),
                ring_strong: Color32::from_rgba_unmultiplied(15, 23, 42, 64),
                text: Color32::from_rgb(15, 23, 42),
                muted: Color32::from_rgb(100, 112, 130),
                faint: Color32::from_rgb(138, 148, 163),
                canvas: Color32::from_rgb(251, 251, 252),
                grid_minor: Color32::from_rgb(241, 243, 246),
                grid_major: Color32::from_rgb(226, 230, 236),
                sheet_fill: Color32::from_rgba_unmultiplied(100, 116, 139, 12),
                sheet_line: Color32::from_rgb(150, 162, 180),
                rapid: Color32::from_rgba_unmultiplied(71, 85, 105, 72),
                cut: Color32::from_rgb(234, 100, 0),
                done: Color32::from_rgb(22, 163, 74),
                pierce: PIERCE_LIGHT,
                accent_soft: Color32::from_rgba_unmultiplied(255, 122, 26, 30),
                glass: Color32::from_rgba_unmultiplied(255, 255, 255, 235),
            }
        }
    }

    /// Text shade of a status colour: darker in the light theme because the background is white (legibility).
    pub fn ink(&self, c: Color32) -> Color32 {
        if self.dark {
            return c;
        }
        // Yellow darkened by the same amount is not legible on white (3.4:1); 4.9:1 with 0.58
        let k = if c == YELLOW { 0.58 } else { 0.68 };
        let f = |x: u8| (x as f32 * k) as u8;
        Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
    }

    /// Soft elevation shadow under a card.
    pub fn elevation(&self) -> Shadow {
        if self.dark {
            Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(120) }
        } else {
            Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_rgba_unmultiplied(15, 23, 42, 16) }
        }
    }

    /// Text on an accent-coloured button.
    pub fn on_accent(&self) -> Color32 {
        Color32::from_rgb(18, 18, 20)
    }
}

/// Font: Inter (Turkish letters included, Latin subset; SIL OFL, `assets/LICENSE-Inter.txt`),
/// Inter SemiBold for bold headings, Phosphor for icons. egui's own font stays as a fallback.
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut f, egui_phosphor::Variant::Regular);
    f.font_data.insert("inter".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../assets/Inter-Regular.otf"))));
    f.font_data.insert("inter-bold".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../assets/Inter-SemiBold.otf"))));
    let prop = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    egui_phosphor::add_font_bytes_as_family(&mut f, "icon-filled", egui_phosphor::Variant::Fill.font_bytes());
    let mut regular = vec!["inter".to_string()];
    regular.extend(prop.iter().cloned());
    let mut heavy = vec!["inter-bold".to_string()];
    heavy.extend(prop.iter().cloned());
    f.families.insert(FontFamily::Proportional, regular);
    f.families.insert(bold_family(), heavy);
    f
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    // The look is a setting of the app, the system's light/dark choice must not interfere
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.window_stroke = Stroke::NONE;
    v.window_shadow = p.elevation();
    v.window_corner_radius = CornerRadius::same(R_CARD);
    v.menu_corner_radius = CornerRadius::same(R_CTRL);
    v.extreme_bg_color = p.field;
    v.faint_bg_color = p.field;
    v.override_text_color = Some(p.text);
    v.slider_trailing_fill = true;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, ORANGE);
    v.hyperlink_color = ORANGE;
    v.popup_shadow = p.elevation();
    v.text_cursor.stroke = Stroke::new(2.0, ORANGE);
    let r = CornerRadius::same(R_CTRL);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
        w.bg_stroke = Stroke::NONE; // no borders: a ring shadow is used
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.noninteractive.bg_fill = p.card;
    v.widgets.inactive.weak_bg_fill = p.field;
    v.widgets.inactive.bg_fill = p.field;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.weak_bg_fill = p.field_hover;
    v.widgets.hovered.bg_fill = p.field_hover;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.active.weak_bg_fill = p.field_hover;
    v.widgets.active.bg_fill = p.field_hover;
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.open.weak_bg_fill = p.field_hover;
    ctx.set_visuals(v);

    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Heading, FontId::new(22.0, bold_family()));
        s.text_styles.insert(TextStyle::Body, FontId::new(14.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(14.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace));
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 8.0);
        s.spacing.interact_size.y = 32.0;
        // Thin and faint on hover too: it must not look like a bright strip between cards
        s.spacing.scroll = egui::style::ScrollStyle { bar_width: 6.0, active_handle_opacity: 0.45, interact_handle_opacity: 0.6, ..egui::style::ScrollStyle::floating() };
        s.animation_time = 0.14;
    });
}
