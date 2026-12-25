//! Drawing preview: grid, sheet or aligned plate, cutting paths, trail, torch, resume
//! point. The wheel or two fingers zoom, dragging pans, a double tap fits.
//! A right click or a long press picks a point (take the torch there, resume from there).

use crate::theme::*;
use egui::{Align2, Color32, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, Vec2, pos2, vec2};
use sts_core::job::Plate;
use sts_core::t;
use sts_core::{Kind, P, Path, Program};

pub struct View {
    /// mm per screen pixel.
    scale: f32,
    /// The point in mm at the centre of the screen.
    center: Vec2,
    fit_pending: bool,
    /// The user has panned or zoomed: the view must survive a change of window size.
    moved: bool,
    size: Vec2,
    /// Without a file (the job is on another device): how far the drawing had to reach at the last fit.
    reach: [f64; 4],
    pub show_rapids: bool,
    /// Point picked with a right click / long press (mm).
    pub picked: Option<P>,
}

impl Default for View {
    fn default() -> Self {
        Self { scale: 1.0, center: Vec2::ZERO, fit_pending: true, moved: false, size: Vec2::ZERO, reach: [0.0; 4], show_rapids: true, picked: None }
    }
}

pub struct Scene<'a> {
    pub pal: &'a Palette,
    pub program: Option<&'a Program>,
    pub paths: &'a [Path],
    pub trail: &'a [Vec<P>],
    pub tool: Option<P>,
    pub torch: bool,
    pub time: f64,
    pub plate: Option<&'a Plate>,
    /// Plate points taken (shown before the alignment is finished too).
    pub plate_pts: &'a [P],
    /// Resume point.
    pub resume: Option<P>,
    /// Phone: legend and texts are small, margins narrow.
    pub compact: bool,
    /// Small drawing in a dialog: no file bar above it, no legend.
    pub mini: bool,
}

/// How far a trail reaches from zero, left, down, right and up; in steps, so that the view does not zoom out all the time while it grows.
fn reach(trail: &[Vec<P>]) -> [f64; 4] {
    let step = |mm: f64| if mm < 1.0 { 0.0 } else { (0..12).map(|i| 100.0 * f64::from(1 << i)).find(|s| *s >= mm).unwrap_or(1e5) };
    let far = |side: fn(&P) -> f64| step(trail.iter().flatten().map(side).fold(0.0, f64::max));
    [-far(|p| -p.x), -far(|p| -p.y), far(|p| p.x), far(|p| p.y)]
}

/// Below these heights the legend, then the name of the sheet too would take the place of the drawing.
const LEGEND_MIN_H: f32 = 240.0;
pub const LOW: f32 = 150.0;

impl View {
    pub fn fit_next(&mut self) {
        self.fit_pending = true;
    }

    /// The point (mm) that was clicked in the last drawing.
    pub fn clicked(&self, resp: &Response) -> Option<P> {
        resp.interact_pointer_pos().filter(|_| resp.clicked()).map(|p| self.to_mm(resp.rect, p))
    }

    fn to_screen(&self, rect: Rect, p: P) -> Pos2 {
        let c = rect.center();
        pos2(c.x + (p.x as f32 - self.center.x) / self.scale, c.y - (p.y as f32 - self.center.y) / self.scale)
    }

    /// The line on the screen. Points too close together to be seen are left out: arcs come with enough of them for the closest zoom, and
    /// on a sheet with thousands of holes they would be most of the picture.
    fn line(&self, rect: Rect, pts: &[P]) -> Vec<Pos2> {
        let mut out: Vec<Pos2> = Vec::new();
        for (i, p) in pts.iter().enumerate() {
            let p = self.to_screen(rect, *p);
            if i + 1 == pts.len() || out.last().is_none_or(|last| last.distance(p) > 1.5) {
                out.push(p);
            }
        }
        out
    }

    fn to_mm(&self, rect: Rect, s: Pos2) -> P {
        let c = rect.center();
        P::new(((s.x - c.x) * self.scale + self.center.x) as f64, (-(s.y - c.y) * self.scale + self.center.y) as f64)
    }

