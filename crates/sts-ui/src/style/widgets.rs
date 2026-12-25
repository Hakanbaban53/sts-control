//! Small interface parts. None has a border line: surfaces are set apart by a 1 px ring shadow
//! (`box-shadow: 0 0 0 1px`) and a soft elevation shadow.
//!
//! Sizes: small button 34, normal 40, large 52 px; list row at least 44 px (pressed with a finger on phones).

use crate::theme::*;
use egui::epaint::text::{LayoutJob, TextWrapping};
use egui::text::{CCursor, CCursorRange, CharIndex};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Pos2, Rect, Response, RichText, Role, Sense, Shape, Stroke, StrokeKind, TextBuffer, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
    vec2,
};
pub use egui_phosphor::regular as ic;
use std::sync::Arc;
use sts_core::{Secret, t};

pub const H_SM: f32 = 34.0;
pub const H_MD: f32 = 40.0;
pub const H_LG: f32 = 52.0;

/// A 1 px ring shadow. As in CSS it stays outside the box and does not go under a translucent surface.
pub fn ring(painter: &egui::Painter, rect: Rect, radius: f32, color: Color32) {
    painter.rect_stroke(rect, radius, Stroke::new(1.0, color), StrokeKind::Outside);
}

/// A surface with a ring shadow and, if wanted, an elevation shadow.
pub fn surface<R>(ui: &mut Ui, pal: &Palette, fill: Color32, radius: u8, margin: Margin, elevated: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shadow_slot = elevated.then(|| ui.painter().add(Shape::Noop));
    let r = Frame::new().fill(fill).corner_radius(CornerRadius::same(radius)).inner_margin(margin).show(ui, add);
    let rect = r.response.rect;
    if let Some(slot) = shadow_slot {
        ui.painter().set(slot, pal.elevation().as_shape(rect, CornerRadius::same(radius)));
    }
    ring(ui.painter(), rect, radius as f32, pal.ring);
    r.inner
}

pub fn card<R>(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = surface(ui, pal, pal.card, R_CARD, Margin::same(16), true, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 10.0;
        add(ui)
    });
    ui.add_space(4.0);
    r
}

/// A card with a title.
pub fn card_titled<R>(ui: &mut Ui, pal: &Palette, icon: &str, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_with(ui, pal, icon, title, |_| {}, add)
}

/// A card with a title and small items to the right of it.
pub fn card_with<R>(ui: &mut Ui, pal: &Palette, icon: &str, title: &str, right: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui) -> R) -> R {
    card(ui, pal, |ui| {
        // Where both do not fit side by side the controls go under the title. Their width is the one of the previous frame
        let key = ui.scope_id().with(("card", title));
        let right_w: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
        let title_w = 28.0 + ui.painter().layout_no_wrap(title.to_string(), bold(15.5), pal.text).size().x;
        let below = title_w + 8.0 + right_w > ui.available_width();
        if below {
            title_row(ui, pal, icon, title);
        }
        ui.allocate_ui_with_layout(vec2(ui.available_width(), H_SM), Layout::left_to_right(Align::Center), |ui| {
            if !below {
                title_row(ui, pal, icon, title);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                right(ui);
                let used = ui.min_rect().width();
                ui.data_mut(|d| d.insert_temp(key, used));
            });
        });
        add(ui)
    })
}

/// Card title: a plain icon and a bold heading.
pub fn title_row(ui: &mut Ui, pal: &Palette, icon: &str, title: &str) {
    let g = ui.painter().layout_no_wrap(title.to_string(), bold(15.5), pal.text);
    let (r, resp) = ui.allocate_exact_size(vec2(28.0 + g.size().x, 24.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
    ui.painter().text(pos2(r.left() + 9.0, r.center().y), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), pal.muted);
    ui.painter().galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, pal.text);
}

/// A small section heading (e.g. "Calibration").
pub fn section(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(bold(12.5)).color(pal.muted));
}

/// A faint explanation.
pub fn hint(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(pal.muted));
}

/// Cuts text that does not fit the given width with "…".
pub fn elided(ui: &Ui, text: &str, font: FontId, color: Color32, max: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = TextWrapping::truncate_at_width(max.max(8.0));
    ui.painter().layout_job(job)
}

/// A large value with its label below (e.g. time, number of pierces).
fn stat(ui: &mut Ui, pal: &Palette, width: f32, value: &str, label: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 58.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label}: {value}")));
    // In a narrow box text gets smaller instead of being cut
    let mut size = 16.5;
    while size > 11.5 && ui.painter().layout_no_wrap(value.to_string(), bold(size), pal.text).size().x > width - 20.0 {
        size -= 0.5;
    }
    let v = elided(ui, value, bold(size), pal.text, width - 20.0);
    let l = elided(ui, label, FontId::proportional(12.0), pal.muted, width - 20.0);
    let p = ui.painter();
    p.rect_filled(r, R_CTRL as f32, pal.field);
    ring(p, r, R_CTRL as f32, pal.ring);
    p.galley(pos2(r.left() + 11.0, r.top() + 10.0), v, pal.text);
    p.galley(pos2(r.left() + 11.0, r.bottom() - 10.0 - l.size().y), l, pal.muted);
}

/// Value boxes of equal width side by side.
pub fn stats(ui: &mut Ui, pal: &Palette, items: &[(String, &str)]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let each = ((ui.available_width() - 8.0 * (items.len() as f32 - 1.0)) / items.len() as f32).floor();
        for (v, l) in items {
            stat(ui, pal, each, v, l);
        }
    });
}

/// A list with a scroll bar of its own inside a page that scrolls: half the screen high at most, and never squeezed to a few lines
/// (egui makes it 64 points high where the page has no room left).
pub fn list_area(ui: &Ui) -> egui::ScrollArea {
    let high = (ui.ctx().content_rect().height() * 0.5).clamp(200.0, 480.0);
    let mut source = egui::scroll_area::ScrollSource::default();
    if ui.stack().iter().any(|s| s.tags().contains(LOW_SHEET)) {
        source.drag = egui::scroll_area::DragScroll::Never;
    }
    egui::ScrollArea::vertical().max_height(high).min_scrolled_height(high).auto_shrink([false, true]).scroll_source(source)
}

/// Where a [`Sheet`] stands.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Stand {
    /// Only its strip is left: the drawing has the screen.
    Down,
    #[default]
    Middle,
    /// Over the drawing, for long lists.
    Up,
}

