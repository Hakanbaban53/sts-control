//! Headless trial: sends the file over USB just as the app does, and finally writes what became of the sheet.
//! For agents and automated tests: the output is short, the result is in the exit code.

use crate::bench::Bench;
use crate::world::Severity;
use std::fmt::Write;
use std::time::{Duration, Instant};
use sts_core::controller::{Controller, JobState};
use sts_core::grbl::State;
use sts_core::tcp::Tcp;
use sts_core::{ExportOptions, export};

/// An event in the scenario: `s` seconds (virtual) after the job starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Timed {
    pub s: f64,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Estop,
    Cable,
    CutArc,
    Person,
    Power,
    Jam,
    Hold,
    Resume,
}

impl std::str::FromStr for Timed {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (t, name) = s.split_once(':').ok_or("it must be \"seconds:event\", e.g. 5:estop")?;
        let what = match name {
            "estop" => What::Estop,
            "cable" => What::Cable,
            "arc" => What::CutArc,
            "person" => What::Person,
            "power" => What::Power,
            "jam" => What::Jam,
            "hold" => What::Hold,
            "resume" => What::Resume,
            _ => return Err(format!("unknown event: {name} (estop, cable, arc, person, power, jam, hold, resume)")),
        };
        Ok(Self { s: t.parse().map_err(|_| format!("not a number of seconds: {t}"))?, what })
    }
}

pub struct JobRun {
    pub name: String,
    pub bytes: Vec<u8>,
    pub opt: ExportOptions,
    /// Where job zero is in machine coordinates.
    pub zero: (f64, f64),
    /// Write to the SD card and cut from there (the app's default); line by line otherwise.
    pub sd: bool,
    /// Head card fitted (`$450`): it finds the sheet, fires the torch and sets the height.
    pub head: bool,
    pub events: Vec<Timed>,
    /// Also write the last lines of the talk with the board.
    pub log_lines: bool,
}

pub struct Outcome {
    /// Whether the job ran to the end; if not, why.
    pub status: Result<(), String>,
    pub report_text: String,
    pub failed: bool,
    /// Machine recording of the run.
    pub recording: String,
}

/// At most this speed when sending line by line.
const STREAM_SPEED: f32 = 15.0;

struct Run<'a> {
    t: &'a mut Bench,
    c: Controller,
    t0: Instant,
}

