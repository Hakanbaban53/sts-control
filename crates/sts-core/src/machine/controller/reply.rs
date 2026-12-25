//! What the board says, line by line.

use super::job::{InFlight, Sent};
use super::{Controller, Dir, JobState, SdFile, SdJob, Track};
use crate::grbl::{self, Reply, State, Status, rt};
use crate::t;
use sts_gate::torch::{Report, Torch};

/// Parts fitted to the machine (`[STS17:HEAD:0|SENSOR:0|NET:0|ESTOP:10]`). A missing part is not an error:
/// the board works alone too, the interface only shows what is missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// The second board that handles the torch and the height. Without it the main board drives the torch directly.
    pub head: bool,
    /// Area sensor. Without it the machine does not notice someone entering the area.
    pub sensor: bool,
    /// Network card for remote control.
    pub net: bool,
    /// GP number of the emergency stop input (where to put the bridge when testing on a desk).
    pub estop_pin: Option<u8>,
    /// Version of the update package on the main board. `None`: the board cannot be updated with a package.
    pub package: Option<String>,
    /// Version running on the head card; none if it is not fitted or does not talk.
    pub head_package: Option<String>,
}

/// What of a status report is worth a line in the log file as soon as it changes.
#[derive(PartialEq)]
pub(super) struct Seen {
    state: State,
    torch: bool,
    pins: String,
    head: Option<(i32, u8)>,
}

/// Status reports with the machine at rest after which the next cut is another job (about 3 seconds).
const RESTED: u64 = 30;

impl Parts {
    pub fn parse(info: &str) -> Option<Parts> {
        let mut p = Parts::default();
        for part in info.strip_prefix("STS17:")?.split('|') {
            let (k, v) = part.split_once(':')?;
            match k {
                "HEAD" => p.head = v == "1",
                "SENSOR" => p.sensor = v == "1",
                "NET" => p.net = v == "1",
                "ESTOP" => p.estop_pin = v.parse().ok(),
                "PKT" => p.package = Some(v.into()),
                "HPKT" => p.head_package = (v != "-").then(|| v.into()),
                _ => {} // fields added by newer firmware must not break an older app
            }
        }
        Some(p)
    }
}

impl Controller {
    pub(super) fn handle(&mut self, line: &str) {
        let Some(line) = self.without_file(line) else { return };
        if line != "ok" && !line.starts_with('<') {
            log::debug!(target: "board", "< {line}");
        }
        match grbl::parse_line(line) {
            Reply::Ok => self.accepted(),
            // Said once at start-up, before the greeting: not an answer to a line of ours
            Reply::Error(code @ 7) if self.inflight.is_empty() || self.firmware.is_none() => {
                self.defaults_loaded = true;
                self.push_log(Dir::Received, format!("error:{code} ({})", grbl::error_text(code)));
            }
            Reply::Error(code) => self.refused(code),
            Reply::Alarm(code) => {
                self.alarm = Some(code);
                self.push_log(Dir::Received, format!("ALARM:{code} ({})", grbl::alarm_text(code)));
                if let Some(j) = self.sd_job.as_mut() {
                    j.stop(); // otherwise the unlock command would not be sent because "an SD job is running"
                }
                self.abort_job(t!("Alarm {}: {}", code, grbl::alarm_text(code)));
            }
            Reply::Status(s) => {
                self.report(s);
                self.log_report(line);
            }
            Reply::Welcome(w) => self.restarted(w),
            Reply::Info(i) => self.info(&i),
            Reply::Setting(k, v) => {
                self.settings.insert(k, v);
            }
            Reply::Other(o) => self.push_log(Dir::Received, o),
        }
    }

