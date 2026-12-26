//! Virtual machine: a small simulation that talks like grblHAL. For trying the interface without a board (and in a browser).
//! Spreads motion over time at real speeds; no acceleration. Tests of the real firmware are under sim/,
//! with the real grblHAL running on rp2040js.

use crate::controller::{Transport, sd_path};
use crate::demo_update::Slots;
use crate::program::{P, arc_at, arc_length};
use crate::t;
use num_traits::ToPrimitive;
use std::collections::VecDeque;
use std::io;

const GREETING: &str = "GrblHAL 1.1f ['$' or '$HELP' for help] (virtual machine)";
const QUEUE: usize = 16;
const RAPID: f64 = crate::estimate::MAX_RATE;

#[derive(Clone, Debug)]
enum Step {
    Line { to: P, feed: f64 },
    Arc { to: P, center: P, cw: bool, feed: f64 },
    Torch(bool),
    Dwell(f64),
    SetWco(P),
}

/// The real board's answer to `$PINS` (my_machine_map.h).
const PINS: &[&str] = &[
    "11,Feed hold",
    "15,Cycle start",
    "10,Emergency stop",
    "7,X limit min",
    "6,Y limit min",
    "1,X step",
    "18,X2 step",
    "5,Y step",
    "0,X dir",
    "16,X2 dir",
    "4,Y dir",
    "2,X enable",
    "3,X enable",
    "8,Y enable",
    "17,Spindle on",
];

#[derive(Clone, Copy, PartialEq)]
enum St {
    Idle,
    Run,
    Hold,
    Alarm,
}

pub struct Demo {
    out: VecDeque<u8>,
    line: String,
    pending: VecDeque<String>,
    queue: VecDeque<Step>,
    pos: P,
    wco: P,
    torch: bool,
    state: St,
    alarm: u32,
    feed: f64,
    absolute: bool,
    // active step
    cur: Option<(Step, P, f64)>, // (step, start, time spent)
    last: Option<f64>,
    jog: bool,
    estop: bool,
    /// The emergency stop came and there has been no reset yet: `$X` is not accepted.
    estop_latched: bool,
    settings: std::collections::BTreeMap<u32, String>,
    feed_ov: u32,
    /// Whether the torch was burning before the hold (the STS17 firmware turns the torch off on hold).
    held_torch: bool,
    /// The next report says everything, as grblHAL does when an output is switched or job zero moved. In between it leaves out what has not
    /// changed. Putting the torch out on hold goes unsaid.
    tell: bool,
    reports: u32,
    /// Virtual SD card: file name → content.
    pub files: std::collections::BTreeMap<String, Vec<u8>>,
    /// Job being cut from the SD card: (file, lines left, total lines).
    sd: Option<(String, VecDeque<String>, usize)>,
    /// YMODEM receiver: bytes of the incoming packet and the open file (name, size, content).
    ym_packet: Option<Vec<u8>>,
    ym_file: Option<(String, usize, Vec<u8>)>,
    quiet: bool,
    /// Last error: grblHAL refuses G-code with the same error until an empty line arrives.
    gcode_error: Option<u32>,
    pub slots: Slots,
}

impl Default for Demo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo {
    pub fn new() -> Self {
        let mut d = Self {
            out: VecDeque::new(),
            line: String::new(),
            pending: VecDeque::new(),
            queue: VecDeque::new(),
            pos: P::default(),
            wco: P::default(),
            torch: false,
            state: St::Idle,
            alarm: 0,
            feed: 1000.0,
            absolute: true,
            cur: None,
            last: None,
            jog: false,
            estop: false,
            estop_latched: false,
            settings: [
                (0, "5.0"),
                (1, "255"),
                (3, "2"),
                (4, "7"),
                (8, "1"),
                (14, "6"),
                (21, "0"),
                (22, "0"),
                (100, "271.186"),
                (101, "263.158"),
                (110, "4400.000"),
                (111, "4500.000"),
                (120, "1000.000"),
                (121, "1000.000"),
                (130, "1500.000"),
                (131, "1500.000"),
            ]
            .into_iter()
            .map(|(k, v)| (k, v.to_string()))
            .collect(),
            feed_ov: 100,
            held_torch: false,
            tell: true,
            reports: 0,
            // Two sample files on the virtual card (a real card starts empty)
            files: [
                ("/SQUARE100.NC", "G21 G90\nG0 X0 Y0\nM3 S1\nG4 P0.5\nG1 X100 F1500\nG1 Y100\nG1 X0\nG1 Y0\nM5\nM30\n"),
                ("/CIRCLE50.NC", "G21 G90\nG0 X75 Y50\nM3 S1\nG4 P0.5\nG2 X75 Y50 I-25 J0 F1200\nM5\nM30\n"),
            ]
            .into_iter()
            .map(|(n, d)| (n.to_string(), d.as_bytes().to_vec()))
            .collect(),
            sd: None,
            ym_packet: None,
            ym_file: None,
            quiet: false,
            gcode_error: None,
            slots: Slots::default(),
        };
        d.say(GREETING);
        d
    }

    /// As if the power went off and on: motion and torch are cut and the board starts afresh.
    fn reboot(&mut self) {
        self.halt();
        self.out.clear();
        self.line.clear();
        self.pending.clear();
        self.state = St::Idle;
        if !self.slots.mute() {
            self.say(GREETING);
        }
    }

    /// Imitates the hardware emergency stop button.
    pub fn set_estop(&mut self, pressed: bool) {
        self.estop = pressed;
        if pressed {
            self.estop_latched = true;
            self.halt();
            self.state = St::Alarm;
            self.alarm = 10;
            self.say("ALARM:10");
        }
    }

    fn say(&mut self, s: &str) {
        if self.quiet && s == "ok" {
            return;
        }
        self.out.extend(s.bytes());
        self.out.extend(b"\r\n");
    }

