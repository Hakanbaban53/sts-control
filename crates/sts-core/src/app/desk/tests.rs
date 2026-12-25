use super::cut::zero_lost;
use super::link::auto_pick;
use super::*;
use crate::controller::Transport;
use crate::demo::Demo;
use crate::job::Level;
use crate::journal::fnv64;
use crate::lock as pin;
use crate::ymodem::JOB_FILE;
use num_traits::ToPrimitive;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A file from another program on the card: M7 fires the torch (AJAN), but the firmware does not know M7. The job in the preview must be cut.
#[test]
fn a_foreign_file_on_the_card_cuts_what_the_preview_shows() {
    let mut demo = Demo::new();
    demo.files.insert("/FOREIGN.CAM".into(), b"G90\nG0 X10 Y10\nM7\nG1 X60 F3000\nM8\nM30\n".to_vec());
    let mut d = desk(demo);
    d.sd_cut("/FOREIGN.CAM");
    run(&mut d, 3.0);
    let ask = d.confirm.take().expect("it is read first, then asked");
    d.confirmed(ask);
    run(&mut d, 12.0);
    assert!((d.trail.segments().iter().flat_map(|s| s.windows(2)).map(|w| w[0].dist(w[1])).sum::<f64>() - 50.0).abs() < 2.0, "the torch should cut 50 mm: {:?}", d.trail.segments());
}

/// `s` seconds behind another app, where only [`Desk::poll_away`] is called.
fn away(d: &mut Desk, s: f64) {
    for _ in 0..(s * 4.0).to_usize().unwrap() {
        d.poll_away(d.now + 0.25);
    }
}

/// The phone shows another app: a cut sent line by line is paused and stays so, one on the card goes on by itself.
#[test]
fn leaving_the_app_pauses_only_a_cut_that_needs_it() {
    for sd in [false, true] {
        let mut d = desk(Demo::new());
        d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X110 F1500\nM5\n");
        d.use_sd = sd;
        run(&mut d, 3.0);
        d.start_job();
        for _ in 0..100 {
            if d.torch() {
                break;
            }
            run(&mut d, 0.1);
        }
        run(&mut d, 1.0);
        assert!(d.torch() && d.streaming() != sd, "sd {sd}: {:?}", d.state());
        d.leave();
        away(&mut d, 1.0);
        assert_eq!(matches!(d.state(), Some(State::Hold(_))), !sd, "sd {sd}: {:?}", d.state());
        assert_eq!(d.torch(), sd);
        let b = d.banner().unwrap();
        assert!(b.title == if sd { "Cutting" } else { "Paused" } && b.text.contains("part.nc") && b.percent.is_some_and(|p| p > 0), "{b:?}");
        if !sd {
            away(&mut d, 60.0);
            assert!(matches!(d.state(), Some(State::Hold(_))) && !d.torch(), "it waits for the user");
        }
        run(&mut d, 1.0);
        assert_eq!(d.msg.as_ref().is_some_and(|m| m.text.contains("background")), !sd);
        if !sd {
            d.ctl.as_mut().unwrap().resume();
        }
        run(&mut d, 8.0);
        assert!(!d.running() && d.pending.is_none(), "sd {sd}: it ends as usual");
    }
}

/// Everything moved by hand stops when nobody can see it any more: a held arrow, one long step, the way to a place in the drawing.
#[test]
fn leaving_the_app_stops_motion_by_hand() {
    type Move = fn(&mut Desk);
    let moves: [(&str, Move); 3] =
        [("step", |d| d.ctl.as_mut().unwrap().jog(300.0, 0.0, 3000.0)), ("held", |d| d.ctl.as_mut().unwrap().jog_hold((1.0, 0.0), 3000.0)), ("place", |d| d.go_to(P::new(300.0, 0.0)))];
    for (what, go) in moves {
        for before in [0.02, 0.1, 0.5] {
            let mut d = desk(Demo::new());
            run(&mut d, 2.0);
            go(&mut d);
            run(&mut d, before);
            d.leave();
            away(&mut d, 1.0);
            let x = d.tool_pos().unwrap().x;
            assert!(x < 100.0, "{what} {before}: {x}");
            away(&mut d, 5.0);
            assert_eq!(d.tool_pos().unwrap().x, x, "{what} {before}: it stands");
        }
    }
}

/// A cut that is still being written to the card must not light the torch while the phone is in a pocket.
#[test]
fn a_cut_does_not_start_behind_the_users_back() {
    for back_early in [false, true] {
        let mut d = desk(Demo::new());
        d.load("part.nc", format!("G0 X10 Y10\nM3\n{}M5\n", "G1 X110 F1500\nG1 X10\n".repeat(400)).as_bytes());
        run(&mut d, 3.0);
        d.start_job();
        run(&mut d, 0.1);
        assert!(d.ctl.as_ref().unwrap().uploading());
        d.leave();
        if !back_early {
            for _ in 0..200 {
                away(&mut d, 1.0);
            }
            assert!(!d.running() && !d.torch(), "the file is on the card, the machine stands");
            run(&mut d, 1.0);
            assert!(!d.running() && d.pending.is_none() && d.msg.as_ref().is_some_and(|m| m.text.contains("did not start")), "{:?}", d.msg);
            continue;
        }
        for _ in 0..200 {
            run(&mut d, 1.0);
            if d.torch() {
                break;
            }
        }
        assert!(d.torch(), "back before the file was written: it goes on as asked");
    }
}

