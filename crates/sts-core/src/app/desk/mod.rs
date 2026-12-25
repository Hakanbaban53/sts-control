//! State of the desk at the machine: open job, connection, settings, SD card, plate, interrupted job and open questions.
//! The interface (`sts-ui`) only draws it and ties its keys to it.

mod ask;
mod away;
mod board;
mod card;
mod cut;
mod link;
mod notes;
mod part;
mod resume;
#[cfg(not(target_arch = "wasm32"))]
mod upgrade;

pub use ask::{Ask, Confirm, Question, checklist, from_card};
pub use away::Banner;
pub use link::{AutoLink, Dial, Link, PortItem, list_ports};
pub use notes::Note;
pub use resume::{ResumeUi, Running, journal_path};

use crate::backup::Change;
use crate::controller::{JobState, Tone};
use crate::estimate::{Estimate, Limits, estimate};
use crate::events::Events;
use crate::grbl::{State, Status};
use crate::job::{self, CutIndex, CutValues, Issue, MachineInfo, Plate, Transform};
use crate::journal::Journal;
use crate::rules::{Act, Facts, Lock, lock};
use crate::settings::Settings;
use crate::shop::Sample;
use crate::trail::Trail;
use crate::{Bounds, Controller, Lang, P, Path, Program, Refusal, Stats, Update, export, t};
use link::Calling;
use std::collections::BTreeMap;

/// Last part of the path, the name shown on screen.
pub fn file_name(path: impl AsRef<std::path::Path>) -> String {
    path.as_ref().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// What the event log knows about the machine; a line is written when it changes.
#[derive(Default)]
struct Seen {
    link: Option<String>,
    alarm: Option<u32>,
    estop: bool,
    job: Option<String>,
}

/// Something was opened: the screen goes to its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    Job,
    /// A firmware file or an update package.
    Package,
}

/// A short message to the user; it stays until `until`.
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub text: String,
    pub tone: Tone,
    pub until: f64,
}

/// A job zero that differs by more than this (mm) was moved.
const ZERO_MOVED: f64 = 0.01;

#[derive(Default)]
pub struct Desk {
    pub ctl: Option<Controller>,
    /// A machine recording that is finished but not written to a file; it survives a lost connection.
    pub recording: Option<String>,
    /// The program read from the file.
    pub base: Option<Program>,
    /// Placement of the part (mirror, turn, move to zero).
    pub part_t: Transform,
    /// Plate alignment points (job coordinates) and the result.
    pub plate_pts: Vec<P>,
    /// They were taken while a job was waiting to go on: they tell where the sheet is now, not the ones in its journal.
    plate_retaken: bool,
    pub plate: Option<Plate>,
    pub plate_err: Option<String>,
    /// The program in plate coordinates (for checking).
    pub placed: Option<Program>,
    /// The program that goes to the machine (turned to match the plate).
    pub program: Option<Program>,
    pub paths: Vec<Path>,
    pub lines: Vec<String>,
    pub est: Option<Estimate>,
    pub issues: Vec<Issue>,
    pub cut_ix: CutIndex,
    /// Dimensions of the program: not computed again every frame.
    pub stats: Stats,
    /// Pierce delay and speed the open job is cut with.
    pub values: Option<CutValues>,
    pub part_bounds: Option<Bounds>,
    /// Of the program that goes to the machine.
    pub bounds: Option<Bounds>,
    limits: (MachineInfo, Limits),
    /// Path (or name) and digest of the open file: kept in the journal.
    pub source: Option<(String, u64)>,
    /// The open file was read from the SD card: its placement is already applied and the plate does not turn it again.
    pub from_sd: bool,
    pub opened: Option<Opened>,
    /// Fit the drawing to the screen again.
    pub refit: bool,
    pub set: Settings,
    /// The trail that has been cut: a new piece starts each time the torch fires.
    pub trail: Trail,
    pub msg: Option<Msg>,
    pub now: f64,
    pub sample: Option<Sample>,

