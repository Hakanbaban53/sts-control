//! Smoke tests of the interface: the layout is built at every screen size, STOP is visible, the basic flows work.
//! egui_kittest finds buttons by name in the accessibility tree (draws no picture, needs no GPU).

mod drawn;

use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::task::Poll;
use sts_core::desk::Confirm;
use sts_core::host::Host;
use sts_core::remote::{Me, Remote, random};
use sts_core::rules::Act;
use sts_core::settings::{Settings, Theme};
use sts_core::tcp::Tcp;
use sts_core::{Controller, P, Role, Take};
use sts_ui::app::{Page, Panel, StsApp};
use sts_ui::shell::{Form, form};

const MPG: &[u8] = include_bytes!("../../sts-core/tests/fixtures/feed-bevel.mpg");

/// Files go to a temporary folder, not next to the journal and event log of whoever runs the tests.
fn open(set: Settings) -> StsApp {
    sts_core::DATA_DIR.get_or_init(|| std::env::temp_dir().join(format!("sts-ui-data-{}", std::process::id())));
    StsApp::with_settings(set)
}

fn app() -> StsApp {
    let mut a = open(Settings::default());
    a.desk.pending = None;
    a.arg("--demo");
    a.desk.load("feed-bevel.mpg", MPG);
    a
}

fn harness(size: (f32, f32), a: StsApp) -> Harness<'static, StsApp> {
    Harness::builder().with_size(vec2(size.0, size.1)).build_ui_state(|ui, app: &mut StsApp| app.frame(ui), a)
}

#[test]
fn every_screen_size_has_stop_and_start() {
    for (size, want) in [((390.0, 844.0), Form::Phone), ((844.0, 390.0), Form::PhoneWide), ((820.0, 1180.0), Form::Stack), ((1000.0, 1000.0), Form::Side), ((1440.0, 900.0), Form::Side)] {
        assert_eq!(form(vec2(size.0, size.1)), want);
        let mut h = harness(size, app());
        h.run_steps(12);
        assert!(h.query_all_by_label("STOP").next().is_some(), "{size:?}: no STOP");
        assert!(h.query_by_label("Start").is_some(), "{size:?}: no Start");
        assert!(h.query_by_label("Plate").is_some(), "{size:?}: no Plate tab");
    }
}

#[test]
fn a_message_never_covers_stop() {
    for size in [(1440.0, 900.0), (1024.0, 768.0), (1000.0, 1000.0), (820.0, 1180.0), (844.0, 390.0), (412.0, 892.0), (360.0, 640.0)] {
        let mut h = harness(size, app());
        h.run_steps(5);
        h.state_mut().desk.load("photo.jpg", b"not a cutting file");
        h.run_steps(5);
        let toast = h.ctx.memory(|m| m.area_rect(egui::Id::unique("toast"))).expect("the refusal is shown");
        let stop = h.get_by_label("STOP").rect();
        assert!(!toast.intersects(stop), "{size:?}: {toast:?} over {stop:?}");
        assert!(h.ctx.content_rect().contains_rect(toast), "{size:?}: {toast:?} is cut off");
    }
}

/// The back key of a phone: dialog, page, app. A cut that would stop is asked about first.
#[test]
fn the_back_key_goes_back_one_step_at_a_time() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static LEFT: AtomicU32 = AtomicU32::new(0);
    let mut a = app();
    a.leave = Some(|| {
        LEFT.fetch_add(1, Relaxed);
    });
    // Short steps: the cut must last to the end
    let mut h = Harness::builder().with_size(vec2(390.0, 844.0)).with_step_dt(0.02).build_ui_state(|ui, a: &mut StsApp| a.frame(ui), a);
    h.run_steps(5);
    h.state_mut().page = Page::Settings;
    h.state_mut().desk.connect_open = true;
    h.run_steps(5);
    let back = |h: &mut Harness<StsApp>| {
        h.key_press(egui::Key::BrowserBack);
        h.run_steps(5);
    };
    back(&mut h);
    assert_eq!((h.state().desk.connect_open, h.state().page), (false, Page::Settings));
    back(&mut h);
    assert!(h.state().page == Page::Machine && LEFT.load(Relaxed) == 0);
    back(&mut h);
    assert_eq!(LEFT.load(Relaxed), 1);
    h.state_mut().desk.use_sd = false;
    h.state_mut().demo_autostart = true;
    h.run_steps(100);
    assert!(h.state().desk.streaming());
    back(&mut h);
    assert!(h.state().close_ask && LEFT.load(Relaxed) == 1, "the cut would stop: ask first");
    back(&mut h);
    assert_eq!((h.state().close_ask, h.state().desk.streaming()), (false, true), "back takes the question away, the cut goes on");
    back(&mut h);
    h.get_by_label("Pause and leave").click();
    h.run_steps(30);
    assert!(LEFT.load(Relaxed) == 2 && !h.state().desk.torch());
}

/// Android lists only folders until the user allows the access: the dialog says so, and shows the files as soon as they come back.
#[test]
fn the_file_list_asks_for_access() {
    let folder = std::env::temp_dir().join(format!("sts-ui-files-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("part.mpg"), MPG).unwrap();
    for size in [(360.0, 640.0), (844.0, 390.0), (1440.0, 900.0)] {
        let mut a = app();
        a.desk.files.access = || false;
        a.desk.files.dir = folder.clone();
        a.arg("--dialog=files");
        let mut h = harness(size, a);
        h.run_steps(12);
        let allow = h.get_by_label("Allow file access").rect();
        assert!(h.ctx.content_rect().contains_rect(allow), "{size:?}: {allow:?} is cut off");
        h.state_mut().desk.files.access = || true;
        h.run_steps(5);
        assert!(h.query_by_label("Allow file access").is_none() && h.state().desk.files.entries.len() == 1, "{size:?}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn every_page_opens_at_its_own_place() {
    let mut h = harness((1024.0, 600.0), app());
    h.state_mut().page = Page::Settings;
    h.run_steps(20);
    h.hover_at(egui::pos2(400.0, 400.0));
    h.run_steps(2);
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        source: egui::MouseWheelSource::Wheel,
        delta: vec2(0.0, -300.0),
        phase: egui::TouchPhase::Move,
        modifiers: Default::default(),
    });
    h.run_steps(30);
    let top = |h: &Harness<StsApp>| h.get_by_label("Board").rect().top();
    assert!(h.query_by_label("Pierce delay").is_none_or(|n| n.rect().top() < 60.0), "the settings have moved up");
    h.state_mut().page = Page::System;
    h.run_steps(5);
    assert!(top(&h) > 60.0, "the first card is in view: {}", top(&h));
}

#[test]
fn start_opens_the_checklist_with_dry_run() {
    let mut h = harness((1440.0, 900.0), app());
    h.run_steps(20); // let the virtual machine report "Idle"
    h.get_by_label("Start").click();
    h.run_steps(4);
    assert!(h.state().desk.confirm_start);
    assert!(h.query_all_by_label("Dry run").next().is_some());
    assert!(h.query_by_label("Start cutting").is_some(), "the confirm button must be visible inside the dialog");
    // The delay of the settings and the speed of the file
    assert!(h.query_by_label_contains("Pierce delay: 0.50 s").is_some() && h.query_by_label_contains("Cutting speed: ").is_some());
}

/// On a phone held sideways too, the jog arrows and the dialog's button are visible without scrolling.
#[test]
fn phone_shows_jog_keys_and_dialog_buttons_without_scrolling() {
    for size in [(844.0, 390.0), (390.0, 844.0)] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1));
        let mut h = harness(size, app());
        h.run_steps(20);
        assert!(screen.contains_rect(h.get_by_label("Y−").rect()), "{size:?}: the arrow key is off the screen");
        h.get_by_label("Start").click();
        h.run_steps(8);
        assert!(screen.contains_rect(h.get_by_label("Start cutting").rect()), "{size:?}: Start cutting is off the screen");
    }
}

/// Smallest phone: what the operator presses is above the action bar, not behind it.
#[test]
fn a_small_phone_needs_no_scrolling_for_the_main_things() {
    let visible = |h: &Harness<'static, StsApp>, name: &str| {
        let (it, bar) = (h.get_by_label(name).rect(), h.get_by_label("STOP").rect());
        assert!(it.bottom() < bar.top(), "{name}: {it:?} is behind {bar:?}");
    };
    let mut h = harness((360.0, 640.0), app());
    h.run_steps(12);
    for key in ["Y+", "Y−", "X+", "X−", "Set zero", "Go to zero"] {
        visible(&h, key);
    }
    let tab = h.get_by_label("Plate").rect();
    h.get_by_label("Plate").click();
    h.run_steps(5);
    assert_eq!(tab, h.get_by_label("Plate").rect(), "the tabs should not move when switching");

    let mut a = open(Settings::default());
    a.desk.pending = None;
    a.arg("--demo-estop");
    let mut h = harness((360.0, 640.0), a);
    h.run_steps(60);
    visible(&h, "Unlock");
}