    fn halt(&mut self) {
        self.sd = None;
        self.queue.clear();
        self.pending.clear();
        self.cur = None;
        self.torch = false;
        self.tell = true;
    }

    fn status(&mut self) {
        let st = match self.state {
            St::Idle => "Idle",
            St::Run if self.jog => "Jog",
            St::Run => "Run",
            St::Hold => "Hold:0",
            St::Alarm => "Alarm",
        };
        let all = std::mem::take(&mut self.tell);
        let st = if all && self.state == St::Alarm && self.alarm > 0 { &format!("{st}:{}", self.alarm) } else { st };
        let feed = if self.state == St::Run { self.cur.as_ref().map_or(0.0, |(s, ..)| self.scaled(step_feed(s))) } else { 0.0 };
        self.reports += 1;
        let seldom = if all || self.reports.is_multiple_of(20) {
            format!("|WCO:{:.3},{:.3},0.000|Ov:{},100,100|A:{}", self.wco.x, self.wco.y, self.feed_ov, if self.torch { "S" } else { "" })
        } else {
            String::new()
        };
        let s = format!("<{st}|MPos:{:.3},{:.3},0.000|Bf:{},{}|F:{feed:.0}|Pn:{}{seldom}>", self.pos.x, self.pos.y, QUEUE - self.queue.len(), 1023, if self.estop { "E" } else { "" },);
        let s = match &self.sd {
            Some((name, rest, total)) => {
                let pct = 100.0 * (total - rest.len()) as f64 / (*total).max(1) as f64;
                format!("{}|SD:{pct:.1},{name}>", s.trim_end_matches('>'))
            }
            None => s,
        };
        self.say(&s);
    }

    fn command(&mut self, line: &str) {
        let l = line.trim().to_ascii_uppercase();
        if l.is_empty() {
            self.gcode_error = None;
            return self.say("ok");
        }
        if let Some(arg) = l.strip_prefix("$STSU=") {
            return self.update(arg);
        }
        let answer = match l.strip_prefix('$') {
            Some(c) if !c.starts_with("J=") => self.dollar(c),
            _ => None,
        };
        match answer.unwrap_or_else(|| self.gcode(&l)) {
            Ok(()) => self.say("ok"),
            Err(e) => self.say(&format!("error:{e}")),
        }
    }

    /// Commands with a `$`, without it. `None`: not one of them.
    fn dollar(&mut self, c: &str) -> Option<Result<(), u32>> {
        let idle = self.state == St::Idle;
        Some(match c {
            "X" if self.estop || self.estop_latched => Err(79),
            "X" => {
                if self.state == St::Alarm {
                    self.state = St::Idle;
                    self.say("[MSG:Caution: Unlocked]");
                }
                Ok(())
            }
            "FM" => Ok(()),
            "F" => {
                let list: Vec<String> = self.files.iter().map(|(n, d)| format!("[FILE:{n}|SIZE:{}]", d.len())).collect();
                list.iter().for_each(|f| self.say(f));
                Ok(())
            }
            "UF2" => {
                self.say("[MSG:The virtual machine has no update mode]");
                Ok(())
            }
            "I" => {
                self.say("[VER:1.1f.virtual:]");
                self.say("[BOARD:Virtual STS17]");
                self.say("[PLUGIN:STS17 torch-off-on-hold v1.1]");
                self.say(&format!("[STS17:HEAD:0|SENSOR:0|NET:0|ESTOP:10|PKT:{}]", self.slots.version));
                self.say("[PLUGIN:FS stream v1.17]");
                Ok(())
            }
            "PINS" => {
                PINS.iter().for_each(|p| self.say(&format!("[PIN:{p}]")));
                Ok(())
            }
            "$" => {
                let lines: Vec<String> = self.settings.iter().map(|(k, v)| format!("${k}={v}")).collect();
                lines.iter().for_each(|s| self.say(s));
                Ok(())
            }
            _ if c.starts_with("F<=") => self.files.get(&sd_path(&c[3..])).cloned().map(|d| self.out.extend(d)).ok_or(61), // like the real board: raw content, then "ok"
            _ => {
                let (k, v) = c.split_once('=')?;
                match k {
                    "FD" if !idle => Err(8),
                    "FD" => self.files.remove(&sd_path(v)).map(|_| ()).ok_or(61),
                    "F" => match self.files.get(&sd_path(v)) {
                        Some(_) if !idle => Err(8),
                        Some(d) => {
                            let lines: VecDeque<String> = String::from_utf8_lossy(d).lines().map(str::to_string).collect();
                            let n = lines.len();
                            self.sd = Some((sd_path(v), lines, n));
                            Ok(())
                        }
                        None => Err(62),
                    },
                    _ => {
                        let k = k.parse::<u32>().ok()?;
                        v.parse::<f64>().map(|_| self.settings.insert(k, v.to_string())).map(|_| ()).map_err(|_| 2) // bad number format
                    }
                }
            }
        })
    }

    /// Commands of the update with two slots.
    fn update(&mut self, arg: &str) {
        let idle = self.state == St::Idle && self.queue.is_empty() && !self.torch;
        match self.slots.command(arg, idle, self.last.unwrap_or(0.0)) {
            Ok(_) if arg == "R" => self.reboot(),
            Ok(line) => {
                if !line.is_empty() {
                    self.say(line);
                }
                self.say("ok");
            }
            Err(why) => {
                self.say(&format!("[STSU:{why}]"));
                self.say("error:95");
            }
        }
    }