/// Height of the handle of a [`Sheet`].
pub const HANDLE: f32 = 24.0;

/// Marks what is on a [`Sheet`] that is not all the way up: the lists there leave the finger to the sheet.
const LOW_SHEET: &str = "low-sheet";

/// The panel under a drawing on an upright phone, as in a maps app. It is pulled by its handle or anywhere on it: a finger going up first
/// raises the sheet, then scrolls what is on it; going down it first scrolls back to the top, then lowers the sheet.
#[derive(Clone, Copy, Default)]
pub struct Sheet {
    pub at: Stand,
    /// Its height while a finger drags it.
    drag: Option<f32>,
    /// Height in the last frame, and all the way up.
    open: f32,
    full: f32,
    /// How far what is on it is scrolled, and how fast it goes on by itself after a flick (points per second).
    scrolled: f32,
    glide: f32,
}

impl Sheet {
    /// Draws the empty sheet with its handle at the bottom of `area`. `strip`, `middle`: height under the handle when it is down and in the middle.
    /// Returns its top edge and whether there is only room for the strip.
    pub fn place(&mut self, ui: &Ui, pal: &Palette, area: Rect, strip: f32, middle: f32) -> (f32, bool) {
        self.full = area.height() - HANDLE;
        let stops = [(Stand::Down, strip), (Stand::Middle, middle), (Stand::Up, self.full)];
        if let Some(h) = self.drag.filter(|_| !ui.input(|i| i.pointer.any_down())) {
            self.drag = None;
            // A flick goes to the next stop that way, however short it was; one that scrolls the content leaves the sheet where it is
            let up = if self.scrolled > 0.0 { 0.0 } else { -ui.input(|i| i.pointer.velocity().y) };
            let next = match up {
                400.0.. => stops.into_iter().find(|s| s.1 > h),
                ..=-400.0 => stops.into_iter().rev().find(|s| s.1 < h),
                _ => None,
            };
            let near = stops.into_iter().min_by(|a, b| (a.1 - h).abs().total_cmp(&(b.1 - h).abs()));
            self.at = next.or(near).map_or(Stand::Middle, |s| s.0);
        }
        let id = ui.scope_id().with("sheet");
        let (to, time) = match self.drag {
            Some(h) => (h.clamp(strip, self.full), 0.0),
            None => (stops.iter().find(|s| s.0 == self.at).map_or(strip, |s| s.1), 0.2),
        };
        let open = ui.ctx().animate_value_with_time(id, to, time);
        self.open = open;
        let top = area.bottom() - open - HANDLE;
        let down = open < strip + 30.0;

        let sheet = area.with_min_y(top);
        let round = CornerRadius { nw: 18, ne: 18, sw: 0, se: 0 };
        let below = Rect::from_min_max(sheet.min - vec2(1.0, 0.0), sheet.max + vec2(1.0, 30.0)); // no line at the sides and at the bottom
        ui.painter().with_clip_rect(sheet).rect(below, round, pal.bg, Stroke::new(1.0, pal.ring), StrokeKind::Inside);
        // Pulled down, the strip can be dragged too
        let grip = sheet.with_max_y(top + HANDLE + if down { open } else { 0.0 });
        let r = ui.interact(grip, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, if self.at == Stand::Down { t!("Show the panel") } else { t!("Pull the panel down") }));
        let pill = Rect::from_center_size(pos2(area.center().x, top + HANDLE / 2.0), vec2(40.0, 5.0));
        ui.painter().rect_filled(pill, 2.5, if r.hovered() || r.dragged() || r.has_focus() { pal.muted } else { pal.faint });

        if r.dragged() {
            self.drag = Some(self.drag.unwrap_or(open) - r.drag_delta().y);
        } else if r.clicked() {
            self.at = if self.at == Stand::Middle { Stand::Down } else { Stand::Middle };
        }
        (top, down)
    }

    /// What is on the sheet, in `rect`. `still`: the finger is busy with something else (a jog key held down), nothing moves under it.
    /// Returns the height of the content.
    pub fn body(&mut self, ui: &mut Ui, rect: Rect, still: bool, add: impl FnOnce(&mut Ui)) -> f32 {
        let id = ui.scope_id().with("sheet-body");
        // Under everything on the sheet: buttons keep their clicks, sliders their drags
        let r = ui.interact(rect, id, Sense::DRAG);
        let before = self.scrolled;
        if r.dragged() && !still && ui.input(|i| i.pointer.is_decidedly_dragging()) {
            self.glide = 0.0;
            self.pull(-r.drag_delta().y);
        } else if r.drag_stopped() && self.open >= self.full - 1.0 && self.scrolled > 0.0 {
            self.glide = -ui.input(|i| i.pointer.velocity().y);
        } else if self.glide != 0.0 {
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            self.scrolled = (self.scrolled + self.glide * dt).max(0.0);
            self.glide *= (-3.0 * dt).exp();
            ui.ctx().request_repaint();
        }

        let mut info = egui::UiStackInfo::default();
        if self.open < self.full - 1.0 {
            info = info.with_tag(LOW_SHEET);
        }
        // A name of its own: otherwise what is on the sheet is told apart by counting what was drawn before it, and a field that is being
        // typed in would lose the keyboard when the drawing goes
        let mut ui = ui.new_child(UiBuilder::new().scope_id(id.with("content")).max_rect(rect).ui_stack_info(info));
        let mut area =
            egui::ScrollArea::vertical().id_salt("sheet").auto_shrink(false).scroll_source(egui::scroll_area::ScrollSource { drag: egui::scroll_area::DragScroll::Never, ..Default::default() });
        if self.scrolled != before {
            area = area.vertical_scroll_offset(self.scrolled);
        }
        let out = area.show(&mut ui, add);
        // Stopped at one of the ends, or almost
        if self.glide.abs() < 10.0 || (out.state.clamped_offset().y - self.scrolled).abs() > 0.5 || self.scrolled == 0.0 {
            self.glide = 0.0;
        }
        self.scrolled = out.state.clamped_offset().y;
        out.content_size.y
    }

    /// The finger went up by `d` points.
    fn pull(&mut self, d: f32) {
        let open = self.drag.unwrap_or(self.open);
        let (sheet, content) = if d > 0.0 {
            let sheet = d.min((self.full - open).max(0.0));
            (sheet, d - sheet)
        } else {
            let content = d.max(-self.scrolled);
            (d - content, content)
        };
        if sheet != 0.0 {
            self.drag = Some(open + sheet);
        }
        self.scrolled += content;
    }
}