/// The panel of an upright phone goes down and comes up by its handle; STOP never moves and the drawing has a drag of its own.
#[test]
fn the_phone_panel_is_a_sheet() {
    use sts_ui::widgets::Stand;
    fn drag(h: &mut Harness<StsApp>, from: egui::Pos2, dy: f32) {
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        h.input_mut().events.extend([egui::Event::PointerMoved(from), button(from, true)]);
        h.run_steps(1);
        for i in 1..=8 {
            h.input_mut().events.push(egui::Event::PointerMoved(from + vec2(0.0, dy * i as f32 / 8.0)));
            h.run_steps(1);
        }
        h.run_steps(4); // the finger rests: no flick
        h.input_mut().events.push(button(from + vec2(0.0, dy), false));
        h.run_steps(8);
    }
    for size in [(390.0, 844.0), (360.0, 640.0)] {
        let mut h = harness(size, app());
        h.run_steps(12);
        let stop = h.get_by_label("STOP").rect();
        let grip = |h: &Harness<StsApp>| h.get_by_role_and_label(egui::accesskit::Role::Button, if h.state().sheet.at == Stand::Down { "Show the panel" } else { "Pull the panel down" }).rect();
        drag(&mut h, egui::pos2(size.0 / 2.0, 140.0), 60.0);
        assert_eq!(h.state().sheet.at, Stand::Middle, "{size:?}: a drag on the drawing is not for the panel");
        let at = grip(&h).center();
        drag(&mut h, at, size.1);
        assert_eq!(h.state().sheet.at, Stand::Down, "{size:?}");
        assert!(h.query_by_label("Plate").is_none() && !grip(&h).intersects(stop));
        assert_eq!(h.get_by_label("STOP").rect(), stop, "{size:?}: STOP stays where the hand knows it");
        h.state_mut().desk.load("photo.jpg", b"not a cutting file");
        h.run_steps(5);
        let toast = h.ctx.memory(|m| m.area_rect(egui::Id::unique("toast"))).expect("the refusal is shown");
        assert!(!toast.intersects(grip(&h)), "{size:?}: a message covers the handle");
        let at = grip(&h).center();
        drag(&mut h, at, -size.1);
        assert_eq!(h.state().sheet.at, Stand::Up, "{size:?}");
        assert_eq!(h.get_by_label("STOP").rect(), stop);
        h.key_press(egui::Key::BrowserBack);
        h.run_steps(5);
        assert_eq!(h.state().sheet.at, Stand::Middle);
        // As in a maps app: a finger on the panel raises it before anything on it scrolls, and lowers it once that is back at the top
        h.get_by_label("Job").click();
        h.run_steps(3);
        let at = h.get_by_label("Plate").rect().center();
        drag(&mut h, at, -size.1 / 4.0);
        assert_eq!(h.state().sheet.at, Stand::Up, "{size:?}: pulled up by its content");
        let tab = |h: &Harness<StsApp>| h.get_by_label("Plate").rect().center().y;
        let top = tab(&h);
        let at = h.get_by_label("Plate").rect().center();
        drag(&mut h, at, -60.0);
        let gone = top - tab(&h);
        assert!(gone > 5.0 && h.state().sheet.at == Stand::Up, "{size:?}: then the content scrolls ({gone})");
        drag(&mut h, egui::pos2(size.0 / 2.0, top + 40.0), gone / 2.0);
        assert!(h.state().sheet.at == Stand::Up && tab(&h) < top, "{size:?}: down it scrolls back first");
        drag(&mut h, egui::pos2(size.0 / 2.0, top + 40.0), size.1);
        assert_eq!(h.state().sheet.at, Stand::Down, "{size:?}: and then the panel goes down");
        assert_eq!(h.get_by_label("STOP").rect(), stop);
        h.get_by_label("Show the panel").click();
        h.run_steps(5);
        h.get_by_label("Pull the panel down").click();
        h.run_steps(5);
        assert_eq!(h.state().sheet.at, Stand::Down);
        // What the panel has to say about an alarm is not left out of sight
        h.state_mut().arg("--demo-estop");
        h.run_steps(60);
        assert_eq!(h.state().sheet.at, Stand::Middle, "{size:?}: an alarm brings the panel up");
    }
}

/// A short quick stroke on the panel is enough to send it to the next stop.
#[test]
fn a_flick_moves_the_phone_panel() {
    use sts_ui::widgets::Stand;
    let mut h = Harness::builder().with_size(vec2(390.0, 844.0)).with_step_dt(1.0 / 60.0).build_ui_state(|ui, a: &mut StsApp| a.frame(ui), app());
    h.run_steps(30);
    for (dy, to) in [(-7.0, Stand::Up), (7.0, Stand::Middle), (7.0, Stand::Down), (-7.0, Stand::Middle)] {
        // The tabs are gone when the panel is down: its strip is dragged there
        let name = if h.state().sheet.at == Stand::Down { "Show the panel" } else { "Plate" };
        let mut at = h.get_by_label(name).rect().center();
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        h.input_mut().events.extend([egui::Event::PointerMoved(at), button(at, true)]);
        for _ in 0..6 {
            h.run_steps(1);
            at.y += dy;
            h.input_mut().events.push(egui::Event::PointerMoved(at));
        }
        h.input_mut().events.extend([button(at, false), egui::Event::PointerGone]);
        h.run_steps(40);
        assert_eq!(h.state().sheet.at, to, "{dy}");
    }
}

/// The restart point is picked on the drawing inside the dialog; the large one is behind the dialog on a phone.
#[test]
fn the_restart_point_is_picked_on_the_drawing() {
    for size in [(360.0, 640.0), (844.0, 390.0), (1440.0, 900.0)] {
        let mut a = app();
        a.desk.resume = Some(0.0);
        let mut h = harness(size, a);
        h.run_steps(8);
        let map = h.get_by_label("Drawing of the job").rect();
        h.input_mut().events.push(egui::Event::PointerMoved(map.center()));
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton { pos: map.center(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            h.run_steps(1);
        }
        h.run_steps(3);
        assert!(h.state().desk.resume.is_some_and(|d| d > 1.0), "{size:?}");
    }
}

#[test]
fn main_button_follows_the_state() {
    // Disconnected → Connect, no file → Open file, ready → Start
    let mut a = open(Settings::default());
    a.desk.pending = None;
    let mut h = harness((390.0, 844.0), a);
    h.run_steps(5);
    assert!(h.query_all_by_label("Connect").next().is_some());
    h.state_mut().arg("--demo");
    h.run_steps(20);
    assert!(h.query_all_by_label("Open file").next().is_some());
    assert!(h.query_by_label("Start").is_none());
    h.state_mut().desk.load("feed-bevel.mpg", MPG);
    h.run_steps(5);
    assert!(h.query_by_label("Start").is_some());
}

/// Files on the virtual machine's card are listed by themselves; picking, cutting and deleting ask for confirmation.
#[test]
fn sd_tab_lists_picks_deletes_and_runs() {
    for size in [(390.0, 1400.0), (1440.0, 1000.0)] {
        let mut a = app();
        a.panel = Panel::Sd;
        let mut h = harness(size, a);
        h.run_steps(60);
        assert!(h.query_by_label("SQUARE100.NC").is_some(), "{size:?}: the card list must arrive");

        // Delete: a confirmation is asked first, and the file stays if it is cancelled
        h.get_by_label("SQUARE100.NC").click();
        h.run_steps(3);
        h.get_by_label("Delete").click();
        h.run_steps(3);
        assert_eq!(h.state().desk.confirm, Some(Confirm::Delete("/SQUARE100.NC".into())));
        h.get_by_label("Cancel").click();
        h.run_steps(30);
        assert!(h.query_by_label("SQUARE100.NC").is_some());
        h.get_by_label("Delete").click();
        h.run_steps(3);
        h.get_by_label("Delete from card").click();
        h.run_steps(40);
        assert!(h.query_by_label("SQUARE100.NC").is_none(), "a deleted file should leave the list");

        // Cut: after the confirmation the board runs the job
        h.get_by_label("CIRCLE50.NC").click();
        h.run_steps(3);
        h.get_by_label("Cut from card").click();
        h.run_steps(20); // the file is read and drawn first, then the question comes
        assert_eq!(h.state().desk.program.as_ref().unwrap().name, "CIRCLE50.NC");
        assert!(!h.state().desk.running(), "the cut must not start before the confirmation");
        h.get_by_label("Start cutting").click();
        h.run_steps(20);
        assert!(h.state().desk.ctl.as_ref().unwrap().sd_running(), "{:?} {:?} {:?}", h.state().desk.msg.as_ref().map(|m| &m.text), h.state().desk.confirm, h.state().desk.issues);
    }
}

#[test]
fn sd_upload_asks_before_overwriting() {
    let mut a = app();
    a.panel = Panel::Sd;
    let mut h = harness((1440.0, 1100.0), a);
    h.run_steps(60);
    let name = h.state().desk.sd_target().unwrap();
    assert!(h.query_by_label(&name).is_none());
    h.get_all_by_label("Upload to card").last().unwrap().click();
    h.run_steps(120);
    assert!(h.query_by_label(&name).is_some(), "an uploaded file should show in the list");
    h.get_all_by_label("Upload to card").last().unwrap().click();
    h.run_steps(3);
    assert_eq!(h.state().desk.confirm, Some(Confirm::Overwrite(name)));
}

/// The machine table in Settings: every row has a one-line label, and "Write" appears on a change.
#[test]
fn machine_settings_can_be_edited() {
    for size in [(390.0, 2600.0), (1440.0, 1400.0)] {
        let mut a = app();
        a.arg("--page=settings");
        let mut h = harness(size, a);
        h.run_steps(40);
        let r = h.get_by_label("X maximum speed").rect();
        assert!(r.width() > 100.0 && r.height() < 60.0, "{size:?}: the label must not get narrower: {r:?}");
        assert!(h.query_by_label("Write").is_none());
        h.state_mut().desk.edits.insert(110, "3000".into());
        h.run_steps(3);
        h.get_by_label("Write").click();
        h.run_steps(40);
        assert_eq!(h.state().desk.ctl.as_ref().unwrap().settings[&110], "3000");
        assert!(h.query_by_label("Write").is_none());
    }
}

/// Turkish and German keyboards write 0,5. Typed letter by letter it became 0, and the torch would move without piercing.
#[test]
fn numbers_are_typed_with_a_comma_too() {
    let mut a = app();
    a.desk.set.pierce_s = 1.0;
    a.arg("--page=settings");
    let mut h = harness((1440.0, 900.0), a);
    h.run_steps(5);
    for (typed, want) in [("0,5", 0.5), ("1.25", 1.25), ("2", 2.0)] {
        let row = h.get_by_label("Pierce delay").rect().center().y;
        let field = h.get_all_by_role(egui::accesskit::Role::SpinButton).map(|n| n.rect().center()).find(|c| (c.y - row).abs() < 20.0).expect("the field of the pierce delay");
        h.drag_at(field);
        h.run_steps(1);
        h.drop_at(field);
        h.run_steps(3);
        for c in typed.chars() {
            h.event(egui::Event::Text(c.into()));
            h.run_steps(2);
        }
        h.key_press(egui::Key::Enter);
        h.run_steps(3);
        assert_eq!(h.state().desk.set.pierce_s, want, "{typed}");
    }
}

/// Dialogs never stick out at any screen size.
#[test]
fn dialogs_stay_on_screen() {
    for size in [(360.0, 640.0), (390.0, 844.0), (844.0, 390.0), (820.0, 1180.0), (1440.0, 900.0)] {
        for (arg, button) in [("--dialog=start", "Close"), ("--dialog=resume", "Close"), ("--sd-run=/SQUARE100.NC", "Close")] {
            let mut a = app();
            a.arg(arg);
            let mut h = harness(size, a);
            h.run_steps(25);
            let r = h.get_by_label(button).rect();
            assert!(r.min.x >= 0.0 && r.min.y >= 0.0 && r.max.x <= size.0 && r.max.y <= size.1, "{arg} {size:?}: {r:?}");
        }
    }
}

/// The question of a dialog can be answered while a message is on screen.
#[test]
fn a_message_never_covers_the_answers_of_a_dialog() {
    for size in [(360.0, 640.0), (390.0, 844.0), (844.0, 390.0), (820.0, 1180.0), (1280.0, 800.0)] {
        let mut a = app();
        a.arg("--dialog=resume");
        let mut h = harness(size, a);
        h.run_steps(25);
        h.state_mut().desk.load("photo.jpg", b"not a cutting file");
        h.run_steps(5);
        let toast = h.ctx.memory(|m| m.area_rect(egui::Id::unique("toast"))).expect("the refusal is shown");
        for button in ["Cancel", "Cut from here"] {
            let r = h.get_by_label(button).rect();
            assert!(!toast.intersects(r), "{size:?}: {toast:?} over {button} {r:?}");
        }
        assert!(h.ctx.content_rect().contains_rect(toast), "{size:?}: {toast:?} is cut off");
    }
}

/// "Delete" empties the list of corners in the middle of a frame that is about to draw it.
#[test]
fn deleting_the_saved_corners_does_not_crash() {
    for size in [(390.0, 1500.0), (1280.0, 900.0)] {
        let mut a = app();
        a.panel = Panel::Plate;
        a.desk.plate_pts = vec![P::new(50.0, 40.0), P::new(900.0, 70.0)];
        a.desk.apply_plate();
        let mut h = harness(size, a);
        h.run_steps(5);
        h.get_by_label("Delete").click();
        h.run_steps(5);
        assert!(h.state().desk.plate_pts.is_empty() && h.state().desk.plate.is_none(), "{size:?}");
    }
}

/// The sheet stays in the drawing when the open file comes from the card, though the alignment is not applied to it again.
#[test]
fn the_measured_plate_is_drawn_for_a_file_from_the_card() {
    for from_sd in [false, true] {
        let mut a = app();
        a.desk.plate_pts = vec![P::new(0.0, 0.0), P::new(400.0, 40.0), P::new(380.0, 240.0)];
        a.desk.from_sd = from_sd;
        a.desk.apply_plate();
        let mut h = harness((1440.0, 900.0), a);
        h.run_steps(5);
        let drawn = h.output().shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().starts_with("Plate 4")));
        assert!(drawn, "from_sd {from_sd}: no plate in the drawing");
    }
}