    /// G-code and jogging. The error, if there is one, is the board's number for it.
    fn gcode(&mut self, l: &str) -> Result<(), u32> {
        if self.state == St::Alarm {
            return Err(9);
        }
        let jog = l.starts_with("$J=");
        if let Some(e) = self.gcode_error.filter(|_| !jog) {
            return Err(e);
        }
        if l.starts_with('$') && !jog {
            return Ok(()); // a command that is not imitated
        }
        let Ok(words) = crate::gcode::words(l.trim_start_matches("$J=")) else { return self.refuse(2) }; // bad number format
        let get = |k: char| words.iter().find(|w| w.0 == k).map(|w| w.1);
        let gs: Vec<i64> = words.iter().filter(|w| w.0 == 'G').filter_map(|w| (w.1 * 10.0).round().to_i64()).collect();
        let absolute = !gs.contains(&910) && (gs.contains(&900) || self.absolute);
        if !jog {
            self.absolute = absolute;
        }
        self.feed = get('F').unwrap_or(self.feed);
        // A refused line does nothing at all, so its steps are queued at the end
        let mut steps = Vec::new();
        for m in words.iter().filter(|w| w.0 == 'M').filter_map(|w| w.1.round().to_i64()) {
            match m {
                3 | 4 => steps.push(Step::Torch(true)),
                5 | 30 | 2 => steps.push(Step::Torch(false)),
                _ => {}
            }
        }
        let from = self.planned_end();
        if gs.contains(&40) {
            steps.push(Step::Dwell(get('P').unwrap_or(0.0)));
        } else if gs.contains(&100) {
            // G10 L20 P1 X0 Y0: the current position becomes job zero. G10 L2 P1 X60 Y40: job zero is at this place of the machine
            let place = get('L').is_some_and(|l| l < 20.0);
            let x = get('X').map_or(self.wco.x, |v| if place { v } else { from.x - v });
            let y = get('Y').map_or(self.wco.y, |v| if place { v } else { from.y - v });
            steps.push(Step::SetWco(P::new(x, y)));
        } else if get('X').is_some() || get('Y').is_some() {
            let zero = if absolute { self.wco } else { from };
            let to = P::new(get('X').map_or(from.x, |v| zero.x + v), get('Y').map_or(from.y, |v| zero.y + v));
            let motion = gs.iter().copied().find(|g| [0, 10, 20, 30].contains(g)).unwrap_or(10);
            let feed = if motion == 0 { RAPID } else { self.feed };
            if matches!(motion, 20 | 30) {
                let center = from + P::new(get('I').unwrap_or(0.0), get('J').unwrap_or(0.0));
                if !crate::program::arc_ok(from, to, center) {
                    return self.refuse(33); // like the real board
                }
                steps.push(Step::Arc { to, center, cw: motion == 20, feed });
            } else {
                steps.push(Step::Line { to, feed });
            }
            self.jog = jog;
        }
        self.queue.extend(steps);
        if self.state == St::Idle && !self.queue.is_empty() {
            self.state = St::Run;
        }
        Ok(())
    }

    fn refuse(&mut self, e: u32) -> Result<(), u32> {
        self.gcode_error = Some(e);
        Err(e)
    }

    /// The override applies to cutting speed; rapids (RAPID) are not affected.
    fn scaled(&self, feed: f64) -> f64 {
        if feed >= RAPID { feed } else { feed * self.feed_ov as f64 / 100.0 }
    }

    fn planned_end(&self) -> P {
        let mut p = self.cur.as_ref().map(|(s, ..)| step_end(s).unwrap_or(self.pos)).unwrap_or(self.pos);
        for s in &self.queue {
            if let Some(e) = step_end(s) {
                p = e;
            }
        }
        p
    }

    fn advance(&mut self, mut dt: f64) {
        while dt > 0.0 && self.state == St::Run {
            if self.cur.is_none() {
                match self.queue.pop_front() {
                    Some(s) => self.cur = Some((s, self.pos, 0.0)),
                    None => {
                        self.state = St::Idle;
                        self.jog = false;
                        return;
                    }
                }
            }
            let (step, start, t) = self.cur.clone().unwrap();
            let dur = match &step {
                Step::Line { to, feed } => start.dist(*to) / (self.scaled(*feed) / 60.0),
                Step::Arc { to, center, cw, feed } => arc_length(start, *to, *center, *cw) / (self.scaled(*feed) / 60.0),
                Step::Dwell(s) => *s,
                Step::Torch(on) => {
                    self.torch = *on;
                    self.tell = true;
                    0.0
                }
                Step::SetWco(w) => {
                    self.wco = *w;
                    self.tell = true;
                    0.0
                }
            };
            let t2 = t + dt;
            if t2 >= dur {
                dt = t2 - dur;
                if let Some(e) = step_end(&step) {
                    self.pos = e;
                }
                self.cur = None;
            } else {
                let f = t2 / dur;
                self.pos = match &step {
                    Step::Line { to, .. } => start.lerp(*to, f),
                    Step::Arc { to, center, cw, .. } => arc_at(start, *to, *center, *cw, f),
                    _ => self.pos,
                };
                self.cur = Some((step, start, t2));
                dt = 0.0;
            }
        }
    }

    fn pump_pending(&mut self) {
        while self.queue.len() < QUEUE {
            match self.pending.pop_front() {
                Some(l) => self.command(&l),
                None => break,
            }
        }
    }
}

fn step_end(s: &Step) -> Option<P> {
    match s {
        Step::Line { to, .. } | Step::Arc { to, .. } => Some(*to),
        _ => None,
    }
}

fn step_feed(s: &Step) -> f64 {
    match s {
        Step::Line { feed, .. } | Step::Arc { feed, .. } => *feed,
        _ => 0.0,
    }
}

