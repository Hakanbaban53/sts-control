//! The controller that connects to grblHAL, sends jobs and follows the status.
//!
//! Single-threaded: the interface calls `poll(now)` every frame. This way the same code
//! runs on the desktop and in a browser (WASM). Streaming is by "character counting": lines are sent
//! one after another without overfilling grblHAL's serial buffer, and each "ok" takes one line out of it.

mod card;
mod job;
mod jog;
mod net;
mod reply;
mod transport;

pub(crate) use card::sd_path;
pub use card::{SdFile, SdJob, Upload, UploadStage};
pub use job::{Job, JobState};
pub use jog::JOG_LEAD;
pub use reply::Parts;
use reply::Seen;
pub use transport::Transport;
pub(crate) use transport::write_all;

use crate::export::num;
use crate::grbl::{State, Status, rt};
use crate::program::P;
use crate::record::Recorder;
use crate::t;
use job::InFlight;
use std::collections::VecDeque;
use std::io;
use sts_gate::torch::Torch;
use transport::Closed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Sent,
    Received,
    Note,
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub at: f64,
    pub dir: Dir,
    pub text: String,
}

/// Colour of [`Controller::headline`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Cut,
    Move,
    Warn,
    Bad,
    Quiet,
}

/// Where the torch was in one status report.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    pub pos: P,
    pub torch: bool,
    /// mm/min
    pub feed: f64,
    /// The first report of a job that another device started.
    pub new_job: bool,
}

pub struct Controller {
    transport: Box<dyn Transport>,
    rx: Vec<u8>,
    inflight: VecDeque<InFlight>,
    manual: VecDeque<String>,
    rx_capacity: usize,
    last_status_req: f64,
    now: f64,
    pub status: Option<Status>,
    status_count: u64,
    /// The reports that came in the last [`Controller::poll`]: many at once if the app had been standing still.
    pub track: Vec<Track>,
    /// Reports in a row with the machine idle, and whether it rested since the last cut that is not from the SD card.
    idle: u64,
    rested: bool,
    /// What was being cut from the SD card when an earlier connection broke, and how much of the file had been read.
    pub(crate) sd_before: Option<(String, f32)>,
    torch: Torch,
    wco: Option<[f64; 3]>,
    pub job: Option<Job>,
    pub alarm: Option<u32>,
    pub last_error: Option<(String, u32)>,
    pub firmware: Option<String>,
    pub board: Option<String>,
    /// Fitted parts reported by the board with `$I`. `None`: the firmware does not report them (old version) or they have not been read yet.
    pub parts: Option<Parts>,
    /// Last fault reported by the head card; whoever reads it takes it.
    pub head_fault: Option<u8>,
    /// The main board had frozen and restarted; whoever reads it clears it.
    pub was_frozen: bool,
    /// The board found its memory empty or unreadable and went back to its default settings; whoever reads it clears it.
    pub defaults_loaded: bool,
    pub log: VecDeque<LogLine>,
    pub link_error: Option<String>,
    /// The connection itself broke (cable, network); otherwise the board only went silent.
    pub broken: bool,
    /// Machine settings read with `$$`.
    pub settings: std::collections::BTreeMap<u32, String>,
    /// Pins as the board itself reports them (`$PINS`): GP number and job.
    pub pins: Vec<(u8, String)>,
    feed_ov: Option<u32>,
    /// Interval of status reports (seconds).
    pub status_interval: f64,
    /// Jogging while held: (direction, start time, distance sent in mm).
    hold_jog: Option<((f64, f64), f64, f64)>,
    /// Whether `$I` and `$$` have been sent. After connecting the status is awaited first: if the board is cutting from the SD card
    /// grblHAL stops the job on any line it receives, so no line is sent until the job ends.
    probed: bool,
    /// Whether the board has the SD card plugin ("FS stream" in the output of `$I`).
    pub sd_capable: bool,
    /// Uploading a file to the SD card (YMODEM).
    pub upload: Option<Upload>,
    /// The job the board is cutting from the SD card.
    pub sd_job: Option<SdJob>,
    /// Files on the SD card (`$F`). `None`: not read yet, or no card is in.
    pub sd_files: Option<Vec<SdFile>>,
    /// Lines received while the answer to `$F` is collected.
    sd_collect: Option<Vec<SdFile>>,
    /// Last SD error (no card in, etc.).
    pub sd_error: Option<String>,
    /// File being read with `$F<=`: (path, lines collected).
    sd_dump: Option<(String, String)>,
    /// A file that has been read completely (path, content); the interface takes it.
    pub sd_text: Option<(String, String)>,
    /// Time of the last data from the board; silence is measured from here.
    last_rx: Option<f64>,
    last_poll: f64,
    last_hold_call: f64,
    /// When a jog last went out.
    last_jog: f64,
    /// The app is not on the screen: no more lines of a job go out.
    pub(crate) wait: bool,
    /// After a line error, reset once the machine has stopped (number of reports at the time of the error).
    reset_when_stopped: Option<u64>,
    /// Number of refused lines outside a job (manual command, setting, SD): the interface notices it growing and reports it.
    pub error_count: u32,
    unlock_after_reset: bool,
    /// This device was in control on the last frame.
    had_control: bool,
    /// Machine recording that can be played on the virtual bench.
    recorder: Option<Recorder>,
    /// The status report last written to the log file, and when.
    reported: Option<(Seen, f64)>,
}