/// The notification of a phone: there while connected, a while longer after the connection broke, not without one.
#[test]
fn the_banner_goes_with_the_connection() {
    let (demo, broken) = (Rc::new(RefCell::new(Demo::new())), Rc::new(Cell::new(false)));
    let mut d = Desk::new(Settings::default());
    assert_eq!(d.banner(), None);
    d.connect(Box::new(Cable { demo, broken: broken.clone() }));
    run(&mut d, 1.0);
    assert_eq!(d.banner().map(|b| (b.title, b.percent)), Some(("Ready".into(), None)));
    d.leave();
    broken.set(true);
    away(&mut d, 60.0);
    assert_eq!(d.banner().map(|b| b.title), Some("Connection lost".into()));
    away(&mut d, 120.0);
    assert_eq!(d.banner(), None);
    broken.set(false);
    d.connect_virtual();
    run(&mut d, 1.0);
    assert!(d.banner().is_some());
    d.disconnect();
    run(&mut d, 0.1);
    assert_eq!(d.banner(), None);
}

/// Our own file on the card is run as it is; like any other cut it can be gone on with after a stop.
#[test]
fn a_file_cut_from_the_card_list_leaves_an_unfinished_job_too() {
    let mut d = desk(Demo::new());
    d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X110 F1500\nM5\n");
    d.sd_upload_open();
    run(&mut d, 3.0);
    d.sd_cut("/PART.NC");
    let ask = d.confirm.take().expect("the preview is this file");
    d.confirmed(ask);
    run(&mut d, 3.0);
    assert!(d.torch() && d.time_left().is_some() && d.pierce_now() == Some((1, 1)));
    let reached = d.tool_pos().unwrap().x - 10.0;
    d.stop();
    run(&mut d, 1.0);
    let j = d.pending.as_ref().expect("stopped halfway");
    assert!((j.cut_mm - reached).abs() < 6.0 && j.sd, "{} {reached}", j.cut_mm);
}

/// The file is only on the card and the app was opened again in the middle of its cut: "Continue" reads it from there.
#[test]
fn an_unfinished_job_that_is_only_on_the_card_is_read_from_it() {
    let mut demo = Demo::new();
    demo.files.insert("/PART.NC".into(), b"(STS17 | part | G-code)\nG21 G90 G17 G94\nM5\nG0 X10 Y10\nM3 S1000\nG1 X110 F1500\nM5\nM30\n".to_vec());
    let (demo, broken) = (Rc::new(RefCell::new(demo)), Rc::new(Cell::new(false)));
    let link = || Box::new(Cable { demo: demo.clone(), broken: broken.clone() });
    let mut now = 0.0;
    let mut go = |d: &mut Desk, s: f64| {
        for _ in 0..(s * 50.0).to_usize().unwrap() {
            now += 0.02;
            d.poll(now);
            d.tick();
        }
    };
    let mut d = desk(Demo::new());
    d.connect(link());
    go(&mut d, 2.0);
    d.sd_cut("/PART.NC");
    go(&mut d, 2.0);
    let ask = d.confirm.take().unwrap();
    d.confirmed(ask);
    go(&mut d, 2.0);
    let journal = Journal::from_text(&d.running_job.as_ref().unwrap().journal.to_text()).unwrap();
    assert!(d.torch() && journal.cut_mm > 1.0);

    d = desk(Demo::new());
    d.pending = Some(journal.clone());
    d.connect(link());
    go(&mut d, 1.0);
    d.stop();
    go(&mut d, 1.0);
    d.ctl.as_mut().unwrap().unlock();
    go(&mut d, 2.0);
    assert!(d.program.is_none() && d.unfinished().is_some());
    d.continue_pending();
    go(&mut d, 1.0);
    let (at, stopped) = (d.resume.expect("read and ready to go on").d, d.tool_pos().unwrap().x - 10.0);
    assert!((at - stopped).abs() < 6.0 && at > journal.cut_mm + 5.0, "{at} mm, stopped at {stopped}, closed at {}", journal.cut_mm);
}

/// The journal goes to a temporary folder: a test must not leave an unfinished job in the real app.
fn new_desk() -> Desk {
    crate::DATA_DIR.get_or_init(|| std::env::temp_dir().join(format!("sts-core-data-{}", std::process::id())));
    let mut d = Desk::new(Settings::default());
    d.pending = None; // of another test
    d
}