    pub ports: Vec<PortItem>,
    /// A board waiting in upload mode (BOOTSEL) is plugged in.
    pub boot_drive: bool,
    /// The virtual bench is open or bundled with the app; its connection is listed only then.
    pub bench_here: bool,
    /// We opened the bench and are waiting for it to accept connections: when to give up.
    bench_wait: Option<f64>,
    pub auto: AutoLink,
    pub link: Option<Link>,
    pub dial: Option<Dial>,
    /// The network connection being made: looking up a name can take many seconds, the window must not freeze.
    calling: Option<Calling>,
    /// The address and the code it is made with.
    asked: (String, String),
    /// A working connection broke: when to try it again.
    relink: Option<f64>,
    /// The app is not on the screen ([`Desk::leave`]).
    away: bool,
    /// The machine was paused because of that.
    left: bool,
    /// So was the start of a cut that was being written to the card.
    cut_waits: bool,
    /// The connection was set up again by itself.
    found_again: bool,
    /// When the machine was last heard.
    contact: Option<f64>,
    /// Trying again without being asked to: a failure is not announced.
    quiet: bool,
    /// Position of the machine when the connection broke, to notice if the board restarted meanwhile.
    lost_at: Option<[f64; 3]>,
    /// The board restarted and the job zero was not set since: a cut would be in the wrong place.
    zero_lost: bool,
    /// Last job zero seen (machine coordinates); if it changes the plate points are no longer valid.
    wco: Option<[f64; 3]>,
    seen_errors: u32,
    was_uploading: bool,
    was_watching: Option<bool>,
    /// The code on the machine's label; needed only for the first connection.
    pub pair_code: String,
    /// The last network connection was refused because of pairing.
    pub pair_why: Option<Refusal>,
    /// Pairing was closed: when to ask again, and when to give up.
    button_wait: Option<(f64, f64)>,
    /// Log in with the code alone: the machine refused the key of an earlier pairing.
    code_only: bool,

    pub connect_open: bool,
    pub confirm_start: bool,
    pub resume: Option<ResumeUi>,
    pub confirm: Option<Confirm>,
    /// The other device is sending the job line by line: asking whether to take control.
    pub take_ask: bool,
    pub dry_run: bool,
    /// If a card is in, write the job to the SD card first and cut from there. When off it is sent line by line.
    pub use_sd: bool,
    /// Jog direction being held right now.
    pub jog_dir: Option<(f64, f64)>,

    /// Selected file in the SD card list.
    pub sd_sel: Option<String>,
    /// The SD card list is on screen: SD errors are already shown there.
    pub sd_shown: bool,
    /// SD file known to have the same content as the job on screen.
    pub sd_match: Option<String>,
    /// This app wrote that file: the board can run it as it is.
    sd_ours: bool,
    /// A file on the card that should be cut: read, drawn and checked first, then a confirmation is asked.
    sd_then_cut: Option<String>,
    /// The unfinished job is only on the card: it goes on once it is read.
    sd_then_resume: bool,
    /// The job has not changed since the upload started.
    upload_is_current: bool,
    /// Name of the last job started from this device.
    job_name: String,
    /// Journal of the saved job.
    pub running_job: Option<Running>,
    /// An unfinished job found at start-up.
    pub pending: Option<Journal>,

    /// $ values being edited on the Settings page.
    pub edits: BTreeMap<u32, String>,
    /// Differences between an opened backup and the board: asking whether to write them.
    pub restore: Option<Vec<Change>>,
    /// Settings being written; checked against the board when it has answered everything.
    writing: Vec<Change>,
    /// The operator PIN was entered: open until this time.
    open_until: f64,
    pub events: Events,
    seen: Seen,
    pub files: crate::files::Browser,
    pub firmware: Option<crate::flash::Firmware>,
    pub flasher: crate::flash::Flasher,
    /// The browser version is as new as the machine it comes from.
    #[cfg(not(target_arch = "wasm32"))]
    pub updater: crate::updater::Updater,
}