/// Empty state: icon, heading and explanation in the middle.
pub fn empty(ui: &mut Ui, pal: &Palette, icon: &str, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(14.0);
        let (r, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 26.0, pal.field);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, FontId::proportional(24.0), pal.muted);
        ui.add_space(2.0);
        ui.label(RichText::new(title).font(bold(15.0)).color(pal.text));
        ui.label(RichText::new(text).size(13.0).color(pal.muted));
        ui.add_space(12.0);
    });
}

/// Writes digits with equal width: the position readout does not jitter as the numbers change.
pub fn digits(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    let font = bold(size);
    let cell = ('0'..='9').map(|c| ui.painter().layout_no_wrap(c.into(), font.clone(), color).size().x).fold(0.0, f32::max);
    let glyphs: Vec<(Arc<egui::Galley>, f32)> = text
        .chars()
        .map(|c| {
            let g = ui.painter().layout_no_wrap(c.into(), font.clone(), color);
            let w = if c.is_ascii_digit() { cell } else { g.size().x };
            (g, w)
        })
        .collect();
    let w: f32 = glyphs.iter().map(|g| g.1).sum();
    let h = glyphs.first().map_or(size, |g| g.0.size().y);
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let mut x = r.left();
    for (g, w) in glyphs {
        let gx = x + (w - g.size().x) / 2.0;
        ui.painter().galley(pos2(gx, r.top()), g, color);
        x += w;
    }
    resp
}

// ---------------------------------------------------------------------------------------------
// Buttons

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Primary,
    Success,
    Warn,
    Danger,
    Neutral,
    /// Translucent over the preview
    Glass,
}

/// A button with a ring shadow. Its text is added to the accessibility data (tests find it by name).
pub struct Btn<'a> {
    text: &'a str,
    icon: Option<&'a str>,
    tone: Tone,
    width: Option<f32>,
    height: f32,
    enabled: bool,
    selected: bool,
    icon_size: Option<f32>,
    tip: Option<&'a str>,
}

impl<'a> Btn<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, icon: None, tone: Tone::Neutral, width: None, height: H_MD, enabled: true, selected: false, icon_size: None, tip: None }
    }
    pub fn icon(mut self, i: &'a str) -> Self {
        self.icon = Some(i);
        self
    }
    pub fn tone(mut self, t: Tone) -> Self {
        self.tone = t;
        self
    }
    /// Exact width: text gets smaller if it does not fit.
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }
    pub fn size(self, w: f32, h: f32) -> Self {
        self.width(w).height(h)
    }
    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    pub fn icon_size(mut self, s: f32) -> Self {
        self.icon_size = Some(s);
        self
    }
    pub fn tip(mut self, t: &'a str) -> Self {
        self.tip = Some(t);
        self
    }

    pub fn show(self, ui: &mut Ui, pal: &Palette) -> Response {
        let colored = !matches!(self.tone, Tone::Neutral | Tone::Glass);
        let big = self.height >= 48.0;
        let (fill, fg) = if !self.enabled && colored {
            (pal.field, pal.faint) // a disabled coloured button looks plain grey instead of a blurred colour
        } else {
            match self.tone {
                Tone::Primary => (ORANGE, pal.on_accent()),
                Tone::Success => (GREEN, pal.on_accent()),
                Tone::Warn => (YELLOW, pal.on_accent()),
                Tone::Danger => (RED, Color32::WHITE),
                Tone::Neutral if self.selected => (pal.accent_soft, pal.ink(ORANGE)),
                Tone::Neutral => (pal.field, pal.text),
                Tone::Glass if self.selected => (pal.glass, pal.ink(ORANGE)),
                Tone::Glass => (pal.glass, pal.text),
            }
        };
        let alpha = if self.enabled || colored { 1.0 } else { 0.42 };
        let fg = fg.gamma_multiply(alpha);

        let icon_only = self.text.is_empty();
        let pad = if big { 18.0 } else { 14.0 };
        let mut size_pt = if big { 16.0 } else { 14.5 };
        let icon_pt = |t: f32| self.icon_size.unwrap_or(if icon_only { 18.0 } else { t + 3.0 });
        let family = if colored { fill_family() } else { egui::FontFamily::Proportional };
        let lay_icon = |ui: &Ui, t: f32| self.icon.map(|i| ui.painter().layout_no_wrap(i.to_string(), FontId::new(icon_pt(t), family.clone()), fg));
        let lay_text = |ui: &Ui, t: f32| ui.painter().layout_no_wrap(self.text.to_string(), if colored { bold(t) } else { FontId::proportional(t) }, fg);
        let gap = if self.icon.is_some() && !icon_only { 8.0 } else { 0.0 };
        let content = |i: &Option<Arc<egui::Galley>>, t: &Arc<egui::Galley>| i.as_ref().map_or(0.0, |g| g.size().x) + gap + t.size().x;
        let mut icon = lay_icon(ui, size_pt);
        let mut text = lay_text(ui, size_pt);
        let width = match self.width {
            Some(w) => {
                while content(&icon, &text) + 16.0 > w && size_pt > 12.0 {
                    size_pt -= 0.5;
                    icon = lay_icon(ui, size_pt);
                    text = lay_text(ui, size_pt);
                }
                let room = w - 8.0 - (content(&icon, &text) - text.size().x);
                if text.size().x > room {
                    text = elided(ui, self.text, if colored { bold(size_pt) } else { FontId::proportional(size_pt) }, fg, room);
                }
                w
            }
            None if icon_only => self.height,
            None => content(&icon, &text) + 2.0 * pad,
        };
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (rect, resp) = ui.allocate_exact_size(vec2(width, self.height), sense);
        // The accessible name of an icon button is its tooltip (for screen readers and tests)
        let label = if icon_only { self.tip.unwrap_or("") } else { self.text };
        let enabled = self.enabled;
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
        if ui.is_rect_visible(rect) {
            let r = if big { 14.0 } else { R_CTRL as f32 };
            let hover = ui.ctx().animate_bool_with_time(resp.id.with("h"), self.enabled && resp.hovered(), 0.12);
            let target = match self.tone {
                Tone::Neutral if self.selected => fill,
                Tone::Neutral | Tone::Glass => pal.field_hover,
                _ => shade(fill, if pal.dark { 0.12 } else { -0.07 }),
            };
            let mut f = lerp_color(fill, target, hover);
            if self.enabled && resp.is_pointer_button_down_on() {
                f = shade(f, -0.12);
            }
            let p = ui.painter();
            p.rect_filled(rect, r, f.gamma_multiply(if self.enabled { 1.0 } else { 0.7 }));
            let ring_c = match self.tone {
                _ if resp.has_focus() => ORANGE,
                Tone::Neutral | Tone::Glass if self.selected => ORANGE.gamma_multiply(0.55),
                Tone::Neutral | Tone::Glass => pal.ring.gamma_multiply(alpha.max(0.7)),
                _ if !self.enabled => pal.ring,
                _ => Color32::from_black_alpha(if pal.dark { 70 } else { 22 }),
            };
            ring(p, rect, r, ring_c);
            let mut x = rect.center().x - content(&icon, &text) / 2.0;
            if let Some(g) = icon {
                let s = g.size();
                p.galley(pos2(x, rect.center().y - s.y / 2.0), g, fg);
                x += s.x + gap;
            }
            let ty = rect.center().y - text.size().y / 2.0;
            p.galley(pos2(x, ty), text, fg);
        }
        let resp = if self.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        match self.tip {
            Some(t) => resp.on_hover_text(t),
            None => resp,
        }
    }
}