#[test]
fn plate_tab_aligns_and_rotates_the_job() {
    let mut a = app();
    a.panel = Panel::Plate;
    let mut h = harness((390.0, 1500.0), a);
    h.run_steps(20);
    // The arrow keys are on the same tab: the torch is taken there and the corner saved
    h.get_by_label("X+").click();
    h.run_steps(60);
    h.get_by_label("Save corner").click();
    h.run_steps(3);
    assert_eq!(h.state().desk.plate_pts.len(), 1);
    assert!(
        h.state().desk.plate_pts[0].x > 5.0,
        "{:?} {:?} {:?}",
        h.state().desk.plate_pts,
        h.state().desk.set.jog_step,
        h.state().desk.ctl.as_ref().unwrap().log.iter().rev().take(4).map(|l| &l.text).collect::<Vec<_>>()
    );
    h.get_by_label("Remove this corner").click();
    h.run_steps(3);
    assert!(h.state().desk.plate_pts.is_empty());
    {
        let s = h.state_mut();
        s.desk.plate_pts = vec![P::new(50.0, 40.0), P::new(900.0, 70.0)];
        s.desk.apply_plate();
    }
    h.run_steps(3);
    let pl = h.state().desk.plate.expect("the plate should be aligned");
    assert!((pl.angle_deg - (30.0f64).atan2(850.0).to_degrees()).abs() < 1e-9);
    // The G-code that goes to the machine must be turned: the first G0 point is now relative to the corner of the plate
    let first_g0 = h.state().desk.lines.iter().find(|l| l.starts_with("G0 ")).cloned().unwrap();
    assert_ne!(first_g0, "G0 X0 Y0");
    assert!(h.query_by_label("Delete").is_some());
}

/// On a phone the window reaches under the clock and the navigation keys: no button may end up there, nor any dialog.
#[test]
fn nothing_sits_under_the_phone_bars() {
    for size in [(390.0, 844.0), (844.0, 390.0)] {
        for args in [&[][..], &["--page=system"], &["--dialog=start"]] {
            let mut a = app();
            args.iter().for_each(|x| a.arg(x));
            let mut h = harness(size, a);
            let m = egui::epaint::MarginF32 { left: 0.0, right: 0.0, top: 36.0, bottom: 48.0 };
            h.input_mut().safe_area_insets = Some(egui::SafeAreaInsets(m));
            h.run_steps(12);
            for label in ["STOP", "Start", "Machine", "System", "Start cutting"] {
                for n in h.query_all_by_label(label) {
                    let r = n.rect();
                    let hidden = r.top() > size.1 - 48.0 && label != "STOP" && !args.is_empty(); // visible after scrolling
                    assert!(hidden || r.top() >= 36.0 && r.bottom() <= size.1 - 47.5, "{size:?} {args:?} {label}: {r:?}");
                }
            }
        }
    }
}

#[test]
fn theme_toggle_switches_palette() {
    let mut h = harness((1440.0, 900.0), app());
    h.run_steps(3);
    let dark = h.state().pal.dark;
    h.get_by_label(if dark { "Light theme" } else { "Dark theme" }).click();
    h.run_steps(3);
    assert_ne!(h.state().pal.dark, dark);
}

/// When the connection breaks it says so clearly on every screen, Start goes off, and one button reconnects.
#[test]
fn lost_link_is_loud_and_one_tap_from_reconnecting() {
    for size in [(390.0, 1000.0), (844.0, 390.0), (820.0, 1180.0), (1440.0, 900.0)] {
        let mut h = harness(size, app());
        h.run_steps(20);
        assert!(h.state().desk.can(Act::Move));
        h.state_mut().desk.ctl.as_mut().unwrap().link_error = Some("The board does not answer".into());
        h.run_steps(3);
        assert!(!h.state().desk.can(Act::Move), "with a broken connection the machine does not count as ready");
        assert_eq!(h.state().badge().0, "Connection lost");
        h.get_by_label("Reconnect").click();
        h.run_steps(20);
        assert!(h.state().desk.can(Act::Move), "{size:?}");
        assert!(h.query_by_label("Reconnect").is_none());
    }
}

/// During a job STOP and Esc work on the Settings and System pages too.
#[test]
fn stop_is_reachable_from_every_page() {
    for size in [(390.0, 844.0), (844.0, 390.0), (820.0, 1180.0), (1440.0, 900.0)] {
        for esc in [false, true] {
            let mut h = harness(size, app());
            h.run_steps(20);
            h.state_mut().desk.start_job();
            h.state_mut().page = Page::Settings;
            h.run_steps(5);
            assert!(h.state().desk.running());
            if esc {
                h.key_press(egui::Key::Escape);
            } else {
                h.get_by_label("STOP").click();
            }
            h.run_steps(5);
            assert!(!h.state().desk.running(), "{size:?} esc={esc}");
        }
    }
}

/// A file on the card is drawn before it is cut; the plate angle is not applied to it again, and the plate points stay.
#[test]
fn sd_file_can_be_previewed_before_cutting() {
    let mut a = app();
    a.panel = Panel::Sd;
    let mut h = harness((1440.0, 1100.0), a);
    h.run_steps(60);
    {
        let s = h.state_mut();
        s.desk.plate_pts = vec![P::new(50.0, 40.0), P::new(900.0, 70.0)];
        s.desk.apply_plate();
    }
    h.get_by_label("SQUARE100.NC").click();
    h.run_steps(3);
    h.get_by_label("Preview").click();
    h.run_steps(20);
    let s = h.state();
    assert_eq!(s.desk.program.as_ref().unwrap().name, "SQUARE100.NC");
    assert_eq!(s.desk.sd_match.as_deref(), Some("/SQUARE100.NC"));
    assert!((s.desk.stats.cut_mm - 400.0).abs() < 1e-6);
    assert!(s.desk.lines.iter().any(|l| l.starts_with("G1 X100 Y0")), "it is cut where it lies: {:?}", s.desk.lines);
    assert_eq!(s.desk.plate_pts.len(), 2);
    assert!(!s.desk.running(), "a preview does not start a cut");
    // The plate applies again when a new file is opened
    h.state_mut().desk.load("feed-bevel.mpg", MPG);
    assert!(h.state().desk.active_plate().is_some() && h.state().desk.sd_match.is_none());
}

/// With a dialog open the arrow keys do not move the machine.
#[test]
fn arrow_keys_do_not_jog_behind_a_dialog() {
    let mut h = harness((1440.0, 900.0), app());
    h.run_steps(20);
    h.state_mut().desk.confirm_start = true;
    h.run_steps(3);
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(30);
    assert_eq!(h.state().desk.ctl.as_ref().unwrap().status.as_ref().unwrap().mpos[0], 0.0);
    h.state_mut().desk.confirm_start = false;
    h.run_steps(3);
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(60);
    assert!(h.state().desk.ctl.as_ref().unwrap().status.as_ref().unwrap().mpos[0] > 0.0);
}