/// A desk on the virtual machine, with an event log that is not written to disk.
fn desk(demo: Demo) -> Desk {
    let mut d = new_desk();
    d.events = Events::default();
    d.connect(Box::new(demo));
    run(&mut d, 3.0);
    d
}

fn run(d: &mut Desk, s: f64) {
    for _ in 0..(s / 0.02).to_usize().unwrap_or(0) {
        d.poll(d.now + 0.02);
        d.tick();
    }
}

fn log(d: &Desk) -> Vec<&str> {
    d.events.newest().map(|e| e.text.as_str()).collect()
}

#[test]
fn the_event_log_tells_how_a_job_went() {
    let mut d = desk(Demo::new());
    d.load("part.nc", b"G90\nG0 X10 Y10\nM3\nG1 X60 F3000\nM5\nM30\n");
    d.use_sd = false;
    d.start_job();
    run(&mut d, 12.0);
    d.start_job();
    run(&mut d, 1.0);
    d.stop();
    run(&mut d, 2.0);
    d.disconnect();
    run(&mut d, 0.1);
    let log = log(&d);
    let has = |i: usize, s: &str| assert!(log.get(i).is_some_and(|l| l.starts_with(s)), "{i} {s}: {log:?}");
    has(0, "Disconnected");
    has(1, "Job stopped before the end: part.nc");
    has(2, "Alarm 3");
    has(3, "STOP pressed");
    has(4, "Job started: part.nc");
    has(5, "Job finished: part.nc");
    has(6, "Job started: part.nc");
    has(7, "Connected: ");
    assert_eq!(log.len(), 8, "{log:?}");
}

/// After a stop the torch is often moved out of the way. Resuming must still go on where the cut ended, not at the contour the torch is next to now.
#[test]
fn resuming_after_stop_goes_by_the_journal_not_by_where_the_torch_is_now() {
    let mut d = desk(Demo::new());
    d.load("part.nc", b"G90\nG0 X0 Y0\nM3\nG1 X100 F3000\nM5\nG0 X0 Y50\nM3\nG1 X100 F600\nM5\nM30\n");
    d.use_sd = false;
    assert_eq!(d.start_notes().iter().filter(|i| i.level == Level::Warn).count(), 0, "{:?}", d.start_notes());
    d.start_job();
    for torch in [true, false, true] {
        while d.torch() != torch && d.now < 30.0 {
            run(&mut d, 0.02);
        }
    }
    run(&mut d, 1.5);
    d.stop();
    run(&mut d, 1.0);
    d.ctl.as_mut().unwrap().unlock();
    run(&mut d, 1.0);
    assert!(d.unfinished().is_some_and(|(name, _)| name == "part.nc"));
    assert!(d.start_notes().iter().any(|i| i.level == Level::Warn && i.text.contains("halfway")), "{:?}", d.start_notes());

    d.ctl.as_mut().unwrap().jog(0.0, -45.0, 4000.0);
    run(&mut d, 3.0);
    assert!(d.nearest_cut().unwrap() < 100.0, "the torch is next to the first contour now");
    d.continue_pending();
    let at = d.resume.expect("the dialog opens").d;
    assert!((100.0..130.0).contains(&at), "it should go on in the second contour: {at}");
}

/// Looking for a machine takes seconds; the window goes on meanwhile and says what to check if there is none.
#[test]
fn a_machine_that_is_not_there_does_not_hold_the_window_up() {
    let mut d = new_desk();
    d.set.wifi_addr = "127.0.0.1:1".into();
    d.connect_net();
    assert!(d.calling() && d.msg.is_none());
    for _ in 0..500 {
        d.tick();
        std::thread::sleep(std::time::Duration::from_millis(10));
        if !d.calling() {
            break;
        }
    }
    assert!(d.msg.as_ref().is_some_and(|m| m.text.starts_with("No machine at 127.0.0.1:1")), "{:?}", d.msg);
    assert!(d.ctl.is_none());
}

/// The demo machine behind a cable that can be pulled out; it goes on cutting meanwhile.
struct Cable {
    demo: Rc<RefCell<Demo>>,
    broken: Rc<Cell<bool>>,
}

impl Transport for Cable {
    fn write(&mut self, data: &[u8]) -> std::io::Result<()> {
        if self.broken.get() { Err(std::io::ErrorKind::BrokenPipe.into()) } else { self.demo.borrow_mut().write(data) }
    }
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.broken.get() { Err(std::io::ErrorKind::BrokenPipe.into()) } else { self.demo.borrow_mut().read(buf) }
    }
    fn tick(&mut self, now: f64) {
        self.demo.borrow_mut().tick(now);
    }
    fn name(&self) -> String {
        "cable".into()
    }
}