/// Color32 is premultiplied; components are blended as they are.
fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Makes a colour lighter (positive) or darker (negative).
fn shade(c: Color32, k: f32) -> Color32 {
    let f = |x: u8| if k >= 0.0 { x as f32 + (c.a() as f32 - x as f32) * k } else { x as f32 * (1.0 + k) };
    Color32::from_rgba_premultiplied(f(c.r()) as u8, f(c.g()) as u8, f(c.b()) as u8, c.a())
}

/// A square, plain icon button (top bar, card title).
pub fn icon_btn(ui: &mut Ui, pal: &Palette, icon: &str, tip: &str) -> Response {
    Btn::new("").icon(icon).tip(tip).show(ui, pal)
}

/// A small vertical button: icon on top, short name below. Its accessible name is the tooltip.
#[derive(Clone, Copy)]
pub struct Tile<'a> {
    pub icon: &'a str,
    pub label: &'a str,
    pub tip: &'a str,
    pub selected: bool,
    pub enabled: bool,
}

impl Tile<'_> {
    pub fn show(self, ui: &mut Ui, pal: &Palette, width: f32) -> Response {
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (r, resp) = ui.allocate_exact_size(vec2(width, 58.0), sense);
        resp.widget_info(|| WidgetInfo::selected(Role::Button, self.enabled, self.selected, self.tip));
        let h = ui.ctx().animate_bool_with_time(resp.id.with("h"), self.enabled && resp.hovered(), 0.12);
        let a = if self.enabled { 1.0 } else { 0.42 };
        let (fill, fg) = if self.selected { (pal.accent_soft, pal.ink(ORANGE)) } else { (lerp_color(pal.field, pal.field_hover, h), pal.text) };
        let g = elided(ui, self.label, FontId::proportional(12.0), if self.selected { fg } else { pal.muted }.gamma_multiply(a), width - 6.0);
        let p = ui.painter();
        p.rect_filled(r, R_CTRL as f32, fill.gamma_multiply(a.max(0.7)));
        let ring_c = if resp.has_focus() {
            ORANGE
        } else if self.selected {
            ORANGE.gamma_multiply(0.55)
        } else {
            pal.ring
        };
        ring(p, r, R_CTRL as f32, ring_c);
        p.text(r.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, self.icon, FontId::proportional(20.0), fg.gamma_multiply(a));
        p.galley(pos2(r.center().x - g.size().x / 2.0, r.bottom() - 9.0 - g.size().y), g, pal.muted);
        let resp = if self.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        resp.on_hover_text(self.tip)
    }
}

// ---------------------------------------------------------------------------------------------
// Lists

/// Lays out rows without gaps, with a thin separator.
pub fn list<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui)
    })
    .inner
}

/// Draws a thin separator above unless it is the first row.
fn separator_above(ui: &Ui, pal: &Palette) {
    let top = ui.cursor().top();
    if top - ui.min_rect().top() > 1.0 {
        ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, pal.ring));
    }
}

/// Label (and explanation) on the left, control on the right.
pub fn row<R>(ui: &mut Ui, pal: &Palette, label: &str, sub: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    separator_above(ui, pal);
    let mut h: f32 = if sub.is_empty() { 48.0 } else { 56.0 };
    // A long explanation wraps on a narrow screen: the row height grows with the width the control on the right had in the previous frame
    let key = ui.scope_id().with(("row", label));
    let right_w: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(110.0);
    let full = ui.available_width();
    if !sub.is_empty() {
        let wrap = (full - right_w).max(40.0);
        let lines = |t: &str, s: f32| ui.painter().layout(t.to_string(), FontId::proportional(s), pal.text, wrap).size().y;
        h = h.max(lines(label, 14.5) + lines(sub, 12.0) + 22.0);
    }
    ui.allocate_ui_with_layout(vec2(ui.available_width(), h), Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_height(h);
        let r = right(ui);
        let w = ui.available_width().max(40.0);
        ui.data_mut(|d| d.insert_temp(key, full - w));
        let title = ui.painter().layout(label.to_string(), FontId::proportional(14.5), pal.text, w);
        let sub_g = (!sub.is_empty()).then(|| ui.painter().layout(sub.to_string(), FontId::proportional(12.0), pal.muted, w));
        let sh = sub_g.as_ref().map_or(0.0, |g| g.size().y + 2.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, title.size().y + sh), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
        let ty = title.size().y;
        ui.painter().galley(rect.min, title, pal.text);
        if let Some(g) = sub_g {
            ui.painter().galley(rect.min + vec2(0.0, ty + 2.0), g, pal.muted);
        }
        r
    })
    .inner
}

/// A row with a name and a value.
pub fn kv(ui: &mut Ui, pal: &Palette, k: &str, v: impl Into<String>) {
    separator_above(ui, pal);
    let v = v.into();
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{k}: {v}")));
    let kg = elided(ui, k, FontId::proportional(14.0), pal.muted, w * 0.45);
    let vg = elided(ui, &v, bold(14.0), pal.text, w - kg.size().x - 16.0);
    let p = ui.painter();
    p.galley(pos2(r.left(), r.center().y - kg.size().y / 2.0), kg, pal.muted);
    p.galley(pos2(r.right() - vg.size().x, r.center().y - vg.size().y / 2.0), vg, pal.text);
}