/// A card that appears above while a command is typed must not take the cursor away: the arrow keys would move the machine then.
#[test]
fn a_card_that_appears_does_not_take_the_cursor() {
    let mut a = app();
    a.panel = Panel::Console;
    let mut h = harness((1440.0, 900.0), a);
    h.run_steps(20);
    let role = egui::accesskit::Role::TextInput;
    let field = h.get_by_role(role).rect().center();
    h.drag_at(field);
    h.run_steps(1);
    h.drop_at(field);
    h.run_steps(3);
    h.event(egui::Event::Text("G0 ".into()));
    h.run_steps(2);
    h.state_mut().desk.pending = Some(sts_core::journal::Journal::default());
    h.run_steps(3);
    assert!(h.get_by_role(role).rect().center().y > field.y + 20.0, "the card is there");
    h.event(egui::Event::Text("X1".into()));
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(30);
    assert_eq!(h.get_by_role(role).value().as_deref(), Some("G0 X1"));
    assert_eq!(h.state().desk.ctl.as_ref().unwrap().status.as_ref().unwrap().mpos[0], 0.0);
}

/// A held arrow key (with its repeats) does not pile up motion: the machine stops at once on release.
#[test]
fn held_arrow_stops_when_released() {
    let mut h = Harness::builder().with_size(vec2(1440.0, 900.0)).with_step_dt(1.0 / 60.0).build_ui_state(|ui, a: &mut StsApp| a.frame(ui), app());
    h.run_steps(90);
    let key = |pressed, repeat| egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed, repeat, modifiers: Default::default() };
    let x = |h: &Harness<'static, StsApp>| h.state().desk.ctl.as_ref().unwrap().status.as_ref().unwrap().mpos[0];
    h.event(key(true, false));
    for _ in 0..240 {
        h.step();
        h.event(key(true, true));
    }
    let there = x(&h);
    assert!(there > 40.0, "moves continuously while held: {there}");
    h.event(key(false, false));
    h.run_steps(240);
    let feed = h.state().desk.set.jog_feed;
    assert!(x(&h) - there < feed / 60.0 * 0.5, "stops on release: {there} -> {}", x(&h));
}

/// In "Continuous" mode the machine moves while the button is held and stops on release.
#[test]
fn held_button_keeps_moving() {
    let mut a = app();
    a.desk.set.jog_step = 0.0;
    let mut h = Harness::builder().with_size(vec2(1440.0, 900.0)).with_step_dt(1.0 / 60.0).build_ui_state(|ui, a: &mut StsApp| a.frame(ui), a);
    h.run_steps(90);
    let x = |h: &Harness<'static, StsApp>| h.state().desk.ctl.as_ref().unwrap().status.as_ref().unwrap().mpos[0];
    let at = h.get_by_label("X+").rect().center();
    h.event(egui::Event::PointerMoved(at));
    h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.run_steps(120);
    let two = x(&h);
    h.event(egui::Event::PointerMoved(at + vec2(9.0, 0.0))); // the mouse slipped a little
    h.run_steps(120);
    let four = x(&h);
    assert!(two > 40.0 && four - two > 50.0, "{two} {four}");
    h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.run_steps(240);
    assert!(x(&h) - four < h.state().desk.set.jog_feed / 60.0 * 0.5, "stops on release: {four} -> {}", x(&h));
}

#[test]
fn another_file_cannot_replace_a_running_job() {
    let mut h = harness((1440.0, 900.0), app());
    h.run_steps(20);
    h.state_mut().desk.start_job();
    h.run_steps(3);
    h.state_mut().desk.open_bytes("other.mpg".into(), b"7\n+10+0\n8\n".to_vec());
    assert_eq!(h.state().desk.program.as_ref().unwrap().name, "feed-bevel.mpg");
}

#[test]
fn missing_parts_are_shown_not_treated_as_errors() {
    // Without a head card, sensor and network card: Start is on, and the System page says what is missing
    let mut h = harness((1440.0, 900.0), app());
    h.run_steps(40);
    let parts = h.state().desk.ctl.as_ref().and_then(|c| c.parts.clone()).expect("the board did not report its parts");
    assert!(!parts.head && !parts.sensor && !parts.net);
    assert!(h.state().desk.can(Act::Move), "a missing part does not lock the machine");
    h.get_by_label("Start").click();
    h.run_steps(4);
    assert!(h.state().desk.confirm_start);
    h.state_mut().desk.confirm_start = false;
    h.state_mut().page = Page::System;
    h.run_steps(6);
    for part in ["Head board", "Area sensor", "Network card", "Emergency stop circuit", "Log file"] {
        assert!(h.query_all_by_label_contains(part).next().is_some(), "no row for {part}");
    }
}

#[test]
fn estop_without_a_button_says_which_pins_to_bridge() {
    let mut a = open(Settings::default());
    a.desk.pending = None;
    a.arg("--demo-estop");
    a.desk.load("feed-bevel.mpg", MPG);
    let mut h = harness((390.0, 844.0), a);
    h.run_steps(40);
    assert!(h.state().desk.estop());
    assert!(!h.state().desk.can(Act::Move), "no job can start while the emergency stop is open");
    assert!(h.query_all_by_label_contains("GP10").next().is_some(), "it should say where the bridge goes");
}

/// Two devices on the same network card: "Workshop PC" (`pc`, in control) and "Phone" (`h`), whose screen is drawn.
struct Net {
    host: Host,
    pc: Controller,
    h: Harness<'static, StsApp>,
    t: f64,
}

impl Net {
    fn new(size: (f32, f32)) -> Self {
        Self::with(size, sts_core::demo::Demo::new())
    }

    fn with((w, h): (f32, f32), demo: sts_core::demo::Demo) -> Self {
        let mut host = Host::bind("127.0.0.1:0", Box::new(demo), None).unwrap();
        let addr = host.addr().unwrap().to_string();
        host.open_pairing(0.0);
        let me = Me { id: random(), name: "Workshop PC".into(), machines: vec![] };
        let pc = Controller::new(Box::new(Remote::connect(&addr, me, Some(host.secret().clone())).unwrap()));
        let mut a = open(Settings { wifi_addr: addr, device_name: "Phone".into(), ..Settings::default() });
        a.desk.pending = None;
        a.desk.dial = Some(|a| Ok(Box::new(Tcp::connect(a)?))); // no thread: the clock would run on while it waits for its turn
        a.desk.load("feed-bevel.mpg", MPG);
        let h = Harness::builder().with_size(vec2(w, h)).with_step_dt(0.06).build_ui_state(|ui, app: &mut StsApp| app.frame(ui), a);
        let mut n = Self { host, pc, h, t: 0.0 };
        n.go(30);
        assert!(n.pc.in_control());
        n.host.open_pairing(n.t);
        n.h.state_mut().desk.pair_code = n.host.secret().text();
        n.h.state_mut().desk.connect_net();
        n.go(40);
        n.h.state_mut().desk.msg = None; // The "Paired" notice sits over the button on a narrow screen
        n
    }

    /// Advances together with egui's virtual clock; both devices are alive.
    fn go(&mut self, steps: usize) {
        for _ in 0..steps {
            self.h.run_steps(1);
            for _ in 0..3 {
                self.t += 0.02;
                self.pc.poll(self.t);
                self.host.step(self.t).unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(2)); // the network is a real one, the clock is not
        }
    }

    /// A real network connection: on a slow computer messages can arrive after the steps, so it goes on until the condition holds.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..200 {
            self.go(5);
            if done(self) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("did not happen: {what}");
    }

    fn click(&mut self, label: &str, steps: usize) {
        self.h.get_by_label(label).click();
        self.go(steps);
    }

    /// The PC starts cutting line by line.
    fn pc_cuts(&mut self, lines: usize) {
        self.pc.start_job("square", (0..lines).map(|i| format!("G1 X{} Y{i} F1500", 40 * (i % 2))).collect(), 0.0).unwrap();
        self.go(20);
    }
}

/// The cards that only a connection over the network has, on narrow phones: in control and watching.
#[test]
fn nothing_is_drawn_over_a_text_on_the_network_pages() {
    for w in [320.0, 360.0] {
        let mut n = Net::new((w, 3200.0));
        for page in [Page::System, Page::Settings, Page::Machine] {
            n.h.state_mut().page = page;
            n.go(10);
            assert_eq!(drawn::drawn_over(n.h.output()), Vec::<String>::new(), "watching, {w}");
        }
        n.click("Take control here", 40);
        n.h.state_mut().desk.msg = None;
        for page in [Page::System, Page::Settings, Page::Machine] {
            n.h.state_mut().page = page;
            n.go(10);
            assert_eq!(drawn::drawn_over(n.h.output()), Vec::<String>::new(), "in control, {w}");
        }
    }
}

#[test]
fn control_lock_shows_who_drives_and_takes_over() {
    for size in [(390.0, 844.0), (844.0, 390.0), (820.0, 1180.0), (1440.0, 900.0)] {
        let mut n = Net::new(size);
        assert!(n.h.state().desk.watching() && n.h.state().desk.other_device() == Some("Workshop PC"), "{size:?}");
        assert!(n.h.query_by_label("Workshop PC has control").is_some(), "{size:?}: no lock card");
        assert!(n.h.query_by_label("Start").is_none() && n.h.query_by_label("Plate").is_none(), "{size:?}: controls must not show while watching");
        assert!(n.h.query_all_by_label("STOP").next().is_some());

        n.pc_cuts(60);
        n.click("Take control here", 10);
        assert!(n.h.state().desk.take_ask && n.pc.job_running(), "{size:?}: it asks first");
        n.click("Stop and take", 80);
        assert!(!n.h.state().desk.watching() && !n.pc.job_running() && !n.h.state().desk.take_ask, "{size:?}");
        assert!(n.h.query_by_label("Start").is_some(), "{size:?}: the buttons come back with control");
        assert!(matches!(n.pc.role(), Some(Role::Other { name, .. }) if name == "Phone"));

        n.pc.take_control(Take::Ask);
        n.go(20);
        assert!(n.h.state().desk.watching() && n.h.state().desk.msg.as_ref().is_some_and(|t| t.text.contains("Workshop PC")), "{size:?}");
    }
}