    fn fit(&mut self, rect: Rect, scene: &Scene) {
        let mut pts: Vec<P> = vec![P::default()];
        if let Some(p) = scene.program {
            if let Some(b) = p.bounds() {
                pts.extend([b.min, b.max]);
            }
            if scene.plate.is_none()
                && let Some(s) = &p.sheet
            {
                pts.push(P::new(s.width, s.height));
            }
        }
        if let Some(c) = scene.plate.and_then(|p| p.corners()) {
            pts.extend(c);
        }
        pts.extend_from_slice(scene.plate_pts);
        if self.reach != [0.0; 4] {
            pts.extend([P::new(self.reach[0], self.reach[1]), P::new(self.reach[2], self.reach[3])]);
        }
        let empty = pts.len() == 1;
        if empty {
            pts.push(P::new(300.0, 300.0));
        }
        let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
        let w = (x1 - x0).max(1.0) as f32;
        let h = (y1 - y0).max(1.0) as f32;
        // Leave room for the file bar and the sheet label at the top and the legend at the bottom
        let (side, top, bottom) = match scene {
            Scene { mini: true, .. } => (22.0, 24.0, 18.0),
            Scene { compact: true, .. } if rect.height() < LOW => (22.0, 58.0, 14.0),
            Scene { compact: true, .. } => (22.0, 74.0, if rect.height() < LEGEND_MIN_H { 18.0 } else { 58.0 }),
            _ => (36.0, 92.0, 60.0),
        };
        let free = vec2((rect.width() - 2.0 * side).max(40.0), (rect.height() - top - bottom).max(40.0));
        self.scale = (w / free.x).max(h / free.y);
        let shift = (top - bottom) / 2.0 * self.scale; // put the drawing in the middle of the free area
        self.center = vec2(((x0 + x1) / 2.0) as f32, ((y0 + y1) / 2.0) as f32 + shift);
        if empty {
            // Work zero in the lower left corner, clear of the "Open file" button
            self.center = vec2(rect.width() / 2.0 - side, rect.height() / 2.0 - side) * self.scale;
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, scene: &Scene) -> Response {
        let pal = scene.pal;
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let reach = if scene.program.is_none() { reach(scene.trail) } else { [0.0; 4] };
        let grew = std::mem::replace(&mut self.reach, reach) != reach;
        if self.fit_pending || (!self.moved && grew) || resp.double_clicked() || (!self.moved && self.size != rect.size()) {
            self.fit(rect, scene);
            self.fit_pending = false;
            self.moved = false;
        }
        self.size = rect.size();
        if resp.dragged_by(egui::PointerButton::Primary) || resp.dragged_by(egui::PointerButton::Middle) {
            self.center -= vec2(resp.drag_delta().x, -resp.drag_delta().y) * self.scale;
            self.moved = true;
        }
        if let Some(hover) = resp.hover_pos() {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = (-scroll * 0.002).exp() / zoom;
            if (factor - 1.0).abs() > 1e-4 {
                self.moved = true;
                let before = self.to_mm(rect, hover);
                self.scale = (self.scale * factor).clamp(0.005, 50.0);
                let after = self.to_mm(rect, hover);
                self.center += vec2((before.x - after.x) as f32, (before.y - after.y) as f32);
            }
        }
        if (resp.secondary_clicked() || resp.long_touched())
            && let Some(p) = resp.interact_pointer_pos()
        {
            self.picked = Some(self.to_mm(rect, p));
        }

        let painter = ui.painter_at(rect.expand(1.0));
        crate::widgets::ring(&painter, rect, R_CARD as f32, pal.ring);
        painter.rect_filled(rect, R_CARD as f32, pal.canvas);
        let painter = ui.painter_at(rect.shrink(1.0));
        self.grid(&painter, rect, pal);

        // Plate: the measured corners if aligned, otherwise the sheet from the file
        match (scene.plate.and_then(|p| p.corners()), scene.plate) {
            (Some(c), Some(pl)) => {
                let pts: Vec<Pos2> = c.iter().map(|p| self.to_screen(rect, *p)).collect();
                painter.add(Shape::convex_polygon(pts.clone(), pal.sheet_fill, Stroke::NONE));
                painter.add(Shape::closed_line(pts.clone(), Stroke::new(1.5, GREEN.gamma_multiply(0.8))));
                let s = pl.size.unwrap_or_default();
                let top = pts.iter().fold(pts[3], |a, b| if b.y < a.y { *b } else { a });
                let at = if top.x > rect.center().x { Align2::RIGHT_BOTTOM } else { Align2::LEFT_BOTTOM };
                painter.text(top - vec2(0.0, 6.0), at, t!("Plate {:.0} × {:.0} mm, {:.2}°", s.x, s.y, pl.angle_deg), FontId::proportional(12.0), pal.ink(GREEN));
            }
            (None, Some(pl)) => {
                // A single edge only
                let [a, b] = [0, 1].map(|i| self.to_screen(rect, scene.plate_pts.get(i).copied().unwrap_or(pl.origin)));
                painter.line_segment([a, b], Stroke::new(2.0, GREEN));
                // Keep the text on screen: below the middle of the line
                painter.text(a + (b - a) * 0.5 + vec2(0.0, 8.0), Align2::CENTER_TOP, format!("{:.2}°", pl.angle_deg), FontId::proportional(12.5), pal.ink(GREEN));
            }
            _ => {
                if let Some(s) = scene.program.and_then(|p| p.sheet.as_ref()) {
                    let r = Rect::from_two_pos(self.to_screen(rect, P::new(0.0, 0.0)), self.to_screen(rect, P::new(s.width, s.height)));
                    painter.rect_filled(r, 4.0, pal.sheet_fill);
                    painter.rect_stroke(r, 4.0, Stroke::new(1.2, pal.sheet_line), egui::StrokeKind::Inside);
                    if scene.mini || rect.height() >= LOW {
                        painter.text(r.left_top() - vec2(-2.0, 6.0), Align2::LEFT_BOTTOM, t!("Sheet {} × {} mm", s.width, s.height), FontId::proportional(12.0), pal.muted);
                    }
                }
            }
        }
        for (i, p) in scene.plate_pts.iter().enumerate() {
            let c = self.to_screen(rect, *p);
            painter.circle_filled(c, 9.0, GREEN);
            painter.text(c, Align2::CENTER_CENTER, format!("{}", i + 1), FontId::proportional(11.5), Color32::WHITE);
        }

        // Job zero
        let o = self.to_screen(rect, P::default());
        for (d, name, c) in [(vec2(26.0, 0.0), "X", X_COL), (vec2(0.0, -26.0), "Y", Y_COL)] {
            painter.line_segment([o, o + d], Stroke::new(2.0, c));
            painter.text(o + d * 1.38, Align2::CENTER_CENTER, name, bold(11.0), c);
        }
        painter.circle_filled(o, 3.0, pal.text);

        // The order matters: rapids at the bottom, the cut above them, then the trail, and pierce points on top
        let cut_w = (1.2 / self.scale).clamp(1.6, 2.6);
        if self.show_rapids {
            for path in scene.paths.iter().filter(|p| p.kind == Kind::Rapid) {
                let pts = self.line(rect, &path.points);
                if let [a, .., b] = pts.as_slice() {
                    arrow(&painter, *a, *b, pal.rapid);
                }
                painter.add(Shape::line(pts, Stroke::new(1.0, pal.rapid)));
            }
        }
        for path in scene.paths.iter().filter(|p| p.kind != Kind::Rapid) {
            let (w, c) = if path.kind == Kind::Cut { (cut_w, pal.cut) } else { (1.4, MAGENTA) };
            let pts = self.line(rect, &path.points);
            direction(&painter, &pts, c);
            painter.add(Shape::line(pts, Stroke::new(w, c)));
        }
        for seg in scene.trail.iter().filter(|s| s.len() > 1) {
            painter.add(Shape::line(self.line(rect, seg), Stroke::new(cut_w + 0.8, pal.done)));
        }
        // Pierce: where the torch fires. Grows a little when zoomed in, and does not clutter the drawing from afar.
        let pr = (1.6 / self.scale).clamp(if scene.compact { 1.8 } else { 2.3 }, 4.5);
        for path in scene.paths.iter().filter(|p| p.kind == Kind::Cut) {
            if let Some(p) = path.points.first() {
                let c = self.to_screen(rect, *p);
                painter.circle_filled(c, pr + 1.0, pal.canvas);
                painter.circle_filled(c, pr, pal.pierce);
            }
        }

        // Resume point
        if let Some(r) = scene.resume {
            let c = self.to_screen(rect, r);
            painter.circle_filled(c, 12.0, BLUE.gamma_multiply(0.18));
            painter.circle_stroke(c, 8.0, Stroke::new(2.5, BLUE));
            painter.line_segment([c - vec2(14.0, 0.0), c + vec2(14.0, 0.0)], Stroke::new(1.5, BLUE));
            painter.line_segment([c - vec2(0.0, 14.0), c + vec2(0.0, 14.0)], Stroke::new(1.5, BLUE));
        }
        if let Some(p) = self.picked {
            let c = self.to_screen(rect, p);
            painter.circle_stroke(c, 6.0, Stroke::new(2.0, pal.text));
        }

        // Torch
        if let Some(t) = scene.tool {
            let c = self.to_screen(rect, t);
            if scene.torch {
                let pulse = (scene.time * 8.0).sin() as f32 * 0.5 + 0.5;
                for (r, a) in [(20.0, 26u8), (12.0, 60), (7.0, 150)] {
                    painter.circle_filled(c, r + pulse * 3.0, Color32::from_rgba_unmultiplied(255, 110, 20, a));
                }
                painter.circle_filled(c, 3.5, Color32::WHITE);
            } else {
                painter.circle_filled(c, 9.0, BLUE.gamma_multiply(0.16));
                painter.circle_stroke(c, 9.0, Stroke::new(1.8, BLUE));
                painter.circle_filled(c, 2.6, BLUE);
            }
        }

        if scene.mini || scene.compact && rect.height() < LEGEND_MIN_H {
            return resp;
        }
        let legend = self.legend(&painter, rect, scene);
        // Bottom right: cursor coordinates, or the grid spacing without a cursor
        let info = match resp.hover_pos() {
            Some(h) => {
                let m = self.to_mm(rect, h);
                format!("X {:.1}   Y {:.1}", m.x, m.y)
            }
            None => t!("Grid {} mm", self.grid_step()),
        };
        let info = Chip::new(&painter, pal, rect.right_bottom() - vec2(12.0, 12.0), Align2::RIGHT_BOTTOM, vec![(None, info)], scene.compact);
        // On a narrow screen with a long legend the grid text is not drawn
        if !legend.is_some_and(|l| l.expand(6.0).intersects(info.rect)) {
            info.paint(&painter, pal);
        }
        resp
    }

    /// Legend of the line colours. Only what is on screen is listed.
    fn legend(&self, painter: &egui::Painter, rect: Rect, scene: &Scene) -> Option<Rect> {
        let pal = scene.pal;
        let has = |k: Kind| scene.paths.iter().any(|p| p.kind == k);
        let mut items = Vec::new();
        if has(Kind::Cut) {
            items.push((Some((pal.cut, Mark::Line)), t!("Cut").to_string()));
            items.push((Some((pal.pierce, Mark::Dot)), t!("Pierces").to_string()));
        }
        if !scene.trail.is_empty() {
            items.push((Some((pal.done, Mark::Line)), t!("Cut so far").to_string()));
        }
        if self.show_rapids && has(Kind::Rapid) {
            items.push((Some((pal.muted, Mark::Thin)), t!("Rapid").to_string()));
        }
        if has(Kind::Mark) {
            items.push((Some((MAGENTA, Mark::Line)), if scene.compact { t!("Mark") } else { t!("Marking") }.to_string()));
        }
        if items.is_empty() {
            return None;
        }
        // What does not fit a narrow screen is left out from the end
        loop {
            let c = Chip::new(painter, pal, rect.left_bottom() + vec2(12.0, -12.0), Align2::LEFT_BOTTOM, items.clone(), scene.compact);
            if c.rect.right() <= rect.right() - 12.0 || items.pop().is_none() {
                c.paint(painter, pal);
                return Some(c.rect);
            }
        }
    }

    /// Grid spacing (mm) in 1-2-5 steps that comes to ~48 pixels on screen.
    fn grid_step(&self) -> f32 {
        const STEPS: [f32; 10] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0];
        STEPS.into_iter().find(|s| *s >= 48.0 * self.scale).unwrap_or(1000.0)
    }