impl Demo {
    /// YMODEM receiver (as in grblHAL sdcard/ymodem.c). true: the byte was swallowed.
    fn ymodem_byte(&mut self, b: u8) -> bool {
        use crate::ymodem::{ACK, EOT, NAK, SOH, STX, crc16};
        if let Some(pk) = self.ym_packet.as_mut() {
            pk.push(b);
            let size = if pk[0] == SOH { 128 } else { 1024 };
            if pk.len() < size + 5 {
                return true;
            }
            let pk = self.ym_packet.take().unwrap();
            let data = &pk[3..3 + size];
            let crc = u16::from_be_bytes([pk[3 + size], pk[4 + size]]);
            if crc16(data) != crc || pk[1] != !pk[2] {
                self.out.push_back(NAK);
                return true;
            }
            match (&mut self.ym_file, pk[1]) {
                (None, 0) => {
                    let name_end = data.iter().position(|&c| c == 0).unwrap_or(0);
                    if name_end == 0 {
                        self.out.push_back(ACK); // empty header: the batch transfer is over
                    } else {
                        let name = String::from_utf8_lossy(&data[..name_end]).to_string();
                        let rest = &data[name_end + 1..];
                        let size_end = rest.iter().position(|&c| c == 0).unwrap_or(0);
                        let len = String::from_utf8_lossy(&rest[..size_end]).parse().unwrap_or(0);
                        let key = sd_path(&name);
                        self.ym_file = Some((key, len, Vec::new()));
                        self.out.extend([ACK, b'C']);
                    }
                }
                (Some((_, len, buf)), _) => {
                    let take = (*len - buf.len().min(*len)).min(size);
                    buf.extend_from_slice(&data[..take]);
                    self.out.push_back(ACK);
                }
                _ => self.out.push_back(NAK),
            }
            return true;
        }
        if self.ym_file.is_some() && b == EOT {
            let (name, _, buf) = self.ym_file.take().unwrap();
            self.files.insert(name, buf);
            self.out.extend([ACK, b'C']);
            return true;
        }
        if (b == SOH || b == STX) && self.line.is_empty() && self.state == St::Idle {
            self.ym_packet = Some(vec![b]);
            return true;
        }
        false
    }

    fn pump_sd(&mut self) {
        let Some((_, rest, _)) = self.sd.as_mut() else { return };
        let mut lines = Vec::new();
        while self.queue.len() + lines.len() < QUEUE {
            match rest.pop_front() {
                Some(l) => lines.push(l),
                None => break,
            }
        }
        let finished = rest.is_empty();
        self.quiet = true;
        for l in lines {
            self.command(&l);
        }
        self.quiet = false;
        if self.gcode_error.take().is_some() {
            self.halt(); // like the real board: a faulty line ends an SD job
            self.state = St::Idle;
            return;
        }
        if finished && self.queue.is_empty() && self.cur.is_none() {
            self.sd = None;
            self.say("[MSG:Program End]");
        }
    }
}