/// A row that can be pressed: icon, name, explanation, small icon on the right.
pub struct Item<'a> {
    icon: &'a str,
    title: &'a str,
    sub: &'a str,
    enabled: bool,
    selected: bool,
    trailing: &'a str,
}

impl<'a> Item<'a> {
    pub fn new(icon: &'a str, title: &'a str, sub: &'a str) -> Self {
        Self { icon, title, sub, enabled: true, selected: false, trailing: ic::CARET_RIGHT }
    }
    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    /// Small icon on the right (none if empty).
    pub fn trailing(mut self, t: &'a str) -> Self {
        self.trailing = t;
        self
    }

    pub fn show(self, ui: &mut Ui, pal: &Palette) -> Response {
        let w = ui.available_width();
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let text_w = w - 40.0 - if self.trailing.is_empty() { 6.0 } else { 30.0 };
        let a = if self.enabled { 1.0 } else { 0.45 };
        let sub = (!self.sub.is_empty()).then(|| ui.painter().layout(self.sub.to_string(), FontId::proportional(12.0), pal.muted.gamma_multiply(a), text_w));
        let title_c = if self.selected { pal.ink(ORANGE) } else { pal.text }.gamma_multiply(a);
        let title = elided(ui, self.title, bold(14.0), title_c, text_w);
        let th = title.size().y + sub.as_ref().map_or(0.0, |g| g.size().y + 2.0);
        let (r, resp) = ui.allocate_exact_size(vec2(w, (th + 18.0).max(48.0)), sense);
        let (enabled, selected, name) = (self.enabled, self.selected, self.title);
        resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, name));
        if ui.is_rect_visible(r) {
            let bg = r.expand2(vec2(8.0, 0.0));
            let h = ui.ctx().animate_bool_with_time(resp.id.with("h"), self.enabled && resp.hovered(), 0.12);
            let p = ui.painter();
            if self.selected {
                p.rect_filled(bg, R_CTRL as f32, pal.accent_soft);
            } else if h > 0.0 {
                p.rect_filled(bg, R_CTRL as f32, pal.field.gamma_multiply(h));
            }
            if resp.has_focus() {
                ring(p, bg, R_CTRL as f32, ORANGE);
            }
            let ic_c = if self.selected { pal.ink(ORANGE) } else { pal.muted }.gamma_multiply(a);
            p.text(pos2(r.left() + 12.0, r.center().y), Align2::CENTER_CENTER, self.icon, FontId::proportional(20.0), ic_c);
            let y = r.center().y - th / 2.0;
            let ty = title.size().y;
            p.galley(pos2(r.left() + 36.0, y), title, title_c);
            if let Some(g) = sub {
                p.galley(pos2(r.left() + 36.0, y + ty + 2.0), g, pal.muted);
            }
            if !self.trailing.is_empty() {
                let c = if self.selected { ic_c } else { pal.faint.gamma_multiply(a) };
                p.text(pos2(r.right() - 8.0, r.center().y), Align2::CENTER_CENTER, self.trailing, FontId::proportional(15.0), c);
            }
        }
        if self.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
    }
}

// ---------------------------------------------------------------------------------------------
// Status and selection

/// Status badge.
pub fn pill(ui: &mut Ui, pal: &Palette, text: &str, color: Color32) {
    let ink = pal.ink(color);
    let g = elided(ui, text, bold(13.0), ink, ui.available_width() - 37.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 37.0, 32.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let p = ui.painter();
    p.rect_filled(rect, 16.0, color.gamma_multiply(0.14));
    ring(p, rect, 16.0, color.gamma_multiply(0.28));
    p.circle_filled(pos2(rect.left() + 15.0, rect.center().y), 4.0, color);
    p.galley(pos2(rect.left() + 25.0, rect.center().y - g.size().y / 2.0), g, ink);
}

/// Segmented selector. `fill`: take the full width.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, pal: &Palette, value: &mut T, items: &[(T, &str)], fill: bool) -> bool {
    segmented_h(ui, pal, value, items, fill, 34.0)
}

pub fn segmented_h<T: PartialEq + Copy>(ui: &mut Ui, pal: &Palette, value: &mut T, items: &[(T, &str)], fill: bool, h: f32) -> bool {
    const PAD: f32 = 3.0;
    let mut changed = false;
    let font = |sel: bool| if sel { bold(13.5) } else { FontId::proportional(13.5) };
    let n = items.len() as f32;
    let widths: Vec<f32> = if fill {
        vec![((ui.available_width() - 2.0 * PAD) / n).max(0.0); items.len()]
    } else {
        items.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.to_string(), font(true), pal.text).size().x + 26.0).collect()
    };
    let total: f32 = widths.iter().sum();
    let (rect, whole) = ui.allocate_exact_size(vec2(total + 2.0 * PAD, h + 2.0 * PAD), Sense::hover());
    let outer = R_CTRL as f32 + 2.0;
    ui.painter().rect_filled(rect, outer, pal.field);
    ring(ui.painter(), rect, outer, pal.ring);
    let mut x = rect.left() + PAD;
    for (i, ((v, label), w)) in items.iter().zip(widths).enumerate() {
        let sel = *value == *v;
        let r = Rect::from_min_size(pos2(x, rect.top() + PAD), vec2(w, h));
        x += w;
        let resp = ui.interact(r, whole.id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, sel, *label));
        let c = if sel || resp.hovered() { pal.text } else { pal.muted };
        let g = elided(ui, label, font(sel), c, w - 4.0);
        let p = ui.painter();
        if sel {
            p.rect_filled(r, outer - PAD, if pal.dark { Color32::from_rgb(58, 63, 74) } else { pal.card });
            ring(p, r, outer - PAD, pal.ring);
        }
        if resp.has_focus() {
            ring(p, r, outer - PAD, ORANGE);
        }
        p.galley(r.center() - g.size() / 2.0, g, c);
        if resp.clicked() && !sel {
            *value = *v;
            changed = true;
        }
    }
    changed
}

/// Drop-down list (for the right side of a row). `true` when changed.
pub fn select<T: PartialEq + Copy>(ui: &mut Ui, label: &str, value: &mut T, items: &[(T, &str)], width: f32) -> bool {
    let now = items.iter().find(|(v, _)| v == value).map_or("", |i| i.1);
    let mut changed = false;
    let r = egui::ComboBox::from_id_salt(label).selected_text(now).width(width).height(320.0).show_ui(ui, |ui| {
        for (v, name) in items {
            changed |= ui.selectable_value(value, *v, *name).changed();
        }
    });
    r.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, label));
    changed
}