    fn grid(&self, painter: &egui::Painter, rect: Rect, pal: &Palette) {
        let step = self.grid_step();
        let a = self.to_mm(rect, rect.left_bottom());
        let b = self.to_mm(rect, rect.right_top());
        let mut x = (a.x as f32 / step).floor() * step;
        while x <= b.x as f32 {
            let sx = self.to_screen(rect, P::new(x as f64, 0.0)).x;
            let c = if (x / step).round() as i64 % 5 == 0 { pal.grid_major } else { pal.grid_minor };
            painter.line_segment([pos2(sx, rect.top()), pos2(sx, rect.bottom())], Stroke::new(1.0, c));
            x += step;
        }
        let mut y = (a.y as f32 / step).floor() * step;
        while y <= b.y as f32 {
            let sy = self.to_screen(rect, P::new(0.0, y as f64)).y;
            let c = if (y / step).round() as i64 % 5 == 0 { pal.grid_major } else { pal.grid_minor };
            painter.line_segment([pos2(rect.left(), sy), pos2(rect.right(), sy)], Stroke::new(1.0, c));
            y += step;
        }
    }
}

/// The mark in the legend.
#[derive(Clone, Copy)]
enum Mark {
    Line,
    Thin,
    Dot,
}

type Legend = (Option<(Color32, Mark)>, String);
type Laid = (Option<(Color32, Mark)>, std::sync::Arc<egui::Galley>);

