//! Marking parts of the drawing on screen: pick one and say "this is the X motor". Saved by `Design::set_mark`.

use crate::design::{Design, Traits};
use crate::spec::{Duty, Motion, Rule};
use egui::{Align, Layout, RichText, Ui};
use std::sync::Arc;
use sts_core::t;
use sts_ui::theme::{ORANGE, Palette, bold};
use sts_ui::widgets::{self as w, Btn, Field, ic};

fn duties() -> [(Duty, &'static str); 7] {
    [
        (Duty::Torch, t!("Torch")),
        (Duty::MotorX, t!("X motor")),
        (Duty::MotorX2, t!("X2 motor")),
        (Duty::MotorY, t!("Y motor")),
        (Duty::MotorZ, t!("Z motor")),
        (Duty::Estop, t!("Emergency stop")),
        (Duty::Nothing, t!("No duty")),
    ]
}

fn motions() -> [(Motion, &'static str); 4] {
    [(Motion::Fixed, t!("Fixed")), (Motion::Gantry, t!("Gantry")), (Motion::Carriage, t!("Carriage")), (Motion::Head, t!("Head"))]
}

pub struct Marking {
    pub selected: Option<Arc<str>>,
    search: String,
    names: Vec<(Arc<str>, usize)>,
}

pub enum Request {
    Mark(Rule),
    Done,
}

impl Marking {
    pub fn new(z: &Design) -> Self {
        Self { selected: None, search: String::new(), names: z.names() }
    }

    pub fn panel(&mut self, ui: &mut Ui, pal: &Palette, z: &Design) -> Option<Request> {
        let (mut request, mut finished) = (None, false);
        w::card_with(
            ui,
            pal,
            ic::TAG,
            t!("Mark parts"),
            |ui| {
                finished = Btn::new(t!("Done")).height(w::H_SM).show(ui, pal).clicked();
            },
            |ui| {
                let Some(name) = self.selected.clone() else {
                    return w::hint(ui, pal, t!("Click a part in the picture or pick one from the list. Picking an assembly marks everything inside it."));
                };
                request = self.selection(ui, pal, z, &name).map(Request::Mark);
            },
        );
        w::card_titled(ui, pal, ic::LIST_BULLETS, t!("Parts"), |ui| self.list(ui, pal, z));
        if finished { Some(Request::Done) } else { request }
    }

    fn selection(&mut self, ui: &mut Ui, pal: &Palette, z: &Design, name: &Arc<str>) -> Option<Rule> {
        let first = z.members(name).next()?;
        let traits = z.traits[first];
        let names = &z.geo[first].names;
        let upper = names.iter().position(|y| y == name).filter(|i| *i > 0).map(|i| names[i - 1].clone());
        ui.add(egui::Label::new(RichText::new(&**name).font(bold(14.5)).color(pal.text)).wrap());
        w::kv(ui, pal, t!("Parts inside"), self.names.iter().find(|(a, _)| a == name).map_or(0, |(_, n)| *n).to_string());
        if let Some(u) = upper
            && Btn::new(t!("Pick the parent assembly")).icon(ic::ARROW_UP).tip(&u).width(ui.available_width()).show(ui, pal).clicked()
        {
            self.selected = Some(u);
        }
        let old = z.mark_of(name);
        let mut k = old.clone();
        w::section(ui, pal, t!("Duty"));
        choices(ui, pal, &duties(), traits.duty, |g| k.duty = Some(g));
        w::section(ui, pal, t!("Travels with"));
        choices(ui, pal, &motions(), Some(traits.motion), |h| k.motion = Some(h));
        let mut hidden = traits.hidden;
        if w::switch_row(ui, pal, &mut hidden, t!("Hide"), t!("For small parts such as screws")) {
            k.hide = Some(hidden);
        }
        let ours = old != Rule { name: old.name.clone(), ..Default::default() };
        if ours && Btn::new(t!("Remove the mark")).width(ui.available_width()).tip(t!("The part follows the template again")).show(ui, pal).clicked() {
            k = Rule { name: old.name.clone(), ..Default::default() };
        }
        (k != old).then_some(k)
    }

    fn list(&mut self, ui: &mut Ui, pal: &Palette, z: &Design) {
        Field { hint: t!("Search"), width: ui.available_width(), height: w::H_MD, mono: false, secret: false, enabled: true }.show(ui, pal, &mut self.search);
        let search = self.search.to_lowercase();
        let v: Vec<_> = self.names.iter().filter(|(a, _)| search.is_empty() || a.to_lowercase().contains(&search)).collect();
        ui.spacing_mut().item_spacing.y = 0.0;
        w::list_area(ui).id_salt("parts").show_rows(ui, 30.0, v.len(), |ui, range| {
            for (name, number) in &v[range] {
                let selected = self.selected.as_ref() == Some(name);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                    let what = if *number > 1 { t!("{} parts", number) } else { z.members(name).next().map(|i| totals(z.traits[i])).unwrap_or_default() };
                    ui.label(RichText::new(what).size(12.0).color(pal.muted));
                    let label = RichText::new(&**name).size(13.0).color(if selected { pal.ink(ORANGE) } else { pal.text });
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if ui.add(egui::Label::new(label).truncate().sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.selected = Some(name.clone());
                        }
                    });
                });
            }
        });
    }
}

fn totals(r: Traits) -> String {
    let lookup = |g| duties().into_iter().find(|(d, _)| Some(*d) == g).map(|(_, name)| name);
    let motion = motions().into_iter().find(|(h, _)| *h == r.motion).map_or("", |(_, name)| name);
    if r.hidden { t!("Hidden").into() } else { lookup(r.duty).unwrap_or(motion).into() }
}

fn choices<T: Copy + PartialEq>(ui: &mut Ui, pal: &Palette, all: &[(T, &str)], current: Option<T>, mut pick: impl FnMut(T)) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for (d, name) in all {
            if Btn::new(name).height(w::H_SM).selected(current == Some(*d)).show(ui, pal).clicked() {
                pick(*d);
            }
        }
    });
}