    /// While a file on the card is read, takes its content out of what arrives; what is left is an answer of the board.
    fn without_file<'a>(&mut self, line: &'a str) -> Option<&'a str> {
        let Some((_, text)) = self.sd_dump.as_mut() else { return Some(line) };
        // File content arrives raw until "ok"; if the last line has no line end, "ok" sticks to it.
        // Status reports, errors and alarms that come in between do not end up in the file.
        if line == "ok" || line.starts_with(['<', '[']) || line.starts_with("error:") || line.starts_with("ALARM:") || line.starts_with("Grbl") {
            return Some(line);
        }
        let end = line.strip_suffix("ok");
        text.push_str(end.unwrap_or(line));
        text.push('\n');
        end.map(|_| "ok")
    }

    /// Reports come ten times a second. One goes to the log file when something but the position changed, and otherwise once a second
    /// while the machine moves and once a minute while it stands.
    fn log_report(&mut self, line: &str) {
        let Some(s) = &self.status else { return };
        let seen = Seen { state: s.state.clone(), torch: s.torch, pins: s.pins.clone(), head: s.head.map(|h| (h.state, h.fault)) };
        let every = if matches!(s.state, State::Run | State::Jog | State::Home) { 1.0 } else { 60.0 };
        if self.reported.as_ref().is_some_and(|(last, at)| *last == seen && self.now - at < every) {
            return;
        }
        let job = self.job.as_ref().filter(|j| j.state == JobState::Running).map_or_else(String::new, |j| format!(" the board took {} of {} lines", j.acked, j.lines.len()));
        log::debug!(target: "board", "< {line} torch {}{job}", if s.torch { "on" } else { "off" });
        self.reported = Some((seen, self.now));
    }

    /// "ok": the oldest line that was sent is done.
    fn accepted(&mut self) {
        if let Some(d) = self.sd_dump.take_if(|_| self.inflight.len() <= 1) {
            self.sd_text = Some(d);
        }
        if self.inflight.front().is_some_and(|f| f.sent == Sent::SdList)
            && let Some(mut files) = self.sd_collect.take()
        {
            files.retain(|f| f.name() != crate::ymodem::JOB_FILE);
            self.sd_files = Some(files);
        }
        if let Some(InFlight { sent: Sent::Job(i), .. }) = self.inflight.pop_front()
            && let Some(job) = self.job.as_mut()
        {
            job.acked = job.acked.max(i + 1);
        }
    }

    /// "error:n"
    fn refused(&mut self, code: u32) {
        let sent = self.inflight.pop_front().map(|f| f.sent);
        let text = grbl::error_text(code);
        match sent {
            Some(Sent::Sd | Sent::SdList) => {
                self.sd_collect = None;
                self.sd_dump = None;
                self.sd_error = Some(text.into());
                if (60..=66).contains(&code) {
                    self.sd_files = None; // no card in
                }
            }
            Some(Sent::SdRun) => {
                self.sd_job = None;
                self.sd_error = Some(text.into());
            }
            // No line is waiting: the error is from a line the board read from the SD card. grblHAL drops the job there.
            None => {
                if let Some(j) = self.sd_job.as_mut().filter(|j| !j.done) {
                    j.stop();
                    self.sd_error = Some(t!("Line in the file rejected by the board: {}", text));
                }
            }
            _ => {}
        }
        if !matches!(sent, Some(Sent::Job(_))) {
            if !matches!(sent, Some(Sent::Sd | Sent::SdList)) {
                self.error_count += 1; // a job's error is shown on the job card, an SD card's on the SD tab
            }
            if !matches!(sent, None | Some(Sent::Blank)) {
                // After an error grblHAL refuses the G-code that follows with the same error; an empty line clears it.
                // Otherwise, after one mistyped command not even "Go to zero" would work.
                self.manual.push_front(String::new());
            }
        }
        self.last_error = Some((text.into(), code));
        self.push_log(Dir::Received, format!("error:{code} ({text})"));
        if let Some(Sent::Job(i)) = sent
            && let Some(job) = self.job.as_mut()
            && job.state == JobState::Running
        {
            job.acked = job.acked.max(i + 1);
            job.errors.push((i, code));
            job.state = JobState::Stopped(t!("Error {1} in line {0}: {2}", i + 1, code, text));
            job.finished = Some(self.now);
            // In plasma cutting it is dangerous to go on after a faulty line: hold the machine.
            self.realtime(rt::FEED_HOLD);
            // Reset once it has stopped: queued motion and M3 are deleted, the position is kept, and "Resume" cannot carry on
            // a half job by mistake. A reset during motion would lose the position (ALARM:3).
            self.reset_when_stopped = Some(self.status_count);
        }
    }

    /// A status report.
    fn report(&mut self, mut s: Status) {
        if self.settings.get(&13).is_some_and(|v| v.trim() == "1") {
            s.inches_to_mm();
        }
        if s.wco.is_some() {
            self.wco = s.wco;
        } else {
            s.wco = self.wco;
        }
        if s.feed_ov.is_some() {
            self.feed_ov = s.feed_ov;
        } else {
            s.feed_ov = self.feed_ov;
        }
        if let Some((_, rx_free)) = s.buffer
            && self.inflight.is_empty()
            && rx_free > 0
        {
            // The free space grblHAL reports when idle is the whole buffer; leave some margin.
            self.rx_capacity = (rx_free as usize).saturating_sub(8).max(64);
        }
        if let (Some(prev), Some(job)) = (self.status.as_ref(), self.job.as_mut())
            && job.state == JobState::Running
        {
            let d = (s.mpos[0] - prev.mpos[0]).hypot(s.mpos[1] - prev.mpos[1]);
            job.travelled_mm += d;
        }
        if let (Some(prev), Some(j)) = (self.status.as_ref(), self.sd_job.as_mut().filter(|j| !j.done)) {
            j.travelled_mm += (s.mpos[0] - prev.mpos[0]).hypot(s.mpos[1] - prev.mpos[1]);
        }
        s.torch = self.torch.report(Report { alarm: s.state == State::Alarm, held: s.state == State::Hold(0), output: s.output, power: s.power });
        if let Some(h) = &s.head {
            s.torch = h.torch();
        }
        let new_job = self.follow_sd(&s) || self.other_job(&s);
        // Without the job zero the place on the sheet is not known yet; a board that never says it has none
        if s.wco.is_some() || self.status_count > RESTED {
            self.track.push(Track { pos: s.wpos(), torch: s.torch, feed: s.feed, new_job });
        }
        if s.state == State::Alarm && self.job_running() {
            self.abort_job(t!("The machine went into alarm").into());
        }
        let locked = |s: &Status| s.state == State::Alarm || s.estop();
        if !locked(&s) && self.status.as_ref().is_some_and(locked) {
            self.alarm = None; // unlocked, here or on another device
        } else if locked(&s) && self.alarm.is_none_or(|a| a == 0) {
            self.alarm = Some(if s.estop() { 10 } else { s.alarm.unwrap_or(0) }); // locked before we connected
        }
        let stopped = matches!(s.state, State::Hold(0) | State::Idle);
        if let Some(r) = self.recorder.as_mut() {
            r.status(self.now, &s);
        }
        self.status = Some(s);
        self.status_count += 1;
        if stopped && self.reset_when_stopped.is_some_and(|at| self.status_count > at + 1) {
            self.reset_when_stopped = None;
            self.manual.clear();
            self.realtime(rt::RESET);
        }
    }

    /// Another device began a job sent line by line. Nobody tells a watcher, but between two jobs the machine stands for a while.
    fn other_job(&mut self, s: &Status) -> bool {
        self.idle = if s.state == State::Idle && !s.torch { self.idle + 1 } else { 0 };
        self.rested = s.sd.is_none() && (self.rested || self.idle >= RESTED);
        s.torch && std::mem::take(&mut self.rested) && !self.in_control()
    }

    /// What a status report says of the job on the SD card. `true`: another device has begun a new one.
    fn follow_sd(&mut self, s: &Status) -> bool {
        let count = self.status_count;
        let mut new = false;
        if let Some((pct, name)) = &s.sd {
            // A new job: found cutting from the SD card when we connected, or started by another device. A late report of a finished job does not count.
            if self.sd_job.as_ref().is_none_or(|j| j.ended_at.is_some_and(|at| count > at + 5)) {
                let ended = self.sd_job.replace(SdJob::new(name, count, false)).is_some();
                // Found after connecting again: it is the same one if it has got further
                new = ended || self.sd_before.take().is_none_or(|(n, p)| n != *name || *pct < p);
            }
            if let Some(j) = self.sd_job.as_mut().filter(|j| !j.done) {
                j.percent = *pct;
                j.seen_running = true;
                j.name = name.clone();
            }
        } else if let Some(j) = self.sd_job.as_mut()
            && !j.done
            && (j.seen_running || count > j.asked_at + 30)
            && s.state == State::Idle
        {
            j.done = true;
            j.percent = 100.0;
        }
        if let Some(j) = self.sd_job.as_mut().filter(|j| j.done) {
            j.ended_at.get_or_insert(count);
        }
        new
    }

    /// The greeting: the board has just started.
    fn restarted(&mut self, w: String) {
        if std::mem::take(&mut self.unlock_after_reset) {
            self.manual.push_front("$X".into());
        }
        self.firmware = Some(w.clone());
        if self.settings.is_empty() || self.parts.is_none() {
            self.probed = false; // the board restarted before the settings request was answered
        }
        self.inflight.clear();
        self.reset_when_stopped = None;
        self.sd_dump = None;
        if let Some(j) = self.sd_job.as_mut() {
            j.stop();
        }
        if let Some(s) = self.status.as_mut() {
            s.torch = false;
        }
        self.torch = Torch::default();
        self.push_log(Dir::Received, w);
        self.abort_job(t!("The machine restarted").into());
    }

    /// A line in square brackets.
    fn info(&mut self, i: &str) {
        if let Some(f) = SdFile::parse(i) {
            self.sd_collect.get_or_insert_with(Vec::new).push(f);
            return;
        }
        if let Some(b) = i.strip_prefix("BOARD:") {
            self.board = Some(b.into());
        } else if let Some(d) = i.strip_prefix("DRIVER:") {
            self.board.get_or_insert_with(|| d.into());
        } else if let Some(v) = i.strip_prefix("VER:") {
            // Over the network its greeting was before we came
            let v = v.split('.').take(2).collect::<Vec<_>>().join(".");
            self.firmware.get_or_insert_with(|| format!("GrblHAL {v}"));
        }
        if let Some((gp, job)) = i.strip_prefix("PIN:").and_then(|p| p.split_once(','))
            && let Ok(gp) = gp.parse()
        {
            // grblHAL gives the enable pins of both X motors the same name; the first one's comes first
            let job = if job == "X enable" && self.pins.iter().any(|p| p.1 == job) { "X2 enable" } else { job };
            self.pins.push((gp, job.into()));
        }
        if let Some(p) = Parts::parse(i) {
            self.parts = Some(p);
        }
        if let Some((_, n)) = i.split_once("STS17: head fault ") {
            self.head_fault = n.trim().parse().ok();
        }
        self.was_frozen |= i.contains("STS17: card was frozen");
        if i.starts_with("PLUGIN:FS stream") || i.starts_with("PLUGIN:SDCARD") {
            self.sd_capable = true;
        }
        self.push_log(Dir::Received, format!("[{i}]"));
    }
}