/// A small translucent box in a corner of the preview.
struct Chip {
    rect: Rect,
    size: f32,
    items: Vec<Laid>,
}

impl Chip {
    fn new(painter: &egui::Painter, pal: &Palette, at: Pos2, anchor: Align2, items: Vec<Legend>, compact: bool) -> Self {
        let size = if compact { 11.0 } else { 12.5 };
        let items: Vec<_> = items.into_iter().map(|(m, t)| (m, painter.layout_no_wrap(t, FontId::proportional(size), pal.muted))).collect();
        let w: f32 = items.iter().map(|(m, g)| Self::mark_width(m) + g.size().x).sum::<f32>() + size * (items.len() as f32 - 1.0) + 2.0 * (size - 1.0);
        Self { rect: anchor.anchor_size(at, vec2(w, size * 2.0 + 4.0)), size, items }
    }

    fn mark_width(m: &Option<(Color32, Mark)>) -> f32 {
        match m {
            None => 0.0,
            Some((_, Mark::Dot)) => 12.0,
            Some(_) => 18.0,
        }
    }

    fn paint(&self, painter: &egui::Painter, pal: &Palette) {
        painter.rect_filled(self.rect, 9.0, pal.glass);
        crate::widgets::ring(painter, self.rect, 9.0, pal.ring);
        let mut x = self.rect.left() + self.size - 1.0;
        let y = self.rect.center().y;
        for (m, g) in &self.items {
            match m {
                Some((c, Mark::Dot)) => {
                    painter.circle_filled(pos2(x + 4.0, y), 3.5, *c);
                }
                Some((c, k)) => {
                    let h = if matches!(k, Mark::Thin) { 1.0 } else { 3.0 };
                    painter.rect_filled(Rect::from_center_size(pos2(x + 6.5, y), vec2(13.0, h)), h / 2.0, *c);
                }
                None => {}
            }
            x += Self::mark_width(m);
            painter.galley(pos2(x, y - g.size().y / 2.0), g.clone(), pal.muted);
            x += g.size().x + self.size;
        }
    }
}