/// The cable comes out during a cut from the SD card and goes back in while it is still cutting, or after it has ended.
#[test]
fn a_cut_from_the_card_that_went_on_without_us_is_not_an_unfinished_job() {
    for (away, reopened) in [(1.0, false), (1.0, true), (20.0, false), (20.0, true)] {
        let what = format!("away {away} s, app closed: {reopened}");
        let (demo, broken) = (Rc::new(RefCell::new(Demo::new())), Rc::new(Cell::new(false)));
        let link = || Box::new(Cable { demo: demo.clone(), broken: broken.clone() });
        let file = b"G0 X10 Y10\nM3\nG1 X110 F1500\nM5\nG0 X150\nM3\nG1 X200\nM5\n";
        let mut d = desk(Demo::new());
        d.connect(link());
        d.load("part.nc", file);
        d.part_t.offset = P::new(40.0, 30.0);
        d.rebuild();
        let mut now = 0.0;
        let mut go = |d: &mut Desk, s: f64| {
            for _ in 0..(s * 50.0).to_usize().unwrap() {
                now += 0.02;
                d.poll(now);
                d.tick();
            }
        };
        go(&mut d, 3.0);
        d.start_job();
        go(&mut d, 4.0);
        assert!(d.torch() && d.ctl.as_ref().is_some_and(Controller::sd_running), "{what}");
        broken.set(true);
        go(&mut d, away);
        assert!(d.lost_hint().contains("goes on without this device"), "{what}");
        broken.set(false);
        if reopened {
            let journal = Journal::from_text(&d.running_job.as_ref().unwrap().journal.to_text());
            d = desk(Demo::new());
            // The file is opened again too, if it is still there
            let path = std::env::temp_dir().join(format!("sts-again-{}-{away}.nc", std::process::id()));
            std::fs::write(&path, file).unwrap();
            d.pending = journal.map(|j| Journal { file: path.display().to_string(), ..j });
        }
        d.connect(link());
        go(&mut d, 1.0);
        if away < 5.0 {
            assert!(d.running_job.is_some() && d.pending.is_none(), "{what}: it goes on following the job");
            assert!(d.time_left().is_some_and(|s| s < d.est.unwrap().total_s), "{what}: it still knows how long");
            go(&mut d, 20.0);
            assert!(!d.running() && d.pending.is_none(), "{what}: finished");
            assert_eq!(d.sd_label(JOB_FILE), "part.nc", "{what}");
            let shown: f64 = d.trail.segments().iter().flat_map(|s| s.windows(2)).map(|w| w[0].dist(w[1])).sum();
            assert!((shown - 150.0).abs() < 1.0, "{what}: all of it is shown as cut, not {shown} mm");
        } else {
            assert!(d.program.is_some() != reopened, "{what}: opened again only while it is being cut");
            assert!(d.unfinished().is_some() && d.finished_unseen(), "{what}: nobody saw the end, the user should look");
            d.ctl.as_mut().unwrap().send("G0 X0 Y0");
            go(&mut d, 5.0);
            assert!(!d.finished_unseen(), "{what}: the torch is somewhere else");
        }
    }
}

/// After a power cut the board believes it is at 0: until the job zero is set again, every start says so.
#[test]
fn a_board_that_restarted_asks_for_the_zero_before_the_next_cut() {
    for reopened in [false, true] {
        let mut d = desk(Demo::new());
        d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X200 F1500\nM5\n");
        let warned = |d: &Desk| d.start_notes().iter().filter(|i| i.text == zero_lost()).count();
        d.start_job();
        run(&mut d, 4.0);
        assert!(d.torch() && warned(&d) == 0);
        let journal = Journal::from_text(&d.running_job.as_ref().unwrap().journal.to_text());
        if reopened {
            d = desk(Demo::new());
            d.pending = journal;
        } else {
            d.lost_at = d.status().map(|s| s.mpos);
        }
        d.connect(Box::new(Demo::new()));
        run(&mut d, 1.0);
        assert!(warned(&d) == 1 && d.zero_notes().len() == 1, "reopened: {reopened}, {:?}", d.status());
        // The alert stays until the question before the cut takes over
        assert!(d.msg.as_ref().is_some_and(|m| m.text == zero_lost()), "{:?}", d.msg);
        d.confirm_start = true;
        run(&mut d, 0.1);
        assert!(d.msg.is_none() && warned(&d) == 1);
        d.confirm_start = false;
        // The sheet is found again by its edge: this counts, not the points in the journal
        for (x, y) in [(20.0, 10.0), (120.0, 10.0)] {
            d.ctl.as_mut().unwrap().send(&format!("G0 X{x} Y{y}"));
            run(&mut d, 0.2);
            let saved = d.plate_pts.len();
            d.plate_point();
            assert!(d.plate_pts.len() == saved && d.msg.take().is_some(), "still on its way: {:?}", d.status());
            run(&mut d, 2.0);
            d.plate_point();
        }
        assert_eq!(warned(&d), 0, "reopened: {reopened}");
        let taken = d.plate_pts.clone();
        d.pending.get_or_insert_default().plate = vec![P::default(), P::new(0.0, 100.0)];
        let j = d.pending.clone().unwrap();
        d.show(&j);
        assert_eq!(d.plate_pts, taken);
        d.plate_reset();
        assert_eq!(warned(&d), 1);
        d.zero_here();
        run(&mut d, 1.0);
        assert_eq!(warned(&d), 0, "reopened: {reopened}");
        assert_eq!(d.zero_moved(), None, "the zero had to be set again, the old one means nothing now");
    }
}

