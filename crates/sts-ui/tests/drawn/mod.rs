//! What is painted on top of what, from the shapes of a frame.

use egui::{Rect, Shape};

/// Texts that another text or a filled box (a button, a field) is drawn over in part. A box that hides a text completely is a layer above it.
pub fn drawn_over(out: &egui::FullOutput) -> Vec<String> {
    let (mut texts, mut found): (Vec<(Rect, String)>, _) = (Vec::new(), Vec::new());
    for c in &out.shapes {
        let mut todo = vec![&c.shape];
        while let Some(s) = todo.pop() {
            match s {
                Shape::Vec(v) => todo.extend(v.iter().rev()),
                Shape::Rect(b) if b.fill.a() == 255 => {
                    let b = b.rect.intersect(c.clip_rect);
                    texts.retain(|(t, _)| !b.expand(1.0).contains_rect(*t));
                    found.extend(texts.iter().filter(|(t, _)| b.intersects(t.shrink(2.0))).map(|(_, s)| format!("a box over {s:?}")));
                }
                Shape::Text(t) if !t.galley.text().trim().is_empty() => {
                    let rows: Vec<_> = t.galley.rows.iter().map(|r| (r.rect().translate(t.pos.to_vec2()).intersect(c.clip_rect), r.text())).filter(|(r, _)| r.is_positive()).collect();
                    for (r, a) in &rows {
                        found.extend(texts.iter().filter(|(t, _)| r.shrink(2.0).intersects(t.shrink(2.0))).map(|(_, b)| format!("{a:?} over {b:?}")));
                    }
                    texts.extend(rows);
                }
                _ => {}
            }
        }
    }
    found
}