/// A small direction arrow in the middle of a rapid (not on short ones).
fn arrow(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32) {
    let d = b - a;
    let len = d.length();
    if len < 70.0 {
        return;
    }
    head(painter, a + d * 0.5, d / len, 3.6, color);
}

fn head(painter: &egui::Painter, m: Pos2, dir: Vec2, k: f32, color: Color32) {
    let n = vec2(-dir.y, dir.x);
    painter.add(Shape::convex_polygon(vec![m + dir * k * 1.25, m - dir * k + n * k, m - dir * k - n * k], color, Stroke::NONE));
}

/// Cutting direction: an arrow a little after the pierce point. Not drawn on a contour that is small on screen.
fn direction(painter: &egui::Painter, pts: &[Pos2], color: Color32) {
    let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    if total < 170.0 {
        return;
    }
    let mut left = (total * 0.12).clamp(34.0, 90.0);
    for w in pts.windows(2) {
        let l = w[0].distance(w[1]);
        if l > left && l > 0.01 {
            let dir = (w[1] - w[0]) / l;
            head(painter, w[0] + dir * left, dir, 4.0, color);
            return;
        }
        left -= l;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_of_a_watcher_grows_in_steps() {
        assert_eq!(reach(&[]), [0.0; 4]);
        assert_eq!(reach(&[vec![P::new(20.0, 80.0)], vec![P::new(110.0, -3.0)]]), [0.0, -100.0, 200.0, 100.0]);
        assert_eq!(reach(&[vec![P::new(199.0, 0.0)]]), reach(&[vec![P::new(150.0, 0.2)]]));
        assert_eq!(reach(&[vec![P::new(f64::INFINITY, 0.0)]])[2], 1e5);
    }
}