/// On/off switch (for the right side of a row).
pub fn switch(ui: &mut Ui, pal: &Palette, on: &mut bool, label: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 26.0), Sense::click());
    let v = *on;
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, v, label));
    let t = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    let off = if pal.dark { Color32::from_rgb(58, 63, 74) } else { Color32::from_rgb(208, 214, 222) };
    p.rect_filled(rect, 13.0, lerp_color(off, ORANGE, t));
    if resp.has_focus() {
        ring(p, rect, 13.0, ORANGE);
    }
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    p.circle_filled(pos2(x, rect.center().y + 1.0), 10.5, Color32::from_black_alpha(36));
    p.circle_filled(pos2(x, rect.center().y), 10.0, Color32::WHITE);
    let c = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    if c {
        *on = !*on;
    }
    c
}

/// A switch as a row: name and explanation on the left, switch on the right. Pressing the text toggles it too.
pub fn switch_row(ui: &mut Ui, pal: &Palette, on: &mut bool, label: &str, sub: &str) -> bool {
    let top = ui.cursor().top();
    let mut changed = row(ui, pal, label, sub, |ui| switch(ui, pal, on, label));
    let r = Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right() - 52.0, ui.min_rect().bottom()));
    if ui.interact(r, ui.scope_id().with(("sw", label)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *on = !*on;
        changed = true;
    }
    changed
}

/// Slider: thin rail, round handle.
pub fn slider(ui: &mut Ui, pal: &Palette, value: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64, label: &str) -> bool {
    let (lo, hi) = (*range.start(), range.end().max(range.start() + 1e-9));
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
    let (x0, x1) = (r.left() + 10.0, r.right() - 10.0);
    let before = *value;
    if let Some(p) = resp.interact_pointer_pos() {
        let t = ((p.x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0) as f64;
        let raw = lo + t * (hi - lo);
        *value = if step > 0.0 { (raw / step).round() * step } else { raw }.clamp(lo, hi);
    }
    let v = *value;
    resp.widget_info(|| WidgetInfo::slider(true, v, label));
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    let c = pos2(egui::lerp(x0..=x1, t), r.center().y);
    let p = ui.painter();
    let rail = Rect::from_min_max(pos2(r.left() + 2.0, c.y - 3.0), pos2(r.right() - 2.0, c.y + 3.0));
    p.rect_filled(rail, 3.0, pal.field_hover);
    p.rect_filled(Rect::from_min_max(rail.min, pos2(c.x, rail.bottom())), 3.0, ORANGE);
    let big = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered() || resp.dragged(), 0.12);
    p.circle_filled(c + vec2(0.0, 1.0), 9.5 + big, Color32::from_black_alpha(50));
    p.circle_filled(c, 9.0 + big, Color32::WHITE);
    p.circle_filled(c, 3.5, ORANGE);
    before != v
}

/// A number field of fixed width: changed by dragging or typing. `0,5` is the same as `0.5`: phone keyboards in Turkish and German write a comma.
pub fn num(ui: &mut Ui, pal: &Palette, value: &mut f64, range: std::ops::RangeInclusive<f64>, speed: f64, suffix: &str, width: f32) -> Response {
    let r = ui.add_sized(
        [width, 36.0],
        egui::DragValue::new(value).range(range).speed(speed).suffix(suffix.to_string()).max_decimals(2).custom_parser(|s| s.trim().replace('−', "-").replace(',', ".").parse().ok()),
    );
    ring(ui.painter(), r.rect, R_CTRL as f32, if r.has_focus() { ORANGE } else { pal.ring });
    keep_in_sight(ui, &r, r.rect);
    r
}

/// The keyboard of a phone takes half of the screen: the field that is typed in must not end up under it.
fn keep_in_sight(ui: &Ui, field: &Response, rect: Rect) {
    if !field.has_focus() {
        return;
    }
    let (high, now, new) = (ui.ctx().content_rect().height(), ui.ctx().cumulative_pass_nr(), field.gained_focus());
    let (_, since) = ui.data_mut(|d| {
        let seen = d.get_temp_mut_or(field.id.with("room"), (0.0, now));
        if new || seen.0 != high {
            *seen = (high, now);
        }
        *seen
    });
    // Looked at again a little later, because a dialog takes its new size and place first. Not in every frame: the page moves two frames after
    // it was asked to, and would be moved twice
    let after = now - since;
    if after <= 8 {
        if after.is_multiple_of(4) {
            ui.scroll_to_rect_animation(rect.expand(8.0), None, egui::style::ScrollAnimation::none());
        }
        ui.ctx().request_repaint();
    }
}

/// Whether Enter was pressed in a text field.
pub fn entered(ui: &Ui, field: &Response) -> bool {
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// A single-line text field.
pub struct Field<'a> {
    pub hint: &'a str,
    pub width: f32,
    pub height: f32,
    pub mono: bool,
    /// Shows dots instead of what is typed.
    pub secret: bool,
    pub enabled: bool,
}

/// The code on the label while it is typed: capital letters without dashes. The dashes are only drawn (`Field::show_code`), so the cursor
/// never has to step over them and a phone's keyboard sees the text it wrote.
struct Code<'a> {
    letters: &'a mut String,
    /// The link in the QR was pasted instead of the code alone.
    link: Option<String>,
}

impl TextBuffer for Code<'_> {
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        self.letters
    }
    fn insert_text(&mut self, text: &str, at: CharIndex) -> usize {
        let code = match text.rsplit_once(Secret::LINK) {
            Some((_, code)) => {
                self.link = Some(text.into());
                code
            }
            None => text,
        };
        let new: String = Secret::letters(code).take(Secret::LEN).collect();
        if new.len() == Secret::LEN {
            *self.letters = new; // a whole code takes the place of what was there
            return Secret::LEN.saturating_sub(at.0);
        }
        let new = &new[..new.len().min(Secret::LEN.saturating_sub(self.letters.len()))];
        self.letters.insert_text(new, at)
    }
    fn delete_char_range(&mut self, range: std::ops::Range<CharIndex>) {
        self.letters.delete_char_range(range);
    }
    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Code<'static>>()
    }
}

/// Room for the drawn dash between two groups of the code.
const DASH: f32 = 11.0;
/// Width of the paste button in the box of the code.
const PASTE: f32 = 44.0;