/// A connection that comes back by itself does not take control, even if nobody has it: maybe nobody is looking at this screen.
#[test]
fn coming_back_by_itself_only_watches() {
    let mut n = Net::new((390.0, 844.0));
    n.click("Take control here", 40);
    assert!(!n.h.state().desk.watching());
    let free = |n: &Net| n.h.state().desk.ctl.as_ref().is_some_and(|c| c.role() == Some(&Role::Free) && c.link_error.is_none() && c.status.is_some());
    // The phone slept: its connection is gone, and the PC does not take control either
    let lost = |n: &mut Net| {
        n.host.trust(Default::default());
        n.until("the connection broke", |n| n.h.state().desk.link_lost().is_some());
        n.until("it is back", |n| n.h.state().desk.link_lost().is_none() && n.h.state().desk.status().is_some());
        n.go(40);
    };
    lost(&mut n);
    assert!(n.h.state().desk.watching() && free(&n), "{:?}", n.h.state().desk.ctl.as_ref().map(|c| c.role().cloned()));
    assert!(n.h.state().desk.msg.as_ref().is_some_and(|m| m.text.contains("until you take control")), "{:?}", n.h.state().desk.msg);
    n.click("Take control here", 40);
    assert!(!n.h.state().desk.watching(), "one tap brings it back");
    // The user connects: that is asking for control
    lost(&mut n);
    n.h.state_mut().desk.connect_net();
    n.until("in control", |n| n.h.state().desk.status().is_some() && !n.h.state().desk.watching());
}

/// Behind another app the phone keeps its connection and control, and a paused cut can go on afterwards.
#[test]
fn a_phone_behind_another_app_stays_connected() {
    let mut n = Net::new((390.0, 844.0));
    n.click("Take control here", 40);
    n.h.state_mut().desk.use_sd = false;
    n.h.state_mut().desk.start_job();
    n.go(40);
    assert!(n.h.state().desk.streaming());
    let d = &mut n.h.state_mut().desk;
    d.leave();
    let start = d.now;
    for i in 1..=80 {
        n.h.state_mut().desk.poll_away(start + f64::from(i) * 0.25);
        for _ in 0..12 {
            n.t += 0.25 / 12.0;
            n.pc.poll(n.t);
            n.host.step(n.t).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(2)); // the network is a real one, the clock is not
    }
    let d = &n.h.state().desk;
    assert!(d.link_lost().is_none() && !d.watching() && !d.torch(), "{:?}", d.state());
    assert!(d.streaming() && matches!(d.state(), Some(sts_core::grbl::State::Hold(_))), "{:?}", d.state());
    assert!(!n.pc.in_control());
}

/// Quitting is only where the app goes on without being seen, far from the buttons of the machine, and always asks.
#[test]
fn quitting_asks_first() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static QUIT: AtomicU32 = AtomicU32::new(0);
    let mut h = harness((390.0, 2800.0), app());
    h.state_mut().page = Page::System;
    h.run_steps(5);
    assert!(h.query_by_label("Quit the app").is_none(), "a window is closed instead");
    h.state_mut().quit = Some(|| {
        QUIT.fetch_add(1, Relaxed);
    });
    h.run_steps(5);
    h.get_by_label("Quit the app").click();
    h.run_steps(5);
    assert!(h.state().quit_ask && QUIT.load(Relaxed) == 0);
    h.get_by_label("Cancel").click();
    h.run_steps(5);
    assert!(!h.state().quit_ask && h.state().desk.ctl.is_some());
    // From the notification: at once with the machine at rest, during a job the app asks
    h.state_mut().desk.start_job();
    h.run_steps(10);
    assert!(h.state().desk.running());
    h.state_mut().quit(false);
    h.run_steps(5);
    assert!(h.state().quit_ask && QUIT.load(Relaxed) == 0 && h.state().desk.running());
    h.get_by_label("Quit anyway").click();
    h.run_steps(5);
    assert!(QUIT.load(Relaxed) == 1 && h.state().desk.ctl.is_none() && !h.state().quit_ask);
    h.state_mut().desk.connect_virtual();
    h.run_steps(20);
    h.state_mut().quit(false);
    assert!(QUIT.load(Relaxed) == 2 && h.state().desk.ctl.is_none());
}

#[test]
fn a_cut_goes_through_the_sd_card_and_survives_the_takeover() {
    let mut n = Net::new((1440.0, 900.0));
    n.pc.take_control(Take::Ask);
    n.click("Take control here", 40);
    assert!(n.h.state().desk.sd_ready(), "it looks by itself whether a card is in");
    n.click("Start", 3);
    n.click("Start cutting", 60);
    let c = n.h.state().desk.ctl.as_ref().unwrap();
    assert!(c.sd_running() && c.job.is_none(), "it is not sent line by line");
    assert!(n.h.query_by_label("feed-bevel.mpg").is_some() || n.h.state().desk.sd_label("/CUT.NC") == "feed-bevel.mpg");
    n.pc.take_control(Take::Ask);
    n.go(30);
    assert!(n.pc.in_control() && n.pc.sd_running() && n.h.state().desk.watching(), "passes without asking, the cut goes on");
    let files = n.pc.sd_files.clone().unwrap_or_default();
    assert!(files.iter().all(|f| f.name() != "CUT.NC"), "the temporary file does not show in the list");
}

#[test]
fn a_watcher_can_neither_flash_nor_write_board_settings() {
    let mut n = Net::new((1440.0, 900.0));
    n.h.state_mut().page = Page::Settings;
    n.go(3);
    assert!(n.h.query_all_by_label_contains("This device does not have control").next().is_some());
    n.h.state_mut().page = Page::System;
    n.h.state_mut().desk.open_bytes("sts17.uf2".into(), uf2());
    n.go(3);
    // Over the network only a signed package is installed; the UF2 button shows neither for a watcher nor for the device in control
    assert!(n.h.query_by_label("Update").is_none());
    n.h.state_mut().desk.take_control(Take::Ask);
    n.go(20);
    assert!(!n.h.state().desk.watching() && n.h.query_by_label("Update").is_none());
}