impl Transport for Demo {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        if self.slots.mute() {
            return Ok(());
        }
        for &b in data {
            if self.ymodem_byte(b) {
                continue;
            }
            match b {
                b'?' => self.status(),
                0x87 => {
                    self.tell = true;
                    self.status();
                }
                b'!' => {
                    if self.state == St::Run {
                        if self.jog {
                            self.halt();
                            self.state = St::Idle;
                        } else {
                            self.state = St::Hold;
                            self.held_torch = self.torch;
                            self.torch = false;
                        }
                    }
                }
                b'~' => {
                    if self.state == St::Hold {
                        self.state = St::Run;
                        self.torch = self.held_torch;
                        self.tell = true;
                    }
                }
                0x90 => (self.feed_ov, self.tell) = (100, true),
                0x91 => (self.feed_ov, self.tell) = ((self.feed_ov + 10).min(200), true),
                0x92 => (self.feed_ov, self.tell) = (self.feed_ov.saturating_sub(10).max(10), true),
                0x85 => {
                    if self.jog {
                        self.halt();
                        self.state = St::Idle;
                        self.jog = false;
                    }
                }
                0x18 => {
                    // Reset on a held (stopped) machine does not lose the position and gives no alarm
                    let moving = self.state == St::Run && !self.jog;
                    self.halt();
                    self.line.clear();
                    self.gcode_error = None;
                    self.estop_latched = self.estop;
                    self.state = if moving || self.estop || self.state == St::Alarm { St::Alarm } else { St::Idle };
                    self.say(GREETING);
                    if moving {
                        self.say("ALARM:3");
                    }
                }
                b'\n' if self.sd.is_some() => {
                    // grblHAL: while cutting from the SD card a line from the stream stops the job
                    self.line.clear();
                    self.halt();
                    self.state = St::Idle;
                    self.say("[MSG:Job terminated due to connection change]");
                }
                b'\n' => {
                    let l = std::mem::take(&mut self.line);
                    self.pending.push_back(l);
                    self.pump_pending();
                }
                b'\r' => {}
                b => self.line.push(b as char),
            }
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.out.len());
        for (i, b) in self.out.drain(..n).enumerate() {
            buf[i] = b;
        }
        Ok(n)
    }

    fn tick(&mut self, now: f64) {
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.5));
        self.last = Some(now);
        if self.slots.tick(now) {
            self.reboot();
        }
        self.advance(dt);
        self.pump_pending();
        self.pump_sd();
    }

    fn name(&self) -> String {
        t!("Virtual machine").into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Controller, JobState};
    use crate::export::{ExportOptions, to_grbl};
    use crate::grbl::State;

    fn run(c: &mut Controller, t: &mut f64, secs: f64) {
        let end = *t + secs;
        while *t < end {
            *t += 0.01;
            c.poll(*t);
        }
    }

    /// A controller connected to the virtual machine, `secs` seconds later.
    fn start(d: Demo, secs: f64) -> (Controller, f64) {
        let (mut c, mut t) = (Controller::new(Box::new(d)), 0.0);
        run(&mut c, &mut t, secs);
        (c, t)
    }

    #[test]
    fn job_runs_to_completion_on_demo() {
        let p = crate::essi::parse("square", "39\n6000\n5\n+100+100\n6\n7\n+200+0\n+0+200\n-200+0\n+0-200\n8\n");
        let lines = to_grbl(&p, &ExportOptions { pierce_s: 0.1, ..Default::default() });
        let (mut c, mut t) = start(Demo::new(), 0.3);
        assert_eq!(c.state(), Some(&State::Idle));
        c.start_job("square", lines, 0.0).unwrap();
        run(&mut c, &mut t, 3.0);
        let job = c.job.as_ref().unwrap();
        assert_eq!(job.state, JobState::Done, "{:?}", c.log);
        let s = c.status.as_ref().unwrap();
        assert!((s.mpos[0] - 10.0).abs() < 1e-6 && (s.mpos[1] - 10.0).abs() < 1e-6);
        assert!(!s.torch);
        assert_eq!(c.settings.get(&100).map(String::as_str), Some("271.186"), "settings are read after connecting");
    }

    #[test]
    fn settings_write_and_feed_override() {
        let (mut c, mut t) = start(Demo::new(), 0.2);
        assert!(c.write_setting(110, "4000,5"));
        run(&mut c, &mut t, 0.2);
        assert_eq!(c.settings.get(&110).map(String::as_str), Some("4000.5"));
        assert!(c.typed(" $110=3000 "));
        run(&mut c, &mut t, 0.2);
        assert_eq!(c.settings.get(&110).map(String::as_str), Some("3000"), "a setting typed by hand is read back");
        c.feed_override(1);
        c.feed_override(1);
        run(&mut c, &mut t, 0.2);
        assert_eq!(c.status.as_ref().unwrap().feed_ov, Some(120));
        c.feed_override(0);
        run(&mut c, &mut t, 0.2);
        assert_eq!(c.status.as_ref().unwrap().feed_ov, Some(100));
    }

    #[test]
    fn stop_aborts_and_alarm_needs_unlock() {
        let (mut c, mut t) = start(Demo::new(), 0.2);
        c.start_job("long", vec!["M3 S1".into(), "G1 X500 F1000".into(), "M5".into()], 500.0).unwrap();
        run(&mut c, &mut t, 0.5);
        assert!(c.status.as_ref().unwrap().torch);
        c.stop();
        run(&mut c, &mut t, 0.3);
        assert!(matches!(c.job.as_ref().unwrap().state, JobState::Stopped(_)));
        assert_eq!(c.state(), Some(&State::Alarm));
        assert!(!c.status.as_ref().unwrap().torch);
        c.unlock();
        run(&mut c, &mut t, 0.2);
        assert_eq!(c.state(), Some(&State::Idle));
    }

    /// After an emergency stop the real firmware refuses `$X` until a reset (seen on the virtual Pico).
    #[test]
    fn unlock_works_after_the_estop_button_is_released() {
        let mut d = Demo::new();
        d.set_estop(true);
        let (mut c, mut t) = start(d, 0.3);
        c.unlock();
        run(&mut c, &mut t, 0.3);
        assert_eq!(c.state(), Some(&State::Alarm), "it does not unlock while the button is pressed");
        let mut d = Demo::new();
        d.set_estop(true);
        d.set_estop(false);
        let mut c = Controller::new(Box::new(d));
        run(&mut c, &mut t, 0.3);
        assert_eq!(c.state(), Some(&State::Alarm));
        c.unlock();
        run(&mut c, &mut t, 0.3);
        assert_eq!(c.state(), Some(&State::Idle));
        assert_eq!(c.error_count, 0);
    }

    #[test]
    fn hold_to_jog_stays_close_and_stops_on_release() {
        let (mut c, mut t) = start(Demo::new(), 0.3);
        let feed = 600.0; // 10 mm/sn
        let end = t + 1.0;
        while t < end {
            t += 0.01;
            c.jog_hold((1.0, 0.0), feed);
            c.poll(t);
        }
        assert!(c.jog_holding());
        let x = c.status.as_ref().unwrap().mpos[0];
        assert!((8.0..=11.0).contains(&x), "1 sn'de ~10 mm: {x}");
        c.jog_release();
        run(&mut c, &mut t, 1.0);
        let after = c.status.as_ref().unwrap().mpos[0];
        assert!(after - x < 10.0 * crate::controller::JOG_LEAD + 1.0 + 1e-9, "it should stop on release: {x} → {after}");
        assert!(matches!(c.state(), Some(State::Idle)));
        assert!(!c.jog_holding());
    }

    #[test]
    fn hold_puts_the_torch_out_and_resume_relights() {
        let p = crate::essi::parse("t", "7\n+2000+0\n8\n");
        let lines = to_grbl(&p, &ExportOptions { pierce_s: 0.0, ..Default::default() });
        let (mut c, mut t) = start(Demo::new(), 0.3);
        c.start_job("t", lines, 200.0).unwrap();
        run(&mut c, &mut t, 1.0);
        assert!(c.status.as_ref().unwrap().torch);
        c.toggle_hold();
        run(&mut c, &mut t, 0.3);
        assert!(matches!(c.state(), Some(State::Hold(_))));
        assert!(!c.status.as_ref().unwrap().torch, "the torch goes off on hold");
        c.toggle_hold();
        run(&mut c, &mut t, 0.3);
        assert!(c.status.as_ref().unwrap().torch, "fires again on resume");
    }

    /// A new board, or one that lost its settings, says error 7 before its greeting. Our first line is on its way by then, and it was not refused.
    #[test]
    fn lost_settings_are_not_a_refused_command() {
        let mut d = Demo::new();
        d.say("error:7");
        let out = d.out.split_off(d.out.len() - "error:7\r\n".len());
        let greeting = std::mem::replace(&mut d.out, out);
        d.out.extend(greeting);
        let (c, _) = start(d, 0.5);
        assert!(c.defaults_loaded && c.error_count == 0 && c.settings.len() > 5);
    }

    /// The real board says Idle, with the torch on, while it waits for the pierce.
    #[test]
    fn piercing_is_not_ready_and_can_be_paused() {
        let (mut c, mut t) = start(Demo::new(), 0.3);
        run(&mut c, &mut t, 0.3);
        assert!(c.headline().0 == "Ready" && !c.can_hold());
        c.status.as_mut().unwrap().torch = true;
        assert!(c.headline().0 == "Piercing" && c.can_hold());
    }

    #[test]
    fn upload_to_sd_and_run_there_and_survive_reconnect() {
        let p = crate::essi::parse("t", "5\n+100+0\n6\n7\n+500+0\n8\n");
        let text = to_grbl(&p, &ExportOptions { pierce_s: 0.0, ..Default::default() }).join("\n") + "\n";
        let (mut c, mut t) = start(Demo::new(), 0.5);
        c.sd_upload("PART.NC", text.as_bytes(), true).unwrap();
        run(&mut c, &mut t, 1.0);
        let u = c.upload.as_ref().unwrap();
        assert_eq!(u.stage, crate::controller::UploadStage::Done, "{:?}", c.log.iter().rev().take(5).collect::<Vec<_>>());
        let j = c.sd_job.clone().expect("the SD job should start");
        assert!(!j.done);
        run(&mut c, &mut t, 1.0);
        assert!(c.sd_running());
        assert!(c.status.as_ref().unwrap().sd.is_some());
        assert!(!c.send("G0 X0"), "no line is sent while an SD job runs");
        run(&mut c, &mut t, 6.0);
        assert!(!c.sd_running(), "the job should end");
        let x = c.status.as_ref().unwrap().mpos[0];
        assert!((x - 60.0).abs() < 1e-6, "{x}");
    }

    #[test]
    fn link_loss_stops_the_streamed_job() {
        struct Flaky(Demo, bool);
        impl Transport for Flaky {
            fn write(&mut self, d: &[u8]) -> io::Result<()> {
                if self.1 { Err(io::Error::new(io::ErrorKind::BrokenPipe, "dropped")) } else { self.0.write(d) }
            }
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                if self.1 { Err(io::Error::new(io::ErrorKind::BrokenPipe, "dropped")) } else { self.0.read(b) }
            }
            fn tick(&mut self, now: f64) {
                self.0.tick(now);
                self.1 = now > 2.0;
            }
            fn name(&self) -> String {
                "broken link".into()
            }
        }
        let p = crate::essi::parse("t", "7\n+20000+0\n8\n");
        let lines = to_grbl(&p, &ExportOptions { pierce_s: 0.0, ..Default::default() });
        let mut c = Controller::new(Box::new(Flaky(Demo::new(), false)));
        let mut t = 0.0;
        run(&mut c, &mut t, 0.5);
        c.start_job("t", lines, 2000.0).unwrap();
        run(&mut c, &mut t, 2.5);
        assert!(matches!(c.job.as_ref().unwrap().state, JobState::Stopped(ref w) if w == "Connection lost"));
    }

    /// With `$13=1` the board reports in inches; everything here is in mm.
    #[test]
    fn a_board_that_reports_in_inches_is_read_in_mm() {
        struct Inches(Demo);
        impl Transport for Inches {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                let mut all = vec![0; 65536];
                let n = self.0.read(&mut all)?;
                let text = String::from_utf8_lossy(&all[..n]).replace("|MPos:254.000,", "|MPos:10.000,").replace("$13=0", "$13=1");
                b[..text.len()].copy_from_slice(text.as_bytes());
                Ok(text.len())
            }
            fn write(&mut self, d: &[u8]) -> io::Result<()> {
                self.0.write(d)
            }
            fn tick(&mut self, now: f64) {
                self.0.tick(now)
            }
            fn name(&self) -> String {
                "inches".into()
            }
        }
        let mut c = Controller::new(Box::new(Inches(Demo::new())));
        let mut t = 0.0;
        run(&mut c, &mut t, 1.0);
        c.settings.insert(13, "1".into());
        c.send("G0 X254");
        run(&mut c, &mut t, 10.0);
        assert!((c.status.as_ref().unwrap().wpos().x - 254.0).abs() < 1e-6, "{:?}", c.status);
    }

    /// A jog cancel makes grblHAL throw away the lines it has not read yet, without an answer. A later upload must not wait for them.
    #[test]
    fn upload_after_a_jog_line_the_cancel_threw_away() {
        /// Reads a `$J=` line only on the next tick, unless a cancel comes first.
        struct Drops(Demo, Vec<u8>);
        impl Transport for Drops {
            fn write(&mut self, d: &[u8]) -> io::Result<()> {
                if d.starts_with(b"$J=") {
                    self.1.extend_from_slice(d);
                    return Ok(());
                }
                if d == [0x85] {
                    self.1.clear();
                }
                self.0.write(d)
            }
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.0.read(b)
            }
            fn tick(&mut self, now: f64) {
                self.0.write(&std::mem::take(&mut self.1)).unwrap();
                self.0.tick(now)
            }
            fn name(&self) -> String {
                "drops".into()
            }
        }
        let mut c = Controller::new(Box::new(Drops(Demo::new(), Vec::new())));
        let mut t = 0.0;
        run(&mut c, &mut t, 0.5);
        c.jog_hold((1.0, 0.0), 2000.0);
        t += 0.02;
        c.poll(t); // the lines go out
        c.jog_release();
        run(&mut c, &mut t, 1.0);
        c.sd_upload("NEW.NC", b"G0 X1\n", false).unwrap();
        run(&mut c, &mut t, 1.0);
        assert_eq!(c.upload.as_ref().unwrap().stage, crate::controller::UploadStage::Done);
    }

    #[test]
    fn sd_files_list_upload_delete() {
        let (mut c, mut t) = start(Demo::new(), 0.5);
        c.sd_refresh().unwrap();
        run(&mut c, &mut t, 0.3);
        let names: Vec<String> = c.sd_files.as_ref().expect("the list must arrive").iter().map(|f| f.name().to_string()).collect();
        assert_eq!(names, ["CIRCLE50.NC", "SQUARE100.NC"]);
        c.sd_upload("NEW.NC", b"G0 X1\n", false).unwrap();
        run(&mut c, &mut t, 1.0);
        assert!(c.sd_files.as_ref().unwrap().iter().any(|f| f.name() == "NEW.NC" && f.size == 1024), "the list is refreshed after an upload");
        c.sd_delete("/SQUARE100.NC").unwrap();
        run(&mut c, &mut t, 0.3);
        assert!(!c.sd_files.as_ref().unwrap().iter().any(|f| f.name() == "SQUARE100.NC"));
        // a missing file: the error becomes an SD error, the next G-code still works
        c.sd_delete("/MISSING.NC").unwrap();
        run(&mut c, &mut t, 0.3);
        assert!(c.sd_error.is_some());
        c.sd_run("CIRCLE50.NC").unwrap();
        run(&mut c, &mut t, 0.5);
        assert!(c.sd_running());
    }

    #[test]
    fn sd_run_is_not_done_by_a_stale_idle_and_stop_is_reported() {
        let (mut c, mut t) = start(Demo::new(), 5.0); // let more than 30 status reports arrive
        c.sd_run("SQUARE100.NC").unwrap();
        for _ in 0..100 {
            t += 0.01;
            c.poll(t);
            assert!(c.sd_running(), "it must not look finished while starting");
        }
        c.stop();
        run(&mut c, &mut t, 0.3);
        let j = c.sd_job.clone().unwrap();
        assert!(j.done && j.stopped, "{j:?}");
        c.unlock();
        run(&mut c, &mut t, 0.3);
        assert_eq!(c.state(), Some(&State::Idle));
    }

    #[test]
    fn sd_file_can_be_read_back_for_preview() {
        let mut d = Demo::new();
        d.files.insert("/ENDLESS.NC".into(), b"G0 X1\nM30".to_vec()); // no line end at the end
        let (mut c, mut t) = start(d, 0.5);
        c.sd_read("SQUARE100.NC").unwrap();
        run(&mut c, &mut t, 0.3);
        let (path, text) = c.sd_text.take().expect("the file should be read");
        assert_eq!(path, "/SQUARE100.NC");
        assert!((crate::load(&path, text.as_bytes()).stats().cut_mm - 400.0).abs() < 1e-6, "{text}");
        c.sd_read("ENDLESS.NC").unwrap();
        run(&mut c, &mut t, 0.3);
        assert_eq!(c.sd_text.take().unwrap().1, "G0 X1\nM30\n");
        c.sd_read("MISSING.NC").unwrap();
        run(&mut c, &mut t, 0.3);
        assert!(c.sd_text.is_none() && c.sd_error.is_some() && !c.sd_reading());
    }

    /// A faulty line: the machine is held, and once stopped a reset empties the queue; no alarm, no lost position.
    #[test]
    fn rejected_line_ends_in_a_clean_idle_with_the_torch_out() {
        let (mut c, mut t) = start(Demo::new(), 0.5);
        let lines = ["M3 S1", "G1 X50 F1000", "G2 X60 I6 J0", "G1 X90", "M5"].map(String::from).to_vec();
        c.start_job("t", lines, 100.0).unwrap();
        run(&mut c, &mut t, 1.0);
        assert!(matches!(c.job.as_ref().unwrap().state, JobState::Stopped(ref w) if w.contains("33")), "{:?}", c.job);
        assert_eq!(c.state(), Some(&State::Idle), "{:?}", c.log);
        assert!(!c.status.as_ref().unwrap().torch && c.alarm.is_none());
        assert_eq!(c.error_count, 0, "a job error is not reported separately");
        let x = c.status.as_ref().unwrap().mpos[0];
        run(&mut c, &mut t, 1.0);
        assert_eq!(x, c.status.as_ref().unwrap().mpos[0], "it must not carry on by itself");
    }

    /// When Wi-Fi breaks the operating system gives no error, the board just goes silent.
    #[test]
    fn silence_is_noticed_as_a_lost_link() {
        struct Mute(Demo, f64, f64);
        impl Transport for Mute {
            fn write(&mut self, d: &[u8]) -> io::Result<()> {
                if self.2 < self.1 { self.0.write(d) } else { Ok(()) }
            }
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                if self.2 < self.1 { self.0.read(b) } else { Ok(0) }
            }
            fn tick(&mut self, now: f64) {
                self.2 = now;
                self.0.tick(now)
            }
            fn name(&self) -> String {
                "silent".into()
            }
        }
        let mut c = Controller::new(Box::new(Mute(Demo::new(), 2.0, 0.0)));
        let mut t = 0.0;
        run(&mut c, &mut t, 1.0);
        c.start_job("t", vec!["M3 S1".into(), "G1 X900 F1000".into(), "M5".into()], 900.0).unwrap();
        run(&mut c, &mut t, 5.0);
        assert!(c.link_error.is_none() && c.silent_for() > crate::controller::SILENT_WARN);
        // If the interface itself was paused (phone in the background) it is not called lost right away
        t += 30.0;
        c.poll(t);
        assert!(c.link_error.is_none());
        run(&mut c, &mut t, 9.0);
        assert!(c.link_error.is_some());
        assert!(matches!(c.job.as_ref().unwrap().state, JobState::Stopped(_)));
    }

    /// If the interface freezes or focus moves, a held jog must not pile up and go out all at once later.
    #[test]
    fn hold_to_jog_never_catches_up_after_a_stall() {
        let (mut c, mut t) = start(Demo::new(), 0.3);
        let step = |c: &mut Controller, t: &mut f64, secs: f64| {
            let end = *t + secs;
            while *t < end {
                *t += 0.01;
                c.poll(*t);
                c.jog_hold((1.0, 0.0), 600.0);
            }
        };
        step(&mut c, &mut t, 0.5);
        t += 5.0; // the interface froze for 5 s, the button still looks held
        c.poll(t);
        c.jog_hold((1.0, 0.0), 600.0);
        run(&mut c, &mut t, 3.0); // and is never called again
        let x = c.status.as_ref().unwrap().mpos[0];
        assert!(x < 15.0, "10 mm/sn'de 0,5 sn + pay: {x}");
        assert!(!c.jog_holding());
        assert_eq!(c.state(), Some(&State::Idle));
    }

    #[test]
    fn bad_line_in_an_sd_file_is_not_reported_as_finished() {
        let mut d = Demo::new();
        d.files.insert("/BROKEN.NC".into(), b"G21 G90\nM3 S1\nG1 X20 F1000\nG2 X40 I1 J0\nG1 X90\nM30\n".to_vec());
        let (mut c, mut t) = start(d, 0.5);
        c.sd_run("BROKEN.NC").unwrap();
        run(&mut c, &mut t, 3.0);
        assert!(c.sd_job.as_ref().unwrap().stopped, "{:?}", c.sd_job);
        assert!(c.sd_error.is_some() && !c.status.as_ref().unwrap().torch);
    }

    #[test]
    fn a_wrong_command_does_not_block_the_next_one() {
        let (mut c, mut t) = start(Demo::new(), 0.3);
        c.send("G2 X10 I1 J0");
        run(&mut c, &mut t, 0.2);
        assert_eq!(c.last_error.as_ref().map(|e| e.1), Some(33));
        c.goto_zero();
        c.send("G0 X5");
        run(&mut c, &mut t, 1.0);
        assert_eq!(c.error_count, 1, "{:?}", c.log);
        assert!((c.status.as_ref().unwrap().mpos[0] - 5.0).abs() < 1e-6);
    }

    #[test]
    fn commands_that_would_act_as_realtime_bytes_are_refused() {
        let (mut c, mut t) = start(Demo::new(), 0.3);
        assert!(!c.send("G0 X1 (Şase)"));
        assert!(!c.send(&"G".repeat(300)));
        assert!(c.start_job("t", vec!["(ğ)".into()], 0.0).is_err());
        c.sd_upload("A.NC", &[b'G'; 40_000], false).unwrap();
        run(&mut c, &mut t, 0.02);
        assert!(!c.send("G0 X50"), "a command does not enter the queue during an upload");
        assert!(c.start_job("t", vec!["G0 X1".into()], 0.0).is_err());
    }

    #[test]
    fn missing_sd_file_reports_an_error_instead_of_a_finished_job() {
        let (mut c, mut t) = start(Demo::new(), 0.5);
        c.sd_run("MISSING.NC").unwrap();
        run(&mut c, &mut t, 0.5);
        assert!(c.sd_job.is_none());
        assert!(c.sd_error.is_some());
        assert_eq!(c.firmware_label().as_deref(), Some("grblHAL 1.1f"));
    }

    #[test]
    fn sd_file_line_parsing() {
        use crate::controller::SdFile;
        let f = SdFile::parse("FILE:/jobs/PART.NC|SIZE:1234").unwrap();
        assert_eq!((f.name(), f.size, f.unusable), ("PART.NC", 1234, false));
        assert!(SdFile::parse("FILE:/jobs|SIZE:-1").is_none(), "a folder");
        assert!(SdFile::parse("FILE:/a.bin|SIZE:3|UNUSABLE").unwrap().unusable);
        assert!(SdFile::parse("BOARD:x").is_none());
    }

    /// The machine's numbers come from one place: firmware/pico/grblhal. The copies here cannot drift from it.
    #[test]
    fn numbers_match_the_firmware_source() {
        let define = |src: &str, name: &str| -> f64 {
            let l = src.lines().find(|l| l.starts_with("#define") && l.split_whitespace().nth(1) == Some(name)).unwrap_or_else(|| panic!("{name} is missing"));
            l.split_whitespace().nth(2).unwrap().trim_end_matches('f').parse().unwrap()
        };
        let defaults = include_str!("../../../../firmware/pico/grblhal/sts17_defaults.h");
        let d = Demo::new();
        for (n, name) in [
            (100, "DEFAULT_X_STEPS_PER_MM"),
            (101, "DEFAULT_Y_STEPS_PER_MM"),
            (110, "DEFAULT_X_MAX_RATE"),
            (111, "DEFAULT_Y_MAX_RATE"),
            (120, "DEFAULT_X_ACCELERATION"),
            (121, "DEFAULT_Y_ACCELERATION"),
            (130, "DEFAULT_X_MAX_TRAVEL"),
            (131, "DEFAULT_Y_MAX_TRAVEL"),
        ] {
            let v: f64 = d.settings[&n].parse().unwrap();
            assert!((v - define(defaults, name)).abs() < 0.001, "${n} differs from {name}");
        }
        assert_eq!(crate::estimate::MAX_RATE, define(defaults, "DEFAULT_X_MAX_RATE"));
        let stall = define(include_str!("../../../../firmware/pico/grblhal/my_plugin.c"), "STS17_STALL_MS") / 1000.0;
        assert!(crate::job::MAX_PIERCE_S < stall, "the pierce delay must be shorter than the stalled stream guard");
    }
}