impl Run<'_> {
    /// Runs until `finished` is true. `us`: at most this much virtual time.
    fn wait(&mut self, us: u64, mut finished: impl FnMut(&mut Self) -> bool) -> bool {
        let (last, wall_start) = (self.t.d.us + us, Instant::now());
        while !finished(self) {
            if self.t.d.us > last || wall_start.elapsed() > Duration::from_secs(600) {
                return false;
            }
            let busy = self.t.step();
            self.c.poll(self.t0.elapsed().as_secs_f64());
            if !busy {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        true
    }

    fn off_metal(&mut self) -> bool {
        let mut report_text = None;
        self.wait(120_000_000, |k| {
            // Expect at least one new status report after the answer: an old "Idle" on its way makes the motion look not started
            let n = k.c.reports();
            k.c.settled() && n > *report_text.get_or_insert(n) + 1 && k.c.state() == Some(&State::Idle)
        })
    }
}

pub fn exec(t: &mut Bench, job: JobRun) -> Result<Outcome, String> {
    let program = sts_core::load(&job.name, &job.bytes);
    if program.ops.is_empty() {
        return Err(format!("{}: there is nothing to cut", job.name));
    }
    let lines = export::to_grbl(&program, &job.opt);
    let c = Controller::new(Box::new(Tcp::connect(&t.address().to_string()).map_err(|e| e.to_string())?));
    let mut k = Run { t, c, t0: Instant::now() };
    k.c.status_interval = 0.02; // in fast mode virtual time runs ahead of real time
    if !k.off_metal() {
        return Err(format!("The machine did not become ready: {:?}", k.c.state()));
    }
    if job.head {
        k.c.send("$450=1");
        if !k.wait(60_000_000, |k| k.c.status.as_ref().and_then(|s| s.head).is_some_and(|h| h.state == sts_head::State::Idle as i32)) {
            return Err("The head card did not become ready".into());
        }
    }
    let (x, y) = job.zero;
    k.c.send(&format!("G53 G0 X{x} Y{y}"));
    k.off_metal();
    k.c.zero_xy();
    k.off_metal();

    let start = k.t.d.us;
    k.c.record(true);
    if job.sd {
        // The board's upload times make sense in real seconds: in fast mode they would time out
        let speed = k.t.speed();
        k.t.set_speed(1.0);
        let t0 = Instant::now();
        k.wait(3_600_000_000, |k| t0.elapsed() > Duration::from_millis(80) && k.c.state() == Some(&State::Idle)); // let the firmware slow down
        k.wait(5_000_000, |k| {
            k.c.sd_probe();
            k.c.sd_ready()
        });
        if !k.c.cut(&job.name, lines, program.stats().travel_mm(false), true)? {
            return Err("The SD card does not show up".into());
        }
        k.wait(600_000_000, |k| !k.c.uploading());
        k.t.set_speed(speed);
    } else {
        // Lines go out in real time: if the virtual clock runs far ahead the machine starves and the 4 s guard stops the job
        k.t.set_speed(if k.t.speed() == 0.0 { STREAM_SPEED } else { k.t.speed().min(STREAM_SPEED) });
        k.c.cut(&job.name, lines, program.stats().travel_mm(false), false)?;
    }
    let mut events = job.events;
    events.sort_by(|a, b| a.s.total_cmp(&b.s));
    // The seconds of the events count from the machine's first move. The status report is not used: in fast mode a short rapid can be missed
    let travelled = |k: &Run| k.t.d.totals.cut_mm + k.t.d.totals.rapid_mm + k.t.d.totals.uncut_mm;
    let (start_path, mut cut_start) = (travelled(&k), None);
    let mut status = Err("time ran out".to_string());
    let mut held = None;
    k.wait(4 * 3_600_000_000, |k| {
        if cut_start.is_none() && travelled(k) > start_path {
            cut_start = Some(k.t.d.us);
        }
        let elapsed_s = cut_start.map_or(-1.0, |b| (k.t.d.us - b) as f64 / 1e6);
        while events.first().is_some_and(|o| o.s <= elapsed_s) {
            match events.remove(0).what {
                What::Estop => k.t.estop(true),
                What::Cable => k.t.cable(false),
                What::CutArc => k.t.break_arc(),
                What::Person => k.t.person(true),
                What::Power => drop(k.t.power(false)),
                What::Jam => k.t.jam(5.0),
                What::Hold => k.c.hold(),
                What::Resume => k.c.resume(),
            }
        }
        // If nothing in the scenario would resume it, waiting has no end
        // (in fast mode the status report can be old: if the torch is burning the machine is not on hold)
        let hold = matches!(k.c.state(), Some(State::Hold(_))) && !k.t.d.torch;
        let since = if hold { *held.get_or_insert(k.t.d.us) } else { k.t.d.us };
        held = hold.then_some(since);
        status = if events.is_empty() && k.t.d.us - since > 5_000_000 {
            Err("it was put on hold".into())
        } else if let Some(e) = &k.c.link_error {
            Err(format!("the connection was lost: {e}"))
        } else if let Some(j) = &k.c.job {
            match &j.state {
                JobState::Running => return false,
                JobState::Done => Ok(()),
                JobState::Stopped(n) => Err(n.clone()),
            }
        } else if let Some(j) = &k.c.sd_job {
            match (j.done, j.stopped) {
                (true, false) => Ok(()),
                (_, true) => Err(k.c.sd_error.clone().unwrap_or("the job stopped".into())),
                _ => return false,
            }
        } else if let Some(sts_core::controller::UploadStage::Failed(e)) = k.c.upload.as_ref().map(|u| &u.stage) {
            Err(format!("could not be uploaded to the SD card: {e}"))
        } else {
            return false;
        };
        true
    });
    // If the cable is out, cutting from the SD card goes on: watch until the machine stops
    let mut dur = (0u64, 0u64);
    let cut_off = k.c.link_error.is_some();
    k.wait(if cut_off { 3_600_000_000 } else { 2_000_000 }, |k| {
        let (grain, d) = (travelled(k).to_bits(), &k.t.d);
        if grain != dur.0 || d.torch {
            dur = (grain, d.us);
        }
        d.us - dur.1 > 1_500_000 || !k.t.has_power()
    });

    let recording = k.c.record(false).unwrap_or_default();
    let d = &k.t.d;
    let mut r = String::new();
    let _ = writeln!(r, "result: {}", status.as_ref().map_or_else(|e| format!("STOPPED ({e})"), |()| "finished".into()));
    let o = &d.totals;
    let _ = writeln!(r, "time: {:.1} s, cut {:.0} mm, pierces {}, arc {:.1} s", (d.us - start) as f64 / 1e6, o.cut_mm, o.pierce, o.arc_us as f64 / 1e6);
    if o.uncut_mm > 0.5 || o.lost_steps > 0 || d.offset.abs() > 0.05 {
        let _ = writeln!(r, "path not cut through {:.0} mm, lost steps {}, gantry skew {:.2} mm", o.uncut_mm, o.lost_steps, d.offset);
    }
    let _ = writeln!(r, "torch: {}, head X{:.2} Y{:.2}", if d.torch { "ON" } else { "off" }, d.x, d.y);
    let _ = writeln!(r, "parts dropped: {}", d.sheet.parts.len());
    for p in &d.sheet.parts {
        let (w, h) = p.length();
        let _ = writeln!(r, "  {}: {w:.1} x {h:.1} mm, {:.1} cm2", p.no, p.area_mm2 / 100.0);
    }
    for e in d.events.iter().filter(|e| e.us >= start && e.severity != Severity::Info) {
        let _ = writeln!(r, "{} {:.1} s: {}", if e.severity == Severity::Error { "ERROR" } else { "warning" }, (e.us - start) as f64 / 1e6, e.label);
    }
    if job.log_lines {
        for l in &k.c.log {
            let _ = writeln!(r, "{} {}", if l.dir == sts_core::controller::Dir::Sent { ">" } else { "<" }, l.text);
        }
    }
    let failed = status.is_err() || d.torch || d.offset.abs() > 0.5 || d.events.iter().any(|e| e.us >= start && e.severity == Severity::Error);
    Ok(Outcome { status, report_text: r, failed, recording })
}