/// A valid RP2350 file with a single block.
fn uf2() -> Vec<u8> {
    let mut b = vec![0u8; 512];
    for (at, v) in [(0, 0x0A32_4655u32), (4, 0x9E5D_5157), (8, 0x2000), (16, 256), (28, 0xE48B_FF59), (508, 0x0AB1_6F30)] {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// The virtual bench is a separate program: no trace of it shows unless it is open or bundled with the app.
#[test]
fn bench_is_listed_only_when_it_is_there() {
    let mut h = harness((1280.0, 800.0), StsApp::default());
    h.state_mut().open_connect();
    h.run_steps(1); // looks at this computer now, where the bench may be open, and again after two seconds
    h.state_mut().desk.bench_here = false;
    h.run_steps(2);
    assert!(h.query_by_label("Virtual machine").is_some() && h.query_by_label("Virtual bench").is_none());
    h.state_mut().desk.bench_here = true;
    h.run_steps(2);
    assert!(h.query_by_label("Virtual bench").is_some());
}

#[test]
fn unpaired_device_is_asked_for_the_code_and_pairs_with_it() {
    let mut n = Net::new((1100.0, 800.0));
    let code = n.host.secret().text();
    let a = n.h.state_mut();
    assert!(a.desk.pair_code.is_empty() && !a.desk.set.machines.is_empty(), "the key was saved and the code deleted");
    // A device that is not paired: the reason is written and the dialog opens
    a.desk.set.machines.clear();
    a.desk.connect_net();
    n.until("a device that is not paired is refused", |n| n.h.state().desk.ctl.is_none() && n.h.state().desk.connect_open);
    assert!(n.h.query_by_label("This device is not paired with the machine").is_some());
    // Without a press on the button the code is of no use
    n.h.state_mut().desk.pair_code = code.clone();
    n.h.state_mut().desk.connect_net();
    n.until("while it is closed the code is of no use", |n| n.h.query_by_label_contains("Waiting for the pair button").is_some());
    n.go(200);
    assert!(n.h.state().desk.for_the_button() && n.h.state().desk.connect_open, "asking again does not close the dialog, and does not get in");
    assert!(n.h.state().desk.set.machines.is_empty());
    // Once it is pressed nothing has to be typed or tapped on the device
    n.pc.release_control();
    n.host.open_pairing(n.t);
    // The user asked for this connection, unlike one that comes back by itself: it takes control if it is free
    n.until("it pairs", |n| n.h.state().desk.status().is_some() && !n.h.state().desk.watching() && !n.h.state().desk.connect_open);
    n.pc.take_control(Take::Ask);
    n.until("the PC has control", |n| n.h.state().desk.watching());
    // It shows in the list; a watcher cannot remove it, the device in control can
    n.h.state_mut().page = Page::System;
    n.until("device list", |n| n.h.query_by_label("Paired devices").is_some());
    let phone = n.h.state().desk.set.device_id;
    n.pc.forget_device(phone);
    n.until("a removed device drops off", |n| n.h.state().desk.pair_why == Some(sts_core::Refusal::NotPaired));
}

/// The link in the QR as the browser hands it over. The second scan needs neither the code nor the button; a machine that forgot the device does.
#[test]
fn the_qr_connects_again_without_the_button() {
    let mut n = Net::new((390.0, 844.0));
    let link = format!("http://{}/#e={}", n.host.addr().unwrap(), n.host.secret().text().replace('-', ""));
    let scan = |n: &mut Net| {
        let d = &mut n.h.state_mut().desk;
        d.disconnect();
        d.set.wifi_addr = "sts17.local".into();
        assert!(d.take_link(&link));
        d.connect_net();
    };
    scan(&mut n);
    n.until("in with the key it has", |n| n.h.state().desk.watching() && n.h.state().desk.status().is_some());
    n.go(5);
    let d = &n.h.state().desk;
    assert!(d.pair_code.is_empty() && !d.connect_open && d.set.wifi_addr == n.host.addr().unwrap().to_string());
    let phone = d.set.device_id;
    n.pc.forget_device(phone);
    n.until("forgotten", |n| n.h.state().desk.ctl.is_none());
    scan(&mut n);
    n.until("waits for the button", |n| n.h.state().desk.for_the_button());
    n.host.open_pairing(n.t);
    n.until("paired again", |n| n.h.state().desk.watching() && !n.h.state().desk.connect_open);
}

/// Closing the dialog ends the waiting: it must not open again by itself, nor pair after all.
#[test]
fn closing_the_connect_dialog_stops_waiting_for_the_button() {
    let mut n = Net::new((1100.0, 800.0));
    let code = n.host.secret().text();
    let d = &mut n.h.state_mut().desk;
    d.set.machines.clear();
    d.pair_code = code;
    d.connect_net();
    n.until("waits", |n| n.h.state().desk.for_the_button() && n.h.query_by_label("Close").is_some());
    n.click("Close", 5);
    n.host.open_pairing(n.t);
    n.go(150);
    let d = &n.h.state().desk;
    assert!(!d.connect_open && d.ctl.is_none() && d.set.machines.is_empty());
}

#[test]
fn update_package_goes_through_the_app_and_the_link_comes_back() {
    use sts_core::Update;
    use sts_core::sts_package::{Keys, Role as Card, sign::*};
    let key = new_key();
    let keys = Keys { test: Some(key.verifying_key()), ..Keys::default() };
    let mut demo = sts_core::demo::Demo::new();
    demo.slots.keys = keys.clone();
    let mut n = Net::with((1100.0, 800.0), demo);
    n.host.trust(keys);
    n.pc.release_control();
    n.go(20);
    // `trust` rebuilds the card: paired devices stay, connections are made again
    n.h.state_mut().desk.connect_net();
    n.go(40);
    n.h.state_mut().desk.take_control(Take::Ask);
    n.go(40);
    assert!(!n.h.state().desk.watching());
    let info = Info { model: "sts17".into(), board: "r1".into(), sale: false, version: "0.2.0".into(), counter: 0 };
    let mut p = build(&info, &[(Card::Main, vec![1; 3000]), (Card::Net, vec![2; 20_000])]).unwrap();
    sign(&mut p, &key).unwrap();
    n.h.state_mut().desk.open_bytes("sts17-0.2.0.sts".into(), p);
    n.go(60);
    assert_eq!(n.h.state().page, Page::System);
    assert!(n.h.query_by_label_contains("its signature is valid: 0.2.0").is_some());
    n.click("Install", 5);
    assert!(!n.h.state().desk.can(Act::Jog), "the machine is locked while installing");
    n.go(150);
    let a = n.h.state();
    assert_eq!(a.desk.ctl.as_ref().and_then(|c| c.update()), Some(&Update::Done { version: "0.2.0".into() }), "the connection came back by itself");
    assert_eq!(a.desk.ctl.as_ref().unwrap().parts.as_ref().unwrap().package.as_deref(), Some("0.2.0"));
}

#[test]
fn theme_follows_the_system_until_one_is_chosen() {
    use egui::Theme as Sys;

    let mut h = harness((1440.0, 900.0), app());
    for sys in [Sys::Light, Sys::Dark] {
        h.input_mut().system_theme = Some(sys);
        h.run_steps(3);
        assert_eq!(h.state().pal.dark, sys == Sys::Dark);
    }
    h.state_mut().set_theme(Theme::Light);
    h.run_steps(3);
    assert!(!h.state().pal.dark, "the chosen theme comes before the system's");
}

/// If the window's close button is pressed during a job the app asks first.
#[test]
fn closing_during_a_cut_asks_first() {
    let close = |h: &mut Harness<'static, StsApp>| {
        let id = h.ctx.viewport_id();
        h.input_mut().viewports.entry(id).or_default().events.push(egui::ViewportEvent::Close);
        h.step();
        h.input_mut().viewports.entry(id).or_default().events.clear();
        h.run_steps(3);
        h.state().close_ask
    };
    let mut h = harness((1440.0, 900.0), app());
    h.run_steps(20);
    assert!(!close(&mut h), "no question without a job");
    h.state_mut().desk.start_job();
    h.run_steps(5);
    assert!(h.state().desk.running());
    assert!(close(&mut h));
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!h.state().close_ask && h.state().desk.running());
}

/// During a cut the operator sees the drawing, the time left and the pierce; the locked tabs make room for them.
#[test]
fn a_cut_shows_what_the_operator_needs() {
    for size in [(390.0, 844.0), (360.0, 640.0), (844.0, 390.0), (820.0, 1180.0), (1000.0, 1000.0), (1440.0, 900.0)] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(size.0, size.1));
        let mut h = harness(size, app());
        h.run_steps(20);
        let stop = |h: &Harness<StsApp>| h.get_all_by_label("STOP").next().unwrap().rect();
        let before = stop(&h);
        h.state_mut().desk.use_sd = false;
        h.state_mut().desk.start_job();
        h.run_steps(20);
        for label in ["Left: ", "Ends at: ", "Pierce: "] {
            let r = h.get_by_label_contains(label).rect();
            assert!(screen.contains_rect(r), "{size:?}: {label} is off the screen: {r:?}");
        }
        assert!(h.query_by_label("Plate").is_none(), "{size:?}: no locked tabs");
        assert_eq!(stop(&h), before, "{size:?}: STOP stays where the hand knows it");
        h.state_mut().desk.stop();
        h.run_steps(20);
        assert!(h.query_by_label("Plate").is_some(), "{size:?}: the tabs come back");
    }
}

#[test]
fn the_pin_locks_settings_and_leaves_cutting_open() {
    let mut h = harness((1440.0, 1600.0), app());
    h.run_steps(20);
    h.state_mut().page = Page::System;
    h.state_mut().pin_text = "2468".into();
    h.run_steps(3);
    h.get_by_label("Set PIN").click();
    h.run_steps(3);
    h.get_by_label("Lock now").click();
    h.run_steps(3);
    assert!(h.state().desk.locked());
    h.state_mut().page = Page::Settings;
    h.run_steps(3);
    assert!(h.query_all_by_label_contains("Enter the operator PIN").next().is_some(), "the reason is on the page");
    let feed = h.state().desk.set.mark_cut;
    h.get_all_by_label("Cut the marking with the torch").last().unwrap().click();
    h.run_steps(3);
    assert_eq!(h.state().desk.set.mark_cut, feed, "a locked switch does not turn");
    h.state_mut().page = Page::Machine;
    h.run_steps(3);
    h.get_by_label("Start").click();
    h.run_steps(3);
    assert!(h.state().desk.confirm_start, "the operator can cut");
}

#[test]
fn a_backup_shows_the_differences_before_writing() {
    let mut h = harness((390.0, 844.0), app());
    h.run_steps(30);
    let (name, text) = h.state().desk.backup().expect("settings have been read");
    h.state_mut().desk.open_bytes(name, text.replace("$110=", "$110=1").into_bytes());
    h.run_steps(5);
    assert!(h.query_by_label("Write 1 settings to the board?").is_some());
    h.get_by_label("Write").click();
    h.run_steps(20);
    assert!(h.state().desk.restore.is_none());
    assert!(h.state().desk.ctl.as_ref().unwrap().settings[&110].starts_with('1'));
}

/// With the board on the bench the wiring is checked from the screen, and steps/mm is corrected from a measured move.
#[test]
fn pins_come_from_the_board_and_steps_from_a_ruler() {
    let mut h = harness((1440.0, 3000.0), app());
    h.run_steps(60);
    h.state_mut().page = Page::System;
    h.run_steps(3);
    h.get_by_label("Pins").click();
    h.run_steps(20);
    h.get_by_label("Read the pins from the board").click();
    h.run_steps(60);
    assert!(h.query_by_label("X2 step").is_some() && h.query_by_label("GP17").is_some());
    assert_eq!(h.query_all_by_label("at GND").count(), 3, "the emergency stop and the two limits are closed, the buttons are open");

    h.state_mut().page = Page::Settings;
    let old: f64 = h.state().desk.ctl.as_ref().unwrap().settings[&100].parse().unwrap();
    h.state_mut().measure = (0, 500.0, 495.0);
    h.run_steps(3);
    h.get_by_label("Correct").click();
    h.run_steps(60);
    let new: f64 = h.state().desk.ctl.as_ref().unwrap().settings[&100].parse().unwrap();
    assert!((new - old * 500.0 / 495.0).abs() < 0.001);
}

/// Stands in for the system's file dialog: open until an answer is put in.
type Answer = Rc<RefCell<Option<Option<PathBuf>>>>;

fn dialog() -> (Answer, impl Future<Output = Option<PathBuf>> + 'static) {
    let answer = Answer::default();
    let a = answer.clone();
    (answer, std::future::poll_fn(move |_| a.borrow_mut().take().map_or(Poll::Pending, Poll::Ready)))
}

/// A file of its own for each test, so that they can run side by side.
fn part_file(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sts-ui-{}-{name}", std::process::id()));
    std::fs::write(&path, MPG).unwrap();
    path
}

fn open_name(h: &Harness<StsApp>) -> String {
    h.state().desk.program.as_ref().unwrap().name.clone()
}

/// It takes the keyboard, so Esc would close it and the machine would go on.
#[test]
fn no_file_dialog_opens_while_the_machine_moves() {
    let mut a = app();
    a.desk.use_sd = false;
    let mut h = harness((1280.0, 720.0), a);
    h.run_steps(20);
    h.state_mut().desk.go_to(P::new(300.0, 200.0));
    h.run_steps(5);
    assert!(h.state().desk.busy() && !h.state().desk.running(), "moving without a job");
    for save in [None, Some("text".into())] {
        h.state_mut().desk.msg = None;
        h.state_mut().pick(dialog().1, save);
        assert_eq!(h.state().pickers.count(), 0);
        assert!(h.state().desk.msg.as_ref().is_some_and(|m| m.text.contains("once the machine has stopped")));
    }
}