impl Field<'_> {
    pub fn show(self, ui: &mut Ui, pal: &Palette, value: &mut String) -> Response {
        self.draw(ui, pal, value, false)
    }

    /// For the code on the label: writes capitals and splits them into groups of four by itself. If the link in the QR was pasted, returns it.
    pub fn show_code(self, ui: &mut Ui, pal: &Palette, value: &mut String) -> Option<String> {
        let mut code = Code { letters: value, link: None };
        self.draw(ui, pal, &mut code, true);
        code.link
    }

    fn draw(self, ui: &mut Ui, pal: &Palette, value: &mut dyn TextBuffer, code: bool) -> Response {
        let font = if self.mono { FontId::monospace(13.0) } else { FontId::proportional(14.5) };
        let (rect, whole) = ui.allocate_exact_size(vec2(self.width, self.height), Sense::CLICK);
        ui.painter().rect_filled(rect, R_CTRL as f32, if self.enabled { pal.field } else { pal.field.gamma_multiply(0.7) });
        // The line of text is exactly in the middle of the box
        let line = ui.painter().layout_no_wrap("0".into(), font.clone(), pal.text).size().y;
        // A finger has no Ctrl+V: the code gets a button inside its box
        let touch = ui.input(egui::InputState::has_touch_screen);
        let button = Rect::from_min_max(pos2(rect.right() - if code && touch { PASTE } else { 0.0 }, rect.top()), rect.max);
        let inner = Rect::from_center_size(rect.center(), vec2(self.width - 24.0, line)).with_max_x(button.left().min(rect.right() - 12.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
        child.spacing_mut().interact_size.y = line;
        let id = child.next_auto_id();
        let pasted = crate::paste::take(id).filter(|_| self.enabled);
        if let Some(text) = &pasted {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let end = CCursor::new(value.as_str().chars().count());
            let marked = state.cursor.char_range().map_or([end; 2], |r| r.sorted_cursors()).map(|c| if c.index < end.index { c } else { end });
            let mut at = value.delete_selected_ccursor_range(marked);
            value.insert_text_at(&mut at, text, usize::MAX);
            state.cursor.set_char_range(Some(CCursorRange::one(at)));
            state.store(ui.ctx(), id);
        }
        let mut groups = |ui: &Ui, text: &dyn TextBuffer, _: f32| {
            let mut job = LayoutJob::default();
            for (i, c) in text.as_str().chars().enumerate() {
                let gap = if i > 0 && i % 4 == 0 { DASH } else { 0.0 };
                job.append(c.encode_utf8(&mut [0; 4]), gap, egui::TextFormat::simple(font.clone(), pal.text));
            }
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let mut edit = egui::TextEdit::singleline(value);
        if code {
            edit = edit.layouter(&mut groups);
        }
        let edit = edit.id(id).frame(Frame::NONE).margin(Margin::ZERO).font(font.clone()).password(self.secret).hint_text(RichText::new(self.hint).color(pal.faint)).desired_width(inner.width());
        let shown = child.add_enabled_ui(self.enabled, |ui| edit.show(ui)).inner;
        let mut r = shown.response.response;
        if code {
            let wide = ui.painter().layout_no_wrap("0".into(), font.clone(), pal.text).size().x;
            let n = shown.galley.text().chars().count();
            for k in (4..n).step_by(4).zip(1u8..).map(|(i, k)| i as f32 * wide + (f32::from(k) - 0.5) * DASH) {
                child.painter().with_clip_rect(shown.text_clip_rect).text(shown.galley_pos + vec2(k, line / 2.0), Align2::CENTER_CENTER, "-", font.clone(), pal.muted);
            }
        }
        if pasted.is_some() {
            r.mark_changed();
        }
        if self.enabled {
            // The line of text is thinner than the box: a tap next to it counts too
            if whole.clicked() {
                r.request_focus();
            }
            if button.width() > 0.0 {
                let b = ui.interact(button, id.with("paste"), Sense::click()).on_hover_text(t!("Paste"));
                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, t!("Paste")));
                ui.painter().text(button.center(), Align2::CENTER_CENTER, ic::CLIPBOARD_TEXT, FontId::proportional(18.0), if b.is_pointer_button_down_on() { pal.text } else { pal.muted });
                if b.clicked() {
                    crate::paste::ask(ui.ctx(), id);
                }
            }
            // Right click, or a long press on a phone. The browser of a computer has Ctrl+V and would only open its small window
            for area in [&r, &whole].into_iter().filter(|_| touch || !cfg!(target_arch = "wasm32")) {
                area.context_menu(|ui| {
                    if ui.button(t!("Paste")).clicked() {
                        crate::paste::ask(ui.ctx(), r.id);
                        ui.close();
                    }
                });
            }
        }
        keep_in_sight(ui, &r, rect);
        ring(ui.painter(), rect, R_CTRL as f32, if r.has_focus() { ORANGE } else { pal.ring });
        r
    }
}

pub fn progress(ui: &mut Ui, pal: &Palette, f: f32, color: Color32) {
    progress_h(ui, pal, f, color, 8.0);
}

pub fn progress_h(ui: &mut Ui, pal: &Palette, f: f32, color: Color32, h: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, h / 2.0, pal.field_hover);
    let mut done = r;
    done.set_width((r.width() * f.clamp(0.0, 1.0)).max(if f > 0.0 { h } else { 0.0 }));
    if done.width() > 0.0 {
        ui.painter().rect_filled(done, h / 2.0, color);
    }
}

pub fn steps(ui: &mut Ui, pal: &Palette, items: &[&str], done: usize) {
    for (i, t) in items.iter().enumerate() {
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, *t));
        let c = pos2(r.left() + 12.0, r.center().y);
        let (fill, fg) = match i.cmp(&done) {
            std::cmp::Ordering::Less => (GREEN, Color32::WHITE),
            std::cmp::Ordering::Equal => (ORANGE, pal.on_accent()),
            std::cmp::Ordering::Greater => (pal.field_hover, pal.muted),
        };
        let g = elided(ui, t, if i == done { bold(14.0) } else { FontId::proportional(14.0) }, if i <= done { pal.text } else { pal.muted }, w - 34.0);
        let p = ui.painter();
        p.circle_filled(c, 11.0, fill);
        if i < done {
            p.text(c, Align2::CENTER_CENTER, ic::CHECK, FontId::proportional(13.0), fg);
        } else {
            p.text(c, Align2::CENTER_CENTER, format!("{}", i + 1), bold(12.0), fg);
        }
        p.galley(pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, pal.text);
    }
}