/// The board lost its position, the machine was moved, and only then the app was closed: the next start must still ask for the zero.
#[test]
fn a_lost_zero_is_remembered_when_the_app_is_closed() {
    let again = |zero: Option<P>| {
        let mut d = desk(Demo::new());
        d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X200 F1500\nM5\n");
        d.pending = Some(Journal { cut_mm: 20.0, zero, ..Default::default() });
        let mut board = Demo::new();
        board.write(b"G0 X50 Y50\n").unwrap();
        for i in 0..100 {
            board.tick(f64::from(i) * 0.1);
        }
        d.connect(Box::new(board));
        run(&mut d, 1.0);
        d
    };
    let mut d = again(None);
    assert!(d.zero_notes().len() == 1 && d.msg.is_some(), "{:?}", d.status());
    d.zero_here();
    run(&mut d, 1.0);
    let zero = d.pending.as_ref().unwrap().zero;
    assert!(zero.is_some() && d.resume_notes().is_empty(), "{:?}", d.resume_notes());
    assert!(again(zero).zero_notes().is_empty(), "the zero was set again, it is not asked for twice");
}

/// After a stop and "Continue" the picture still shows what was cut before.
#[test]
fn a_resumed_job_shows_the_earlier_cut_too() {
    let mut d = desk(Demo::new());
    d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X60 F3000\nM5\nG0 X10 Y50\nM3\nG3 X10 Y50 I20 J0\nM5\nG0 X100\nM3\nG1 X150\nM5\n");
    let total = d.cut_ix.total();
    let shown = |d: &Desk| d.trail.segments().iter().flat_map(|s| s.windows(2)).map(|w| w[0].dist(w[1])).sum::<f64>();
    for from in [20.0, 50.0, 120.0, total - 30.0] {
        d.start_resume(from);
        assert!((shown(&d) - from).abs() < 0.5, "{from}: {}", shown(&d));
        run(&mut d, 15.0);
        assert!((shown(&d) - total).abs() < 3.0, "{from}: {} of {total}", shown(&d));
    }
}

/// Every part is a closed contour: its start and its end are the same place on the sheet. Stopped while piercing nothing of it is cut yet;
/// stopped on the way to the next one all of it is.
#[test]
fn a_stop_while_piercing_or_between_parts_resumes_at_the_start_of_a_contour() {
    for turn in 0..12 {
        for between in [false, true] {
            let mut d = desk(Demo::new());
            let square = |x: i32| format!("G0 X{x} Y10\nM3\nG1 X{} F3000\nG1 Y60\nG1 X{x}\nG1 Y10\nM5\n", x + 50);
            d.load("part.nc", (square(10) + &square(210) + &square(410)).as_bytes());
            d.part_t.rotate_deg = f64::from(turn) * 7.3;
            d.rebuild();
            d.start_job();
            for torch in if between { &[true, false, true, false][..] } else { &[true, false, true] } {
                while d.torch() != *torch && d.now < 60.0 {
                    run(&mut d, 0.02);
                }
            }
            run(&mut d, if between { 0.4 } else { 0.1 });
            d.stop();
            run(&mut d, 1.0);
            let at = d.pending.as_ref().unwrap().cut_mm;
            let want = if between { 400.0 } else { 200.0 };
            assert!((at - want).abs() < 0.3, "turn {turn}, between {between}: {at}");
        }
    }
}

#[test]
fn a_job_with_an_error_is_not_cut_by_any_way_of_starting_it() {
    let mut d = desk(Demo::new());
    d.use_sd = false;
    d.load("part.nc", b"G90\nG0 X0 Y0\nM3\nG1 X100 F600\nG1 X1O Y50\nM5\nM30\n");
    assert!(d.blocking_issue());
    d.start_job();
    run(&mut d, 0.5);
    assert!(!d.running());
    d.start_resume(20.0);
    run(&mut d, 0.5);
    assert!(!d.running() && d.pending.is_none());
}