#[test]
fn the_window_goes_on_while_the_file_dialog_is_open() {
    let mut a = app();
    a.desk.use_sd = false;
    let mut h = harness((1280.0, 720.0), a);
    h.run_steps(20);
    let (answer, picker) = dialog();
    h.state_mut().pick(picker, None);
    h.run_steps(5);

    // The machine moves, the position follows, STOP works
    h.state_mut().desk.go_to(P::new(2000.0, 900.0));
    h.run_steps(5);
    let there = h.state().desk.tool_pos().unwrap();
    assert!(there.x > 0.0 && h.state().desk.busy(), "{there:?}");
    h.get_by_label("STOP").click();
    h.run_steps(60);
    assert!(!h.state().desk.busy() && h.state().desk.tool_pos().unwrap().x < 1999.0);

    // A job that starts meanwhile gets its lines, and keeps its file when the answer comes late
    if let Some(c) = h.state_mut().desk.ctl.as_mut() {
        c.unlock();
    }
    h.run_steps(30);
    h.state_mut().desk.start_job();
    h.run_steps(5);
    let sent = |h: &Harness<StsApp>| h.state().desk.progress().map_or(0.0, |p| p.1);
    let before = sent(&h);
    h.run_steps(5);
    assert!(h.state().desk.streaming() && sent(&h) > before);
    let other = part_file("late.mpg");
    *answer.borrow_mut() = Some(Some(other.clone()));
    h.run_steps(5);
    assert!(h.state().pickers.count() == 0 && h.state().desk.streaming());
    assert_eq!(open_name(&h), "feed-bevel.mpg");
    assert!(!h.state().desk.set.recent.iter().any(|r| r.contains("late.mpg")));
    std::fs::remove_file(other).unwrap();
}

#[test]
fn a_long_file_name_leaves_room_for_the_buttons() {
    for size in [(320.0, 640.0), (360.0, 640.0), (844.0, 390.0), (1000.0, 700.0), (1440.0, 900.0)] {
        let mut a = app();
        a.desk.load("bracket-for-the-left-side-of-the-second-machine-rev-12.mpg", MPG);
        let mut h = harness(size, a);
        h.run_steps(12);
        let (open, next) = (h.get_by_label("Open file").rect(), h.get_by_label("Show/hide rapid moves").rect());
        assert!(open.width() > 100.0 && open.right() < next.left(), "{size:?}: {open:?} {next:?}");
    }
}

/// The dialog is lost behind the window when the user goes back to it. After STOP, or whenever the machine stands, a file can still be chosen.
#[test]
fn a_file_can_be_chosen_after_every_stop() {
    for sd in [true, false] {
        let mut a = app();
        a.desk.use_sd = sd;
        let mut h = Harness::builder().with_size(vec2(1280.0, 720.0)).with_step_dt(0.05).build_ui_state(|ui, a: &mut StsApp| a.frame(ui), a);
        h.run_steps(60);
        let mut lost = Vec::new();
        // Stopped at once, while the file goes to the card or before the torch lights, and in the middle of the cut
        for steps in [0, 1, 5, 20, 60, 120] {
            let (answer, picker) = dialog();
            h.state_mut().pick(picker, None);
            lost.push(answer);
            h.run_steps(25);
            h.state_mut().desk.start_job();
            h.run_steps(steps);
            h.get_by_label("STOP").click();
            h.run_steps(20);
            assert!(h.query_by_label("Open file").is_some(), "sd {sd}, {steps}: the button is gone");
            let before = h.state().pickers.count();
            h.state_mut().pick(dialog().1, None);
            h.state_mut().pick(dialog().1, None); // a double click
            assert_eq!(h.state().pickers.count(), before + 1, "sd {sd}, {steps}: {:?}", h.state().desk.msg);
            if let Some(c) = h.state_mut().desk.ctl.as_mut() {
                c.unlock();
            }
            h.run_steps(30);
        }
        // One that was lost and found again still works
        let found = part_file(&format!("found-{sd}.mpg"));
        *lost[0].borrow_mut() = Some(Some(found.clone()));
        h.run_steps(3);
        assert!(open_name(&h).ends_with(&format!("found-{sd}.mpg")));
        std::fs::remove_file(found).unwrap();
    }
}

#[test]
fn the_answer_of_the_file_dialog() {
    let mut h = harness((1280.0, 720.0), app());
    h.run_steps(20);
    let ask = |h: &mut Harness<StsApp>, save: Option<&str>, path: Option<PathBuf>| {
        let (answer, picker) = dialog();
        h.state_mut().pick(picker, save.map(Into::into));
        h.run_steps(5);
        *answer.borrow_mut() = Some(path);
        h.run_steps(5);
        assert_eq!(h.state().pickers.count(), 0);
    };
    // Cancelled: nothing changes, a recording still waits
    h.state_mut().desk.recording = Some("moves".into());
    ask(&mut h, None, None);
    ask(&mut h, Some("moves"), None);
    assert!(open_name(&h) == "feed-bevel.mpg" && h.state().desk.recording.is_some());

    // Saved: only the recording that was written stops waiting
    let path = part_file("machine.rec");
    ask(&mut h, Some("an older one"), Some(path.clone()));
    assert!(h.state().desk.recording.is_some());
    ask(&mut h, Some("moves"), Some(path.clone()));
    assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), &h.state().desk.recording), ("moves", &None));
    std::fs::remove_file(path).unwrap();

    // Nowhere to write: said, and the recording is kept
    h.state_mut().desk.recording = Some("moves".into());
    ask(&mut h, Some("moves"), Some("/no/such/folder/x.rec".into()));
    assert!(h.state().desk.recording.is_some() && h.state().desk.msg.as_ref().is_some_and(|m| m.text.contains("could not be written")));

    // Opened after the connection was closed, and over the question about the file that was open
    h.state_mut().desk.disconnect();
    h.state_mut().desk.confirm_start = true;
    let other = part_file("other.mpg");
    ask(&mut h, None, Some(other.clone()));
    assert!(open_name(&h).ends_with("other.mpg"));
    assert!(!h.state().desk.confirm_start, "the question was about another file");
    std::fs::remove_file(other).unwrap();
}

/// The connect dialog with the cursor in the field for the code.
fn code_field(size: (f32, f32)) -> (Harness<'static, StsApp>, egui::Id) {
    let mut a = open(Settings::default());
    a.desk.pending = None;
    a.desk.connect_open = true;
    let mut h = harness(size, a);
    h.run_steps(5);
    h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().click();
    h.run_steps(3);
    let id = h.ctx.memory(egui::Memory::focused).expect("the field for the code has the keyboard");
    (h, id)
}

fn touch(h: &mut Harness<StsApp>, pos: egui::Pos2) {
    for phase in [egui::TouchPhase::Start, egui::TouchPhase::End] {
        h.event(egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos, force: None });
    }
    h.run_steps(3);
}

fn typed(h: &mut Harness<StsApp>, text: &str) {
    h.event(egui::Event::Text(text.into()));
    h.run_steps(2);
}

fn pasted(h: &mut Harness<StsApp>, text: &str) {
    h.event(egui::Event::Paste(text.into()));
    h.run_steps(2);
}

#[test]
fn the_code_is_put_in_order_while_it_is_typed() {
    let (mut h, _) = code_field((390.0, 844.0));
    let code = |h: &Harness<StsApp>| h.state().desk.pair_code.clone();
    for c in "abcd-efgh 3ı".chars() {
        typed(&mut h, &c.to_string());
    }
    assert_eq!(code(&h), "ABCDEFGH31", "the Turkish ı is a 1 like every i");
    // In the middle: the cursor stays where the change was
    for _ in 0..5 {
        h.key_press(egui::Key::ArrowLeft);
    }
    h.run_steps(2);
    h.key_press(egui::Key::Backspace);
    h.run_steps(2);
    assert_eq!(code(&h), "ABCDFGH31");
    typed(&mut h, "k");
    typed(&mut h, "m");
    assert_eq!(code(&h), "ABCDKMFGH31");
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(code(&h), "ABCDKMGH31");
    for _ in 0..20 {
        typed(&mut h, "7");
    }
    assert_eq!(code(&h).len(), 16, "no more letters than the code has");
}

#[test]
fn a_code_is_pasted_in_any_form() {
    let (mut h, id) = code_field((390.0, 844.0));
    for text in ["ABCD-EFGH-JKMN-PQRS", "abcdefghjkmnpqrs", " ABCD EFGH\nJKMN PQRS ", "http://192.168.1.20:7717/#e=ABCDEFGHJKMNPQRS"] {
        typed(&mut h, "7k"); // what is there gives way to a whole code
        pasted(&mut h, text);
        assert_eq!(h.state().desk.pair_code, "ABCDEFGHJKMNPQRS", "{text}");
        h.state_mut().desk.pair_code.clear();
        // The same from the button or the menu
        sts_ui::paste::give(&h.ctx, id, text.into());
        h.run_steps(3);
        assert_eq!(h.state().desk.pair_code, "ABCDEFGHJKMNPQRS", "{text}");
        h.state_mut().desk.pair_code.clear();
    }
    assert_eq!(h.state().desk.set.wifi_addr, "192.168.1.20:7717", "the link has the address too");
    // The link in the field for the address
    h.state_mut().desk.set.wifi_addr.clear();
    h.get_all_by_role(egui::accesskit::Role::TextInput).next().unwrap().click();
    h.run_steps(3);
    pasted(&mut h, "http://sts17.local/#e=ABCDEFGHJKMNPQRS");
    let d = &h.state().desk;
    assert_eq!((d.set.wifi_addr.as_str(), d.pair_code.as_str()), ("sts17.local", "ABCDEFGHJKMNPQRS"));
}