impl Desk {
    pub fn new(set: Settings) -> Self {
        crate::lang::set(set.lang);
        let pending = journal_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| Journal::from_text(&t)).filter(|j| !j.done);
        let events = Events::open(crate::data_dir().map(|d| d.join("events.log")));
        Self { set, pending, events, use_sd: true, ..Default::default() }
    }

    /// Handles what comes from the board. Must be called with the window hidden too: if no line goes out the board turns the torch off.
    pub fn poll(&mut self, now: f64) {
        self.now = now;
        crate::applog::moved(self.ctl.is_some()); // while connected a frame is due several times a second
        if let Some(c) = self.ctl.as_mut() {
            c.poll(now);
            for t in &c.track {
                let sample = Sample { torch: t.torch, pos: t.pos, at: now };
                let last = self.sample.replace(sample);
                self.set.total.observe(last, sample);
                self.set.consumable.observe(last, sample);
                if t.new_job {
                    self.trail.clear();
                }
                self.trail.add(t, self.program.as_ref().map(|p| (p, &self.cut_ix)));
            }
        }
        self.update_journal();
        self.watch_events();
        self.watch_contact();
        #[cfg(not(target_arch = "wasm32"))]
        self.watch_updater();
    }

    /// Every frame: looks at USB, control and finished work.
    pub fn tick(&mut self) {
        self.watch_return();
        self.watch_call();
        self.watch_usb();
        self.watch_machine();
        self.watch_link();
        self.watch_button();
        self.watch_writing();
        // Checks and the time estimate are refreshed as machine settings arrive ($110/$111, $120/$121, $130/$131).
        let limits = self.machine_limits();
        if limits != self.limits {
            self.limits = limits;
            let opts = self.opts();
            if let (Some(placed), Some(program)) = (&self.placed, &self.program) {
                self.issues = job::check(placed, self.active_plate(), &opts, &limits.0);
                self.est = Some(estimate(program, &opts, &limits.1));
            }
        }
        self.watch_flash();
    }

    /// There is something to watch for while disconnected too: a board plugged into USB, or the update drive.
    pub fn waiting(&self) -> bool {
        if matches!(self.flasher.step, crate::flash::Step::WaitingDrive { .. }) {
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.updater.busy() {
            return true;
        }
        self.auto.on || self.connect_open || self.calling() || self.bench_wait.is_some() || self.relink.is_some() || self.auto.asked.is_some()
    }

    pub fn ok(&mut self, text: impl Into<String>) {
        self.say(text, Tone::Good, 4.0);
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        self.say(text, Tone::Warn, 4.0);
    }

    pub fn fail(&mut self, text: impl Into<String>) {
        self.say(text, Tone::Bad, 4.0);
    }

    /// Results and errors also go to the event log; a warning is only advice for the moment.
    fn say(&mut self, text: impl Into<String>, tone: Tone, s: f64) {
        let text = text.into();
        if tone != Tone::Warn {
            self.events.add(tone, text.as_str());
        } else {
            log::info!(target: "screen", "{tone:?}: {text}");
        }
        self.msg = Some(Msg { text, tone, until: self.now + s });
    }

    /// Writes to the event log when the connection, the emergency stop, an alarm or the job changes.
    fn watch_events(&mut self) {
        let up = self.ctl.as_ref().filter(|c| c.link_error.is_none() && c.status.is_some());
        let link = up.map(Controller::transport_name);
        if link != self.seen.link {
            match (&link, &self.seen.link) {
                (Some(n), _) => self.events.add(Tone::Quiet, t!("Connected: {}", n)),
                (None, Some(n)) if self.link_lost().is_some() => self.events.add(Tone::Bad, t!("Connection lost: {}", n)),
                _ => self.events.add(Tone::Quiet, t!("Disconnected")),
            }
            self.seen.link = link;
        }
        let Some(c) = self.ctl.as_ref().filter(|_| self.seen.link.is_some()) else { return };
        let (alarm, estop) = (c.alarm, self.estop());
        let job = (!c.uploading()).then(|| self.progress()).flatten().map(|p| p.0);
        // Why the job ended; if it ended while we were away nobody knows
        let (tone, end) = match (&c.job, &c.sd_job) {
            (_, Some(j)) if j.done && !j.stopped => (Tone::Good, t!("Job finished: {}")),
            (Some(j), None) if j.state == JobState::Done => (Tone::Good, t!("Job finished: {}")),
            _ => (Tone::Bad, t!("Job stopped before the end: {}")),
        };
        if estop != self.seen.estop {
            let (tone, text) = if estop { (Tone::Bad, t!("Emergency stop")) } else { (Tone::Quiet, t!("Emergency stop released")) };
            self.events.add(tone, text);
        }
        if let Some(a) = alarm.filter(|a| *a > 0 && self.seen.alarm != Some(*a) && !estop) {
            self.events.add(Tone::Bad, format!("{}: {}", t!("Alarm {}", a), crate::grbl::alarm_text(a)));
        }
        if job != self.seen.job {
            if let Some(name) = &self.seen.job {
                self.events.add(tone, end.replace("{}", name));
            }
            if let Some(name) = &job {
                self.events.add(Tone::Quiet, t!("Job started: {}", name));
            }
        }
        (self.seen.alarm, self.seen.estop, self.seen.job) = (alarm, estop, job);
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.set.lang = lang;
        crate::lang::set(lang);
        self.rebuild(); // texts of the job check should be in the new language too
    }

    pub fn tool_pos(&self) -> Option<P> {
        self.status().map(|s| s.wpos())
    }

    /// The machine is moving or a job is running: STOP must be visible on every page.
    pub fn busy(&self) -> bool {
        self.running() || self.link_lost().is_none() && matches!(self.state(), Some(State::Run | State::Jog | State::Hold(_)))
    }

    /// The machine stands and nothing is on its way to the board: looking a few times a second is enough.
    pub fn resting(&self) -> bool {
        !self.busy() && self.jog_dir.is_none() && self.ctl.as_ref().is_some_and(|c| c.settled() && !c.sd_reading() && c.status.is_some())
    }

    pub fn status(&self) -> Option<&Status> {
        self.ctl.as_ref()?.status.as_ref()
    }

    pub fn state(&self) -> Option<State> {
        self.ctl.as_ref().and_then(|c| c.state().cloned())
    }

    pub fn estop(&self) -> bool {
        self.status().is_some_and(|s| s.estop())
    }

    /// Whether the torch is burning. Unknown when the connection is lost, so it is not shown as burning.
    pub fn torch(&self) -> bool {
        self.link_lost().is_none() && self.status().is_some_and(|s| s.torch)
    }

    /// State of the torch: whether it burns, what the head card is doing, how many mm above the sheet it is.
    pub fn torch_text(&self) -> String {
        use sts_head::State;
        if self.link_lost().is_some() {
            return t!("Torch unknown").into();
        }
        let head = self.status().and_then(|s| s.head);
        let is = |s: State| head.is_some_and(|h| h.state == s as i32);
        let text = if self.torch() {
            t!("Torch on")
        } else if is(State::Probing) || is(State::ToPierce) {
            t!("Finding the sheet")
        } else if is(State::Homing) {
            t!("Head moving up to its top limit")
        } else {
            t!("Torch off")
        };
        head.and_then(|h| h.height).map_or_else(|| text.into(), |h| format!("{text}, {h:.1} mm"))
    }

    /// An error that stays until the user closes it.
    pub fn alert(&mut self, text: impl Into<String>) {
        self.say(text, Tone::Bad, f64::INFINITY);
    }

    /// If something cannot be done right now, gives the reason.
    pub fn refused(&mut self, act: Act) -> bool {
        let why = self.lock(act);
        if let Some(l) = why {
            self.warn(l.text());
        }
        why.is_some()
    }

    pub fn stop(&mut self) {
        self.jog_dir = None;
        if let Some(c) = self.ctl.as_mut() {
            c.stop();
            self.events.add(Tone::Warn, t!("STOP pressed"));
        }
    }

    pub fn zero_here(&mut self) {
        if let Some(c) = self.ctl.as_mut() {
            c.zero_xy();
            let here = c.status.as_ref().map(|s| P::new(s.mpos[0], s.mpos[1]));
            if self.zero_lost {
                self.msg = None; // the alert that asked for this
                self.position_found(here);
            }
        }
    }

    /// Takes the torch to the place picked in the preview (torch off, G0).
    pub fn go_to(&mut self, p: P) {
        if self.can(Act::Move)
            && let Some(c) = self.ctl.as_mut()
        {
            c.send(&format!("G21 G90 G0 X{} Y{}", export::num(p.x), export::num(p.y)));
        }
    }

    /// The app itself is being replaced.
    fn replacing(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.updater.replacing();
        #[cfg(target_arch = "wasm32")]
        false
    }

    pub fn facts(&self) -> Facts {
        Facts {
            linked: self.ctl.is_some(),
            lost: self.link_lost().is_some(),
            watching: self.watching(),
            network: self.ctl.as_ref().is_some_and(|c| c.role().is_some()),
            running: self.running(),
            reading: self.ctl.as_ref().is_some_and(Controller::sd_reading),
            ready: matches!(self.state(), Some(State::Idle)),
            updating: self.ctl.as_ref().and_then(|c| c.update()).is_some_and(Update::busy) || self.replacing(),
            moving: self.link_lost().is_none() && !matches!(self.state(), None | Some(State::Idle | State::Alarm | State::Sleep)),
            versions_differ: self.versions_differ(),
            locked: self.locked(),
        }
    }

    pub fn lock(&self, act: Act) -> Option<Lock> {
        lock(act, self.facts())
    }

    pub fn can(&self, act: Act) -> bool {
        self.lock(act).is_none()
    }
}

#[cfg(test)]
mod tests;