#[test]
fn a_backup_is_checked_against_the_board_after_writing() {
    let mut d = desk(Demo::new());
    let (name, text) = d.backup().expect("the settings have been read");
    d.open_bytes(name.clone(), text.clone().into_bytes());
    assert_eq!(d.restore, None, "nothing differs");
    let old = d.ctl.as_ref().unwrap().settings[&110].clone();
    d.write_setting(110, "1234,5");
    run(&mut d, 1.0);
    assert!(log(&d)[0].starts_with("$110 = 1234,5 written"), "{:?}", log(&d));
    d.write_setting(130, "long");
    run(&mut d, 1.0);
    assert!(log(&d)[0].ends_with("did not take these settings: $130"), "{:?}", log(&d));
    for bad in ["0", "-5", "fast", ""] {
        assert!(!d.write_setting(111, bad), "{bad}: the axis could not move");
    }
    d.open_bytes(name.clone(), text.replace(&format!("$100={}", d.ctl.as_ref().unwrap().settings[&100]), "$100=0").into_bytes());
    assert_eq!(d.restore, None);
    d.write_setting(111, "1000");
    run(&mut d, 1.0);
    d.open_bytes(name, text.into_bytes());
    assert_eq!(d.restore.as_ref().unwrap().len(), 2);
    d.restore_now();
    run(&mut d, 1.0);
    assert_eq!(d.ctl.as_ref().unwrap().settings[&110], old);
    assert!(log(&d)[0].starts_with("Settings restored"), "{:?}", log(&d));
    assert!(d.base.is_none(), "a backup is not opened as a cutting file");
}

#[test]
fn the_pin_locks_again_after_ten_minutes() {
    let mut d = desk(Demo::new());
    assert!(!d.locked());
    assert!(!d.set_pin("12"));
    assert!(d.set_pin("2468"));
    assert!(d.can(Act::BoardSettings), "whoever sets the PIN is not locked out");
    d.lock_now();
    assert!(!d.can(Act::BoardSettings) && d.can(Act::Move));
    assert!(!d.set_pin(""), "a locked desk does not give up its PIN");
    assert!(!d.unlock("1111") && d.locked());
    assert!(d.unlock("2468") && !d.locked());
    d.now += pin::OPEN_S;
    assert!(d.locked());
}

#[test]
fn a_measured_move_corrects_the_steps_and_the_board_tells_its_pins() {
    let mut d = desk(Demo::new());
    let steps = |d: &Desk| d.ctl.as_ref().unwrap().settings[&100].parse::<f64>().unwrap();
    let old = steps(&d);
    assert!(!d.calibrate(0, 500.0, 5.0), "a typing mistake is refused");
    assert!(d.calibrate(0, 500.0, 495.0));
    run(&mut d, 1.0);
    assert!((steps(&d) - old * 500.0 / 495.0).abs() < 0.001, "it went too short, so it needs more steps");

    d.ctl.as_mut().unwrap().read_pins();
    run(&mut d, 1.0);
    let pins = d.pins();
    assert_eq!(pins[0], (0, "X direction".into(), None));
    assert!(pins.contains(&(17, "Torch".into(), None)) && pins.contains(&(3, "X2 driver enable".into(), None)));
    assert!(pins.contains(&(10, "Emergency stop".into(), Some(true))) && pins.contains(&(11, "Hold button".into(), Some(false))));
}

#[test]
fn auto_connect_only_when_there_is_one_choice() {
    let p = |path: &str, ours| PortItem { path: path.into(), label: String::new(), ours, allowed: true };
    assert_eq!(auto_pick(&[p("COM3", true), p("COM1", false)], None).as_deref(), Some("COM3"));
    assert_eq!(auto_pick(&[p("COM3", true), p("COM4", true)], None), None, "with two boards the user chooses");
    assert_eq!(auto_pick(&[p("COM3", true)], Some("COM3")), None, "a port that does not open is not tried over and over");
    assert_eq!(auto_pick(&[p("COM1", false)], None), None, "it does not connect to another device by itself");
}

