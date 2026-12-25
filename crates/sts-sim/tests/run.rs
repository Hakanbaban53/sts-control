//! End to end with the real firmware. Skipped if the native firmware has not been built (`sim/native/build.sh`).

use std::sync::{Mutex, MutexGuard};
use sts_core::ExportOptions;
use sts_core::record::Recording;
use sts_sim::bench::{Bench, Options};
use sts_sim::motor::find_firmware;
use sts_sim::run::{JobRun, Outcome, Timed, exec};
use sts_sim::sheet::{CELL, METAL};
use sts_sim::spec::Spec;

const FRAME: &str = "G21 G90\nM5\nG0 X10 Y10\nM3\nG1 X60 Y10 F1500\nG1 X60 Y60\nG1 X10 Y60\nG1 X10 Y10\nM5\nM30\n";

/// Runs one by one: every trial has a firmware process and timeouts on the real clock (uploading to the SD card).
static TURN: Mutex<()> = Mutex::new(());

fn order() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

fn bench(speed: f32) -> Option<Bench> {
    let firmware = find_firmware();
    if !firmware.exists() {
        eprintln!("skipped: {} is missing", firmware.display());
        return None;
    }
    Some(Bench::new(Spec::cldmstr1(), Options { firmware, address: "127.0.0.1:0".into(), speed, sd: true, net: None }).unwrap())
}

fn cut(t: &mut Bench, sd: bool, events: &[&str]) -> Outcome {
    cut_with_head(t, sd, false, (60.0, 60.0), events)
}

fn cut_with_head(t: &mut Bench, sd: bool, head: bool, zero: (f64, f64), events: &[&str]) -> Outcome {
    let events: Vec<Timed> = events.iter().map(|o| o.parse().unwrap()).collect();
    let opt = ExportOptions { pierce_s: 0.5, ..Default::default() };
    exec(t, JobRun { name: "square.nc".into(), bytes: FRAME.into(), opt, zero, sd, head, events, log_lines: false }).unwrap()
}

#[test]
fn square_drops_at_the_right_size() {
    let _turn = order();
    for sd in [false, true] {
        let Some(mut t) = bench(0.0) else { return };
        let r = cut(&mut t, sd, &[]);
        assert!(!r.failed, "{}", r.report_text);
        let [p] = &t.d.sheet.parts[..] else { panic!("{}", r.report_text) };
        let (w, h) = p.length();
        let expected = 50.0 - t.d.t.torch.kerf;
        assert!((w - expected).abs() < 1.1 && (h - expected).abs() < 1.1, "{w} x {h}");
    }
}

/// Two cuts close together: the real firmware turns the torch off on the rapid, and the sheet between them is not even scratched.
#[test]
fn torch_is_off_on_rapids() {
    let _turn = order();
    let Some(mut t) = bench(0.0) else { return };
    let twin = "G21 G90\nG0 X10 Y10\nM3\nG1 Y60 F1500\nM5\nG0 X25 Y10\nM3\nG1 Y60\nM5\nM30\n";
    let r = exec(&mut t, JobRun { name: "two.nc".into(), bytes: twin.into(), opt: ExportOptions::default(), zero: (60.0, 60.0), sd: true, head: false, events: vec![], log_lines: false }).unwrap();
    assert!(!r.failed && t.d.totals.pierce == 2, "{}", r.report_text);
    let s = &t.d.sheet;
    let [x0, y0] = [70.0 - s.sheet_spec.corner[0], 70.0 - s.sheet_spec.corner[1]];
    let cells = |x: f64, y: f64| s.cells[(y / CELL) as usize * s.nx + (x / CELL) as usize];
    let gap = (0..100).flat_map(|i| (0..20).map(move |j| (x0 + 2.0 + f64::from(j) * 0.55, y0 + f64::from(i) * 0.5)));
    assert!(gap.clone().count() > 1000 && gap.into_iter().all(|(x, y)| cells(x, y) == METAL), "the torch burned on a rapid");
    assert_ne!(cells(x0, y0 + 25.0), METAL, "the cut itself is in place");
}

#[test]
fn estop_kills_the_torch_and_ends_the_job() {
    let _turn = order();
    let Some(mut t) = bench(0.0) else { return };
    let r = cut(&mut t, true, &["3:estop"]);
    assert!(r.status.is_err() && !t.d.torch && t.d.sheet.parts.is_empty(), "{}", r.report_text);
}

#[test]
fn the_card_job_goes_on_without_the_cable() {
    let _turn = order();
    let Some(mut t) = bench(0.0) else { return };
    let r = cut(&mut t, true, &["3:cable"]);
    assert!(!t.d.torch && t.d.sheet.parts.len() == 1, "{}", r.report_text);
}

#[test]
fn hold_and_resume_leaves_no_uncut_bridge() {
    let _turn = order();
    let Some(mut t) = bench(0.0) else { return };
    let r = cut(&mut t, true, &["3:hold", "6:resume"]);
    assert_eq!(t.d.sheet.parts.len(), 1, "{}", r.report_text);
}

#[test]
fn a_machine_recording_cuts_the_same_part() {
    let _turn = order();
    let Some(mut t) = bench(1.0) else { return };
    let r = cut(&mut t, false, &["2:hold", "3:resume"]); // the app must notice that the torch burns again
    drop(t);
    let recording = Recording::parse(&r.recording).unwrap();
    assert!(recording.events.len() > 1);
    let mut t = bench(0.0).unwrap();
    t.play(recording);
    while t.playback().is_some_and(|(current, last)| current < last) {
        t.step();
    }
    assert_eq!(t.d.sheet.parts.len(), 1, "cut {:.0} mm", t.d.totals.cut_mm);
}

/// The head card's own logic with the real main board firmware: only the CUT, READY and HEALTHY wires and the serial lines.
#[test]
fn head_card_cuts() {
    let _turn = order();
    let Some(mut t) = bench(0.0) else { return };
    // It is put on hold and resumed while looking for the sheet and while cutting
    let r = cut_with_head(&mut t, true, true, (60.0, 60.0), &["6:hold", "8:resume", "18:hold", "20:resume"]);
    assert!(!r.failed && t.d.sheet.parts.len() == 1 && t.d.totals.pierce == 2, "{}", r.report_text);
    assert!((t.d.z - 15.0).abs() < 0.3 && !t.d.torch, "waits 15 mm up when idle: {}", t.d.z);
}

#[test]
fn head_card_stops_the_machine_on_a_fault() {
    let _turn = order();
    for (zero, event, reason) in [
        ((60.0, 60.0), "13:arc", "The arc went out while cutting"),
        ((60.0, 60.0), "5:arc", "The arc did not transfer to the sheet"),
        ((1445.0, 60.0), "99:arc", "No sheet found under the torch"),
        ((60.0, 60.0), "13:estop", "Emergency stop is pressed"),
    ] {
        let Some(mut t) = bench(0.0) else { return };
        let r = cut_with_head(&mut t, true, true, zero, &[event]);
        assert!(r.status.is_err() && !t.d.torch && t.d.sheet.parts.is_empty() && r.report_text.contains(reason), "{event}: {}", r.report_text);
    }
}