/// An icon and a single line of text (checklist).
pub fn check_line(ui: &mut Ui, pal: &Palette, icon: &str, color: Color32, text: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let g = elided(ui, text, FontId::proportional(14.0), pal.text, r.width() - 30.0);
    ui.painter().text(pos2(r.left() + 9.0, r.center().y), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), pal.ink(color));
    ui.painter().galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, pal.text);
}

/// Warning/information box.
pub fn note(ui: &mut Ui, pal: &Palette, icon: &str, color: Color32, text: &str) {
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_string(), FontId::proportional(13.0), pal.text, w - 50.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let p = ui.painter();
    p.rect_filled(r, R_CTRL as f32, color.gamma_multiply(0.11));
    ring(p, r, R_CTRL as f32, color.gamma_multiply(0.22));
    p.text(pos2(r.left() + 20.0, r.top() + 18.0), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), pal.ink(color));
    p.galley(pos2(r.left() + 38.0, r.top() + 10.0), g, pal.text);
}

pub fn logo(ui: &mut Ui, size: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, size * 0.28, ORANGE);
    p.text(r.center(), Align2::CENTER_CENTER, ic::FIRE, FontId::new(size * 0.6, fill_family()), Color32::WHITE);
}

// ---------------------------------------------------------------------------------------------
// Layout

/// Two equal columns (egui's `columns` justifies the text; here it stays left-aligned).
pub fn two_cols(ui: &mut Ui, gap: f32, add: impl FnOnce(&mut Ui, &mut Ui)) {
    let w = ((ui.available_width() - gap) / 2.0).floor();
    let top: Pos2 = ui.cursor().min;
    let h = ui.available_height().max(0.0);
    let col = |i: f32| Rect::from_min_size(top + vec2(i * (w + gap), 0.0), vec2(w, h));
    let mut l = ui.new_child(UiBuilder::new().id_salt("left-column").max_rect(col(0.0)).layout(Layout::top_down(Align::Min)));
    let mut r = ui.new_child(UiBuilder::new().id_salt("right-column").max_rect(col(1.0)).layout(Layout::top_down(Align::Min)));
    add(&mut l, &mut r);
    let used: Vec2 = vec2(2.0 * w + gap, l.min_rect().height().max(r.min_rect().height()));
    ui.advance_cursor_after_rect(Rect::from_min_size(top, used));
}

/// Two halves of a dialog: `add` is called for the first (`false`), then for the second (`true`). Side by side when `wide`, else one below the other.
pub fn halves(ui: &mut Ui, wide: bool, mut add: impl FnMut(&mut Ui, bool)) {
    if wide {
        two_cols(ui, 16.0, |l, r| {
            add(l, false);
            add(r, true);
        });
    } else {
        add(ui, false);
        add(ui, true);
    }
}

/// Look of the dialog.
pub struct Dialog<'a> {
    pub id: &'a str,
    /// On a phone it becomes a sheet that comes up from the bottom of the screen.
    pub phone: bool,
    pub width: f32,
    pub title: &'a str,
    pub sub: &'a str,
}

impl Dialog<'_> {
    /// Title, close button and body. Returns `true` if closing was asked for.
    pub fn show(self, ctx: &egui::Context, pal: &Palette, body: impl FnOnce(&mut Ui)) -> bool {
        let mut body = Some(body);
        self.paint(ctx, pal, 0.0, |ui, _| {
            if let Some(b) = body.take() {
                b(ui);
            }
        })
    }

    /// A dialog with a row of buttons at the bottom: the body scrolls on short screens and the buttons are always visible. `add` is called
    /// first for the body (`false`), then for the buttons (`true`).
    pub fn show_with(self, ctx: &egui::Context, pal: &Palette, add: impl FnMut(&mut Ui, bool)) -> bool {
        self.paint(ctx, pal, H_LG + 10.0, add)
    }

    fn paint(self, ctx: &egui::Context, pal: &Palette, foot: f32, mut add: impl FnMut(&mut Ui, bool)) -> bool {
        const M: f32 = 20.0;
        let screen = ctx.content_rect();
        let width = if self.phone { screen.width() - 16.0 - 2.0 * M } else { self.width.min(screen.width() - 24.0 - 2.0 * M) };
        let id = egui::Id::unique(self.id);
        let mut area = egui::Modal::default_area(id);
        if self.phone {
            area = area.anchor(Align2::CENTER_BOTTOM, vec2(0.0, -8.0));
        }
        let mut close = false;
        let mut shadow = pal.elevation();
        shadow.color = Color32::from_black_alpha(if pal.dark { 180 } else { 60 });
        let frame = Frame::new().fill(pal.card).corner_radius(20).shadow(shadow).inner_margin(Margin::same(M as i8));
        let backdrop = Color32::from_black_alpha(if pal.dark { 150 } else { 90 });
        let modal = egui::Modal::new(id).area(area).backdrop_color(backdrop).frame(frame).show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.allocate_ui_with_layout(vec2(width, 36.0), Layout::right_to_left(Align::Center), |ui| {
                close = Btn::new("").icon(ic::X).height(36.0).tip(t!("Close")).show(ui, pal).clicked();
                let w = ui.available_width();
                let g = elided(ui, self.title, bold(19.0), pal.text, w);
                let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, self.title));
                ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, pal.text);
            });
            if !self.sub.is_empty() {
                hint(ui, pal, self.sub);
            }
            let above = ui.cursor().top() - ui.min_rect().top();
            let max = (screen.height() - 2.0 * M - 16.0 - above - foot).max(100.0);
            // min_scrolled_height: when the body grows so does the dialog, and the buttons do not end up below the scroll area
            egui::ScrollArea::vertical().max_height(max).min_scrolled_height(max).show(ui, |ui| {
                ui.set_width(width);
                // So that rings are not clipped at the edge of the scroll area
                Frame::new().inner_margin(Margin::same(1)).show(ui, |ui| add(ui, false));
            });
            if foot > 0.0 {
                add(ui, true);
            }
        });
        ring(&ctx.layer_painter(modal.response.layer_id), modal.response.rect, 20.0, pal.ring);
        // The back key of a phone closes the topmost dialog
        let back = modal.is_top_modal && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack));
        modal.should_close() || close || back
    }
}