#[test]
fn a_file_with_nothing_to_cut_is_refused_and_the_open_one_stays() {
    let mut d = new_desk();
    d.load("part.nc", b"G21 G90\nM3 S1000\nG1 X50 F1000\nM5\n");
    d.msg = None;
    d.set.recent = vec!["/x/photo.jpg".into(), "/x/part.nc".into()];
    d.open_bytes("photo.jpg".into(), vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F']);
    assert_eq!(d.program.as_ref().unwrap().name, "part.nc");
    assert_eq!(d.set.recent, ["/x/part.nc"]);
    assert_eq!(d.msg.as_ref().unwrap().tone, Tone::Bad);
}

/// The zero was moved between the stop and "Continue": the rest would be cut next to the part, on a tilted sheet too. It is said, and one press puts it back.
#[test]
fn going_on_after_the_zero_was_moved_warns_and_offers_the_old_one() {
    for plate in [vec![], vec![P::new(100.0, 50.0), P::new(300.0, 70.0)]] {
        let mut d = desk(Demo::new());
        d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X200 F1500\nM5\n");
        d.plate_pts.clone_from(&plate);
        d.apply_plate();
        run(&mut d, 1.0);
        d.start_job();
        for _ in 0..200 {
            if d.torch() {
                break;
            }
            run(&mut d, 0.1);
        }
        run(&mut d, 2.0);
        assert!(d.torch() && !d.trail.is_empty());
        d.stop();
        run(&mut d, 1.0);
        d.ctl.as_mut().unwrap().unlock();
        run(&mut d, 1.0);
        d.continue_pending();
        assert!(d.resume.take().is_some() && d.zero_moved().is_none() && d.resume_notes().is_empty());
        let first = |d: &Desk| (d.trail.segments()[0][0], d.program.as_ref().unwrap().bounds().unwrap().min);
        let (cut, part) = first(&d);
        let by = d.tool_pos().unwrap();
        d.zero_here();
        run(&mut d, 1.0);
        assert!(d.trail.segments()[0][0].dist(cut - by) < 0.01, "what was cut stays in its place on the sheet");
        d.continue_pending();
        assert!(d.zero_moved().is_some_and(|m| m.dist(by) < 0.01), "{:?} {by:?}", d.zero_moved());
        assert!(d.resume_notes().iter().any(|i| i.level == Level::Warn));
        d.zero_back();
        run(&mut d, 1.0);
        assert!(d.zero_moved().is_none() && d.resume_notes().is_empty() && d.resume.is_some());
        let (cut_now, part_now) = first(&d);
        assert!(cut_now.dist(cut) < 0.01 && part_now.dist(part) < 0.01 && d.plate_pts == plate, "everything is where it was");
    }
}

/// Corners taken after the restart are the new zero. The warning stayed when there was no unfinished job,
/// and corners from before a frozen board restarted were mixed with new ones.
#[test]
fn corners_measured_after_a_restart_end_the_warning() {
    let mut d = desk(Demo::new());
    d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X200 F1500\nM5\n");
    d.plate_pts = vec![P::new(300.0, 300.0), P::new(500.0, 300.0)];
    d.apply_plate();
    run(&mut d, 1.0);
    assert!(d.active_plate().is_some());
    d.ctl.as_mut().unwrap().was_frozen = true;
    run(&mut d, 0.2);
    assert!(d.plate_pts.is_empty(), "corners from before mean nothing now");
    for (x, warned) in [(20.0, true), (120.0, false)] {
        d.ctl.as_mut().unwrap().send(&format!("G0 X{x} Y10"));
        run(&mut d, 2.0);
        d.plate_point();
        assert_eq!(!d.zero_notes().is_empty(), warned, "{:?}", d.plate_pts);
    }
}

/// What the question before a start says the job is cut with: the file's own delay and speed win over the settings.
#[test]
fn the_values_of_the_cut_are_shown_before_the_start() {
    let mut d = desk(Demo::new());
    let shown = |d: &Desk| d.values.map(|v| v.rows().map(|(value, _)| value));
    d.set.pierce_s = 0.5;
    d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X200 F1500\nM5\n");
    assert_eq!(shown(&d), Some(["0.50 s".into(), "1500 mm/min".into()]));
    d.set.pierce_s = 0.0;
    d.rebuild();
    assert_eq!(shown(&d).unwrap()[0], "0.00 s");
    d.load("two.nc", b"G0 X10 Y10\nM3\nG4 P0.3\nG1 X200 F1500\nM5\nG0 X0\nM3\nG4 P0.8\nG1 X50 F900\nM5\n");
    assert_eq!(shown(&d), Some(["0.30 - 0.80 s".into(), "900 - 1500 mm/min".into()]));
    d.load("no-torch.nc", b"G0 X10 Y10\nM3\nM5\nG1 X200 F1500\n");
    assert!(d.values.is_none());
}

/// Two files read from the card at once would end up in one drawing under the second name, and that would be cut.
#[test]
fn a_file_on_the_card_is_read_alone() {
    let mut demo = Demo::new();
    let long = format!("G0 X10 Y10\nM3\n{}M5\nM30\n", "G1 X60 F3000\nG1 X10\n".repeat(4000));
    demo.files.insert("/LONG.NC".into(), long.into_bytes());
    demo.files.insert("/SHORT.NC".into(), b"G0 X300 Y300\nM3\nG1 X350 F3000\nM5\nM30\n".to_vec());
    let mut d = desk(demo);
    d.sd_preview("/LONG.NC");
    run(&mut d, 0.02);
    assert!(d.ctl.as_ref().unwrap().sd_reading(), "it is still being read");
    assert_eq!(d.lock(Act::Move), Some(Lock::Reading));
    d.sd_cut("/SHORT.NC");
    d.start_job();
    run(&mut d, 20.0);
    assert!(!d.running() && d.confirm.is_none(), "{:?}", d.confirm);
    assert_eq!(d.program.as_ref().map(|p| (p.name.as_str(), p.stats().pierces)), Some(("LONG.NC", 1)));
    d.sd_cut("/SHORT.NC");
    run(&mut d, 3.0);
    assert_eq!(d.confirm, Some(Confirm::Run("/SHORT.NC".into())));
    assert!((d.program.as_ref().unwrap().stats().cut_mm - 50.0).abs() < 1e-6);
}

/// The place reached is a length along the path, and that is another place once the marking counts or no longer counts.
#[test]
fn an_unfinished_job_goes_on_with_the_marking_it_was_cut_with() {
    let file: &[u8] = b"5\n+100+100\n9\n+500+0\n10\n5\n+0+100\n7\n+1000+0\n8\n";
    let mut d = desk(Demo::new());
    d.load("marked.mpg", file);
    let was = Journal { hash: fnv64(file), cut_mm: 30.0, marks: Some(d.set.mark_cut), ..Default::default() };
    let place = d.cut_ix.point_at(d.program.as_ref().unwrap(), 30.0);
    d.pending = Some(was);
    d.set.mark_cut = !d.set.mark_cut;
    d.rebuild();
    d.continue_pending();
    let at = d.resume.unwrap().d;
    assert_eq!(d.cut_ix.point_at(d.program.as_ref().unwrap(), at), place);
}

/// STOP while the rest of a job is still being written to the card: nothing was cut, and where the job stopped earlier must not be lost.
#[test]
fn an_unfinished_job_survives_a_start_that_did_not_get_to_cut() {
    let mut d = desk(Demo::new());
    d.load("part.nc", format!("G0 X10 Y10\nM3\n{}M5\n", "G1 X110 F1500\nG1 X10\n".repeat(400)).as_bytes());
    let was = Journal { hash: d.source.as_ref().unwrap().1, cut_mm: 480.0, ..Default::default() };
    d.pending = Some(was.clone());
    d.start_resume(480.0);
    run(&mut d, 0.1);
    assert!(d.ctl.as_ref().unwrap().uploading());
    d.stop();
    run(&mut d, 3.0);
    assert_eq!(d.pending, Some(was));
}

/// The cable comes out while this device sends the lines: the board cuts what it already has. Going on from the last place that was seen
/// would cut that again.
#[test]
fn what_the_board_cut_after_the_cable_came_out_counts_as_cut() {
    // The board takes all of the short job at once, but not of the long one
    for pieces in [20, 400] {
        let (demo, broken) = (Rc::new(RefCell::new(Demo::new())), Rc::new(Cell::new(false)));
        let link = || Box::new(Cable { demo: demo.clone(), broken: broken.clone() });
        let mut d = desk(Demo::new());
        d.connect(link());
        let path: String = (1..=pieces).map(|i| format!("G1 X{} F1500\n", 10 + i * 2)).collect();
        d.load("part.nc", format!("G0 X10 Y10\nM3\n{path}M5\n").as_bytes());
        d.use_sd = false;
        run(&mut d, 3.0);
        d.start_job();
        run(&mut d, 2.0);
        assert!(d.torch() && d.streaming());
        broken.set(true);
        run(&mut d, 30.0);
        let seen = d.pending.as_ref().unwrap().cut_mm;
        assert!(d.lost_hint().contains("lines it already has"));
        broken.set(false);
        d.connect(link());
        run(&mut d, 1.0);
        let (at, place) = (d.pending.as_ref().unwrap().cut_mm, d.tool_pos().unwrap().x - 10.0);
        assert!((at - place).abs() < 0.1 && at > seen + 5.0, "{pieces}: {at} mm, the torch is at {place}, last seen at {seen}");
        assert_eq!(d.finished_unseen(), pieces == 20, "{pieces}");
        assert!(d.resume_notes().iter().any(|i| i.level == Level::Warn));
        // Moved by hand afterwards: the place stays
        d.ctl.as_mut().unwrap().unlock();
        d.go_to(P::new(300.0, 10.0));
        run(&mut d, 10.0);
        d.continue_pending();
        assert_eq!(d.resume.map(|r| r.d), Some(at));
    }
}

/// After a pause the torch may be on its way again before the first report: no gap stays in the trail.
#[test]
fn a_pause_leaves_no_gap_in_the_trail() {
    let mut d = desk(Demo::new());
    d.load("part.nc", b"G0 X10 Y10\nM3\nG1 X210 F3000\nM5\nG0 X0 Y0\n");
    d.start_job();
    for _ in 0..2 {
        while !d.torch() && d.now < 30.0 {
            run(&mut d, 0.02);
        }
        run(&mut d, 1.0);
        d.ctl.as_mut().unwrap().toggle_hold();
        run(&mut d, 1.0);
        d.ctl.as_mut().unwrap().toggle_hold();
        run(&mut d, 0.2);
    }
    run(&mut d, 8.0);
    let shown: f64 = d.trail.segments().iter().flat_map(|s| s.windows(2)).map(|w| w[0].dist(w[1])).sum();
    assert!(!d.running() && (shown - 200.0).abs() < 0.5, "{shown}");
}