/// If the board is silent for this long the "no answer" warning shows (seconds).
pub const SILENT_WARN: f64 = 2.0;
/// If it is silent for this long the connection counts as lost. When Wi-Fi breaks the operating system gives no error for a long time.
pub const SILENT_LOST: f64 = 8.0;
/// grblHAL's line limit is 256 characters.
const LINE_MAX: usize = 250;

const LOG_MAX: usize = 400;
impl Controller {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        let mut c = Self {
            transport,
            rx: Vec::new(),
            inflight: VecDeque::new(),
            manual: VecDeque::new(),
            rx_capacity: 128, // updated from Bf in the first status report
            last_status_req: f64::NEG_INFINITY,
            now: 0.0,
            status: None,
            status_count: 0,
            track: Vec::new(),
            idle: 0,
            rested: false,
            sd_before: None,
            torch: Torch::default(),
            wco: None,
            job: None,
            alarm: None,
            last_error: None,
            firmware: None,
            board: None,
            parts: None,
            head_fault: None,
            was_frozen: false,
            defaults_loaded: false,
            log: VecDeque::new(),
            link_error: None,
            broken: false,
            pins: Vec::new(),
            settings: Default::default(),
            feed_ov: None,
            status_interval: 0.1,
            hold_jog: None,
            probed: false,
            sd_capable: false,
            upload: None,
            sd_job: None,
            sd_files: None,
            sd_collect: None,
            sd_error: None,
            sd_dump: None,
            sd_text: None,
            last_rx: None,
            last_poll: f64::NEG_INFINITY,
            last_hold_call: f64::NEG_INFINITY,
            last_jog: f64::NEG_INFINITY,
            wait: false,
            reset_when_stopped: None,
            error_count: 0,
            unlock_after_reset: false,
            had_control: false,
            recorder: None,
            reported: None,
        };
        c.had_control = c.in_control();
        c.note(t!("Connected: {}", c.transport.name()));
        c
    }

    pub fn transport_name(&self) -> String {
        self.transport.name()
    }

    /// Starts or ends a machine recording; returns the text of the recording when it ends.
    pub fn record(&mut self, on: bool) -> Option<String> {
        let done = self.recorder.take();
        self.recorder = on.then(|| Recorder::new(self.now));
        done.map(|r| r.text().to_string())
    }

    /// Whether every line sent has been answered.
    pub fn settled(&self) -> bool {
        self.inflight.is_empty() && self.manual.is_empty()
    }

    pub fn recording(&self) -> bool {
        self.recorder.is_some()
    }

    fn push_log(&mut self, dir: Dir, text: String) {
        if let Some(r) = self.recorder.as_mut().filter(|_| dir != Dir::Sent) {
            r.event(self.now, &text);
        }
        if self.log.len() >= LOG_MAX {
            self.log.pop_front();
        }
        self.log.push_back(LogLine { at: self.now, dir, text });
    }

    pub fn note(&mut self, text: impl Into<String>) {
        let text = text.into();
        log::info!(target: "app", "{text}");
        self.push_log(Dir::Note, text);
    }

    /// Lets go of a broken connection; what is known of the machine stays on screen.
    pub fn hang_up(&mut self) {
        self.transport = Box::new(Closed);
    }

    fn lost(&mut self, e: &io::Error) {
        self.broken = true;
        if self.link_error.is_some() {
            return; // said once: a dead connection gives the same error on every read
        }
        log::error!(target: "board", "the connection broke: {e} ({:?})", e.kind());
        self.note(t!("Connection error: {}", e));
        if e.kind() == io::ErrorKind::InvalidData {
            self.link_error = Some(e.to_string()); // a comment we wrote ourselves
            return;
        }
        let net = self.transport.role().is_some();
        self.link_error = Some(if net { t!("Network lost or machine switched off") } else { t!("Cable unplugged or board switched off") }.into());
    }

    /// Forgets the waiting lines and their answers.
    fn drop_queues(&mut self) {
        self.inflight.clear();
        self.manual.clear();
        self.hold_jog = None;
        self.reset_when_stopped = None;
        self.sd_dump = None;
        self.sd_collect = None;
    }

    fn raw(&mut self, data: &[u8]) {
        if !self.in_control() {
            return;
        }
        match data {
            [rt::STATUS] => {}
            b"\n" => log::debug!(target: "board", "> (empty line)"),
            [b] => log::debug!(target: "board", "> 0x{b:02X} {}", rt::name(*b)),
            _ if self.upload.as_ref().is_some_and(|u| u.raw()) => {} // packets of a file
            _ => log::debug!(target: "board", "> {}", String::from_utf8_lossy(data).trim_end()),
        }
        if let Err(e) = self.transport.write(data) {
            self.lost(&e);
        }
    }

    /// Whether lines may be sent to the board: this device is in control, and there is no job or upload. While cutting from the SD card a line stops
    /// the job in grblHAL; a line sent during an upload would run at an unexpected moment after it.
    fn free(&self) -> Result<(), String> {
        let why = if !self.in_control() {
            t!("This device does not have control, take control first")
        } else if self.job_running() || self.sd_running() {
            t!("A job is running")
        } else if self.uploading() {
            t!("A file is being uploaded to the SD card")
        } else {
            return Ok(());
        };
        Err(why.into())
    }

    /// [`Controller::free`] and the machine is idle.
    fn idle(&self) -> Result<(), String> {
        self.free()?;
        if self.sd_reading() {
            return Err(t!("The file is being read from the card.").into());
        }
        match self.state() {
            Some(State::Idle) => Ok(()),
            Some(s) => Err(t!("Machine is not ready: {}", s.label())),
            None => Err(t!("No status from the machine yet").into()),
        }
    }

    /// Version read from the welcome line: "GrblHAL 1.1f ['$' or …]" → "grblHAL 1.1f".
    pub fn firmware_label(&self) -> Option<String> {
        let f = self.firmware.as_deref()?.split('[').next()?.trim();
        Some(f.replacen("GrblHAL", "grblHAL", 1))
    }

    pub fn realtime(&mut self, b: u8) {
        self.raw(&[b]);
    }

    /// Number of status reports received so far.
    pub fn reports(&self) -> u64 {
        self.status_count
    }

    pub fn state(&self) -> Option<&State> {
        self.status.as_ref().map(|s| &s.state)
    }

    /// Manual command (MDI). Not accepted while a job runs.
    pub fn send(&mut self, line: &str) -> bool {
        if let Err(e) = self.free() {
            self.note(t!("Command not sent: {}", e));
            return false;
        }
        let line = line.trim();
        if !line.is_ascii() || line.len() > LINE_MAX {
            // bytes above 0x80 are real-time commands in grblHAL (a UTF-8 "Ş" could toggle the torch)
            self.note(t!("Command not sent: contains non-ASCII letters or a line that is too long"));
            return false;
        }
        self.manual.push_back(line.to_string());
        true
    }

    /// A command typed by hand. One that writes a setting is followed by a read of the settings: limits, speeds and the unit of the
    /// reports are taken from them.
    pub fn typed(&mut self, line: &str) -> bool {
        let bare: String = line.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
        let writes = bare.contains('=') && bare.strip_prefix('$').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()) || r.starts_with("RST"));
        self.send(line) && (!writes || self.send("$$"))
    }

    /// State of the machine in a word or two: every interface shows this and picks its colour from [`Tone`].
    pub fn headline(&self) -> (String, Tone) {
        let torch = self.status.as_ref().is_some_and(|s| s.torch);
        let (t, tone) = match self.state() {
            _ if self.link_error.is_some() => (t!("Connection lost"), Tone::Bad),
            _ if !self.uploading() && self.silent_for() > SILENT_WARN => (t!("No answer"), Tone::Warn),
            _ if self.status.as_ref().is_some_and(Status::estop) => (t!("EMERGENCY STOP"), Tone::Bad),
            Some(State::Alarm) if self.alarm == Some(10) => (t!("EMERGENCY STOP"), Tone::Bad),
            Some(State::Alarm) if self.alarm == Some(3) => (t!("Stopped"), Tone::Bad), // our own STOP does this
            Some(State::Alarm) => match self.alarm {
                Some(n @ 1..) => return (t!("Alarm {}", n), Tone::Bad),
                _ => (t!("Locked"), Tone::Bad),
            },
            Some(State::Run) if torch => (t!("Cutting"), Tone::Cut),
            Some(State::Run) => (t!("Moving"), Tone::Move),
            Some(State::Hold(_)) => (t!("Paused"), Tone::Warn),
            Some(State::Jog) => (t!("Jogging"), Tone::Move),
            // M3 waits until the head card has fired the torch; grblHAL reports "Idle" meanwhile
            Some(State::Idle) if self.status.as_ref().and_then(|s| s.head).is_some_and(|h| h.lighting()) => (t!("Lighting the torch"), Tone::Cut),
            Some(State::Idle) if torch => (t!("Piercing"), Tone::Cut), // the pierce delay is a pause to grblHAL
            Some(State::Idle) => (t!("Ready"), Tone::Good),
            Some(s) => return (s.label().into(), Tone::Quiet),
            None => (t!("Connecting"), Tone::Quiet),
        };
        (t.into(), tone)
    }

    /// For how many seconds the board has been silent (counts when the connection is lost or it never spoke, too).
    pub fn silent_for(&self) -> f64 {
        self.last_rx.map_or(0.0, |t| (self.now - t).max(0.0))
    }

    /// Whether a pause does something. During the pierce the board keeps it and stops as soon as the delay is over.
    pub fn can_hold(&self) -> bool {
        self.link_error.is_none() && (matches!(self.state(), Some(State::Run | State::Jog)) || self.status.as_ref().is_some_and(|s| s.torch) && matches!(self.state(), Some(State::Idle)))
    }

    /// Pauses what moves, or resumes what is paused.
    pub fn toggle_hold(&mut self) {
        match self.state() {
            Some(State::Hold(1)) => {} // still slowing down: the board would ignore it
            Some(State::Hold(_)) => self.resume(),
            _ if self.can_hold() => self.hold(),
            _ => {}
        }
    }

    pub fn hold(&mut self) {
        self.realtime(rt::FEED_HOLD);
    }

    pub fn resume(&mut self) {
        self.realtime(rt::CYCLE_START);
    }

    /// Software emergency stop: grblHAL cuts motion and torch at once and the job is cancelled.
    pub fn stop(&mut self) {
        if let Some(r) = self.transport.stop() {
            if let Err(e) = r {
                self.lost(&e);
            }
        } else {
            if self.upload.as_ref().is_some_and(|u| u.raw()) {
                // During an upload 0x18 is YMODEM's cancel byte: the transfer is closed first, and the reset is handled after that
                self.raw(&[crate::ymodem::CAN, crate::ymodem::CAN]);
            }
            self.realtime(rt::RESET);
        }
        self.unlock_after_reset = false;
        self.drop_queues();
        if let Some(j) = self.sd_job.as_mut() {
            j.stop();
        }
        if self.upload.as_ref().is_some_and(|u| u.raw() || u.stage == UploadStage::Mount) {
            self.upload = None;
        }
        self.note(t!("STOP: reset sent"));
        self.abort_job(t!("Stopped by the operator").into());
    }

    /// Clears the alarm lock. After an emergency stop or limit alarm grblHAL refuses `$X` until a reset (error:79):
    /// so it is reset first, and `$X` goes out when the board greets again.
    pub fn unlock(&mut self) {
        if self.free().is_err() {
            return;
        }
        self.manual.clear();
        self.realtime(rt::RESET);
        self.unlock_after_reset = true;
    }

    /// Makes the current position job zero.
    pub fn zero_xy(&mut self) {
        self.send("G10 L20 P1 X0 Y0");
    }

    /// Puts job zero at this place in machine coordinates.
    pub fn set_zero(&mut self, at: P) {
        self.send(&format!("G10 L2 P1 X{} Y{}", num(at.x), num(at.y)));
    }

    pub fn goto_zero(&mut self) {
        self.send("G90 G0 X0 Y0");
    }

    /// Reads the machine settings again ($$).
    pub fn read_settings(&mut self) {
        self.send("$$");
    }

    pub fn read_pins(&mut self) {
        if self.send("$PINS") {
            self.pins.clear();
        }
    }

    /// Writes a setting, e.g. (100, "271.186"). grblHAL saves the value to flash at once.
    pub fn write_setting(&mut self, n: u32, value: &str) -> bool {
        let v = value.trim().replace(',', ".");
        if v.is_empty() || v.contains(char::is_whitespace) {
            return false;
        }
        // The head card setting changes the fitted parts ($I)
        self.send(&format!("${n}={v}")) && self.send("$$") && (n != 450 || self.send("$I"))
    }

    /// Feed rate override: +1 raises by 10%, -1 lowers by 10%, 0 resets.
    pub fn feed_override(&mut self, dir: i32) {
        self.realtime(match dir {
            d if d > 0 => rt::FEED_OV_PLUS_10,
            d if d < 0 => rt::FEED_OV_MINUS_10,
            _ => rt::FEED_OV_RESET,
        });
    }

    /// Puts the Pico in UF2 update mode (grblHAL `$UF2`): the board shows up on USB as an RP2350 drive.
    pub fn enter_bootloader(&mut self) -> Result<(), String> {
        self.free()?;
        if !matches!(self.state(), Some(State::Idle | State::Alarm)) {
            return Err(t!("Update mode is only possible while the machine is idle").into());
        }
        if self.role().is_some() {
            return Err(t!("Firmware is only loaded over the USB cable").into());
        }
        self.send("$UF2");
        Ok(())
    }

    /// Called every frame. `now` in seconds (any clock that goes up).
    pub fn poll(&mut self, now: f64) {
        self.now = now;
        self.track.clear();
        self.transport.tick(now);
        if now - self.last_poll > 1.0 {
            if self.last_poll.is_finite() {
                log::warn!(target: "app", "nobody looked at the board for {:.1} s", now - self.last_poll);
            }
            self.last_rx = Some(now); // the interface had been paused (e.g. a phone in the background): the board does not answer unless asked
        }
        self.last_poll = now;
        if self.hold_jog.is_some() && now - self.last_hold_call > JOG_LEAD {
            self.jog_release(); // if a frame was missed while the button was released, the motion must not stay on
        }

        let mut buf = [0u8; 1024];
        loop {
            match self.transport.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if self.silent_for() > SILENT_WARN {
                        log::warn!(target: "board", "it speaks again after {:.1} s of silence", self.silent_for());
                    }
                    self.last_rx = Some(now);
                    self.rx.extend_from_slice(&buf[..n])
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.lost(&e);
                    break;
                }
            }
        }
        // If the network card talks, only the Pico is silent: keep the connection, STOP goes over the network card's reset line
        let silent = self.transport.net_silent().filter(|_| self.status.is_some()).unwrap_or(self.silent_for());
        if self.link_error.is_none() && !self.uploading() && silent > SILENT_LOST {
            log::error!(target: "board", "no answer for {silent:.1} s, the connection counts as lost");
            self.link_error = Some(if self.status.is_some() { t!("The board does not answer").into() } else { t!("This device did not answer, STS17 firmware may not be installed").into() });
        }
        if self.link_error.is_some() {
            // The machine finishes what is in the buffer and stops; the remaining lines were not sent. It can be resumed where it stopped.
            self.abort_job(t!("Connection lost").into());
            self.hold_jog = None;
            self.manual.clear();
            self.abort_upload(t!("Connection lost"));
            return;
        }
        if self.in_control() != self.had_control {
            self.had_control = !self.had_control;
            self.control_changed();
        }
        if self.upload.as_ref().is_some_and(|u| u.raw()) {
            self.upload_step(now);
            return;
        }
        while let Some(i) = self.rx.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.rx.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line).trim().to_string();
            if !line.is_empty() {
                self.handle(&line);
            }
        }

        if !self.had_control {
            // A watcher: the status comes from the network card by itself, nothing is sent to the machine
            self.manual.clear();
            return;
        }

        if now - self.last_status_req >= self.status_interval {
            self.last_status_req = now;
            self.realtime(rt::STATUS);
        }
        if !self.probed && self.status.is_some() && self.free().is_ok() {
            self.probed = true;
            self.manual.push_front("$$".into());
            self.manual.push_front("$I".into());
        }
        // If the card could not be mounted do not send packets
        if self.upload.as_ref().is_some_and(|u| u.stage == UploadStage::Mount)
            && let Some(e) = self.sd_error.clone()
        {
            self.abort_upload(&e);
        }
        // the answer to $FM arrived: go on to the packets
        if self.upload.as_ref().is_some_and(|u| u.stage == UploadStage::Mount) && self.manual.is_empty() && self.inflight.is_empty() {
            if let Some(u) = self.upload.as_mut() {
                u.stage = UploadStage::Packets;
            }
            self.rx.clear();
            self.set_raw(true);
            self.send_packet(now);
            return;
        }
        self.pump();
        self.check_done();
    }
}