/// Every field has a way to paste that needs no keyboard: a right click, on a phone a long press.
#[test]
fn a_field_offers_to_paste() {
    let (mut h, id) = code_field((390.0, 844.0));
    let asks = |h: &mut Harness<StsApp>| {
        (0..4).any(|_| {
            h.step();
            h.output().viewport_output.values().any(|v| v.commands.contains(&egui::ViewportCommand::RequestPaste))
        })
    };
    let at = h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().rect().center();
    h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
    }
    h.run_steps(5);
    h.get_by_label("Paste").click(); // only the menu: whoever has a mouse has Ctrl+V
    assert!(asks(&mut h), "the menu asks the system for the text");
    h.run_steps(3);
    // A finger gets a button, inside the box
    let before = h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().rect();
    touch(&mut h, at);
    let (button, field) = (h.get_by_label("Paste").rect(), h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().rect());
    assert!(field.right() <= button.left() && button.width() >= 40.0, "{field:?} {button:?}");
    assert!(field.left_top().distance(before.left_top()) < 0.5, "nothing moves when it appears");
    typed(&mut h, "abcdefghjkmnpqrs");
    h.get_by_label("Paste").click();
    assert!(asks(&mut h), "so does the button");
    h.run_steps(3);
    assert_eq!(h.ctx.memory(egui::Memory::focused), Some(id), "the text goes to the field of the code");
}

/// The keyboard covers half of the phone: the field that is typed in stays above it, and the layout does not change under it.
#[test]
fn the_keyboard_does_not_hide_what_is_typed() {
    for (size, short) in [((390.0, 780.0), 380.0), ((360.0, 640.0), 300.0), ((844.0, 390.0), 200.0), ((820.0, 1180.0), 700.0), ((1180.0, 820.0), 440.0)] {
        let (mut h, id) = code_field(size);
        h.set_size(vec2(size.0, short));
        h.run_steps(12);
        assert_eq!(h.ctx.memory(egui::Memory::focused), Some(id), "{size:?}: the field lost the keyboard");
        let field = h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().rect();
        assert!(field.top() > 0.0 && field.bottom() < short, "{size:?} with {short} left: {field:?}");
        typed(&mut h, "7");
        assert_eq!(h.state().desk.pair_code, "7");
        // The keyboard is gone: everything is back where it was
        h.set_size(vec2(size.0, size.1));
        h.run_steps(12);
        assert_eq!(h.ctx.content_rect().height(), size.1);
    }
}

/// Typing a command on a phone: the field in the console and STOP are both on what is left of the screen.
#[test]
fn a_command_can_be_typed_over_the_keyboard_of_a_phone() {
    for (size, short) in [((411.0, 890.0), 390.0), ((360.0, 640.0), 340.0)] {
        let mut a = app();
        a.panel = Panel::Console;
        let mut h = harness(size, a);
        h.run_steps(8);
        h.get_by_role(egui::accesskit::Role::TextInput).click();
        h.run_steps(3);
        h.set_size(vec2(size.0, short));
        h.run_steps(20);
        let (field, stop) = (h.get_by_role(egui::accesskit::Role::TextInput).rect(), h.get_by_label("STOP").rect());
        assert!(field.top() > 50.0 && field.bottom() < stop.top() && stop.bottom() < short, "{size:?} with {short} left: {field:?}, STOP {stop:?}");
        typed(&mut h, "$$");
        assert_eq!(h.state().mdi, "$$");
        h.set_size(vec2(size.0, size.1));
        h.run_steps(20);
        assert!(h.query_by_label("Settings").is_some() && h.state().sheet.at == sts_ui::widgets::Stand::Middle);
    }
}

/// The same for every field of every page, also those far down.
#[test]
fn no_field_of_a_page_goes_under_the_keyboard() {
    use egui::accesskit::Role::{PasswordInput, SpinButton};
    // The last two so long that the whole page is drawn: what is out of sight is not in the tree
    for (page, role, long) in [(Page::Machine, SpinButton, 890.0), (Page::Settings, SpinButton, 4000.0), (Page::System, PasswordInput, 4000.0)] {
        let mut h = harness((411.0, long), app());
        h.run_steps(8);
        h.state_mut().page = page;
        h.run_steps(8);
        let fields = h.query_all_by_role(role).count();
        assert!(fields > 0, "{page:?}");
        for i in 0..fields {
            h.query_all_by_role(role).nth(i).unwrap().click();
            h.run_steps(3);
            let id = h.ctx.memory(egui::Memory::focused);
            h.set_size(vec2(411.0, 390.0));
            h.run_steps(20);
            assert!(id.is_some() && h.ctx.memory(egui::Memory::focused) == id, "{page:?} {i}: lost the keyboard");
            let at = h.ctx.read_response(id.unwrap()).unwrap().rect;
            assert!(at.top() > 40.0 && at.bottom() < 390.0, "{page:?} {i}: {at:?}");
            h.key_press(egui::Key::Enter);
            h.set_size(vec2(411.0, long));
            h.run_steps(20);
        }
    }
}

/// What is on the screen while a device waits for the button: every change of the dialog, the badge and the keyboard.
fn changes(n: &mut Net, steps: usize) -> Vec<String> {
    let mut seen: Vec<String> = vec![];
    for _ in 0..steps {
        n.go(1);
        let a = n.h.state();
        let now = format!(
            "open {}, {}, keyboard {:?}, note {}",
            a.desk.connect_open,
            a.badge().0,
            n.h.ctx.memory(egui::Memory::focused),
            n.h.query_by_label_contains("Waiting for the pair button").is_some()
        );
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    seen
}

/// The user's report: with a code in the field the dialog closed and came back every two seconds. The machine had removed this device,
/// so every try began with the old key.
#[test]
fn waiting_for_the_button_is_quiet() {
    for removed in [false, true] {
        let mut n = Net::new((411.0, 890.0));
        let (code, phone) = (n.host.secret().text(), n.h.state().desk.set.device_id);
        if removed {
            n.pc.forget_device(phone);
        } else {
            n.h.state_mut().desk.disconnect();
            n.h.state_mut().desk.set.machines.clear();
            n.h.state_mut().desk.connect_net();
        }
        n.until("the dialog opens", |n| n.h.state().desk.connect_open && n.h.state().desk.ctl.is_none());
        n.go(5);
        n.h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().click();
        n.go(3);
        for c in code.chars() {
            n.h.event(egui::Event::Text(c.into()));
            assert_eq!(changes(&mut n, 5).len(), 1, "removed {removed}: something moved while typing");
        }
        n.h.state_mut().desk.connect_net();
        n.until("it waits", |n| n.h.state().desk.for_the_button());
        n.go(3);
        let seen = changes(&mut n, 400);
        assert_eq!(seen.len(), 1, "removed {removed}: {seen:#?}");
        n.host.open_pairing(n.t);
        n.until("it pairs", |n| n.h.state().desk.watching() && !n.h.state().desk.connect_open);
    }
}

/// What ends the waiting: a wrong code, another code, and "Cancel". The dialog stays where it is.
#[test]
fn the_waiting_ends_without_closing_the_dialog() {
    for how in ["wrong", "edited", "cancelled"] {
        let mut n = Net::new((411.0, 890.0));
        let d = &mut n.h.state_mut().desk;
        d.disconnect();
        d.set.machines.clear();
        d.pair_code = if how == "wrong" { "7".repeat(16) } else { sts_core::Secret::letters(&n.host.secret().text()).collect() };
        d.connect_net();
        n.until("it waits", |n| n.h.state().desk.for_the_button());
        match how {
            "edited" => {
                n.h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().click();
                n.go(2);
                n.h.key_press(egui::Key::Backspace);
            }
            "cancelled" => n.click("Cancel", 3),
            _ => {}
        }
        n.go(3);
        n.host.open_pairing(n.t);
        n.go(150); // a try every two seconds
        let d = &n.h.state().desk;
        assert_eq!(d.pair_why == Some(sts_core::Refusal::WrongCode), how == "wrong", "{how}");
        assert!(d.connect_open && !d.for_the_button() && !d.calling() && d.ctl.is_none(), "{how}");
        assert!(n.h.query_by_label("Connect over the network").is_some(), "{how}");
        assert_eq!(changes(&mut n, 200).len(), 1, "{how}: nothing goes on by itself");
    }
}

/// A new version is on top of the System page, and nothing begins while the machine works or while it is being installed.
#[test]
fn a_new_version_waits_until_the_machine_is_free() {
    use sts_core::updater::{How, Newer, Source, Step};
    for size in [(360.0, 640.0), (390.0, 844.0), (1440.0, 900.0)] {
        let mut a = app();
        a.desk.set.look_for_versions = false; // nothing goes over the network here
        a.desk.watch_versions(Some(Source { url: "http://127.0.0.1:9".into(), keys: vec![], version: sts_core::updater::ours() }), Some(How::AppImage("app".into())));
        let mut h = harness(size, a);
        h.run_steps(5);
        h.state_mut().page = Page::System;
        h.run_steps(5);
        assert!(!h.state().newer_waits());
        let item = sts_package::app::File { kind: "appimage-x64".into(), name: "app-9.0.0.AppImage".into(), len: 24_000_000, sha256: [0; 32] };
        let version = "9.0.0".parse().unwrap();
        h.state_mut().desk.updater.newer = Some(Newer { version, notes: "- Faster".into(), page: "page".into(), file: Ok((item, "file".into())), how: None });
        h.run_steps(5);
        let button = h.get_by_label("Download (24 MB)").rect();
        assert!(h.ctx.content_rect().contains_rect(button), "{size:?}: not seen without scrolling: {button:?}");
        assert_eq!(drawn::drawn_over(h.output()), Vec::<String>::new(), "{size:?}");

        h.state_mut().desk.updater.step = Step::Ready;
        h.run_steps(3);
        assert!(!h.get_by_label("Install and reopen the app").accesskit_node().is_disabled());
        h.state_mut().desk.use_sd = false;
        h.state_mut().demo_autostart = true;
        h.run_steps(30);
        assert!(h.state().desk.streaming());
        assert!(h.get_by_label("Install and reopen the app").accesskit_node().is_disabled(), "{size:?}: during a cut");
        h.state_mut().desk.stop();
        h.run_steps(30);

        h.state_mut().desk.updater.step = Step::Installing;
        h.run_steps(5);
        assert!(!h.state().desk.can(Act::Move), "{size:?}: no cut begins while the app is replaced");
    }
}
