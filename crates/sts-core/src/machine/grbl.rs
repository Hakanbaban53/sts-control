//! grblHAL serial protocol: parsing lines and status reports, real-time commands.

use crate::program::P;
use crate::t;
use num_traits::ToPrimitive;
use std::collections::BTreeMap;

/// Real-time command bytes: handled at once, without waiting for a line and even while the machine is busy.
pub mod rt {
    pub const STATUS: u8 = b'?';
    pub const FEED_HOLD: u8 = b'!';
    pub const CYCLE_START: u8 = b'~';
    /// Soft reset: cuts motion and torch at once (grblHAL's emergency stop).
    pub const RESET: u8 = 0x18;
    pub const JOG_CANCEL: u8 = 0x85;
    /// Feed rate override: back to 100%, up 10%, down 10%.
    pub const FEED_OV_RESET: u8 = 0x90;
    pub const FEED_OV_PLUS_10: u8 = 0x91;
    pub const FEED_OV_MINUS_10: u8 = 0x92;

    /// For the log.
    pub fn name(b: u8) -> &'static str {
        match b {
            FEED_HOLD => "hold",
            CYCLE_START => "resume",
            RESET => "reset",
            JOG_CANCEL => "jog cancel",
            FEED_OV_RESET | FEED_OV_PLUS_10 | FEED_OV_MINUS_10 => "feed override",
            _ => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Run,
    Hold(u8),
    Jog,
    Alarm,
    Door(u8),
    Check,
    Home,
    Sleep,
    Tool,
    Other(String),
}

impl State {
    pub fn label(&self) -> &str {
        match self {
            State::Idle => t!("Idle"),
            State::Run => t!("Cutting"),
            State::Hold(0) => t!("Paused"),
            State::Hold(_) => t!("Stopping"),
            State::Jog => t!("Jogging"),
            State::Alarm => t!("ALARM"),
            State::Door(_) => t!("Door open"),
            State::Check => t!("Check mode"),
            State::Home => t!("Homing"),
            State::Sleep => t!("Sleep"),
            State::Tool => t!("Tool change"),
            State::Other(s) => s,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub state: State,
    pub mpos: [f64; 3],
    /// Number of the alarm, if the report says it.
    pub alarm: Option<u32>,
    /// Work coordinate offset (MPos - WPos). grblHAL does not put it in every report; the last known one is kept.
    pub wco: Option<[f64; 3]>,
    pub feed: f64,
    /// Active input pins, e.g. "E" = emergency stop, "H" = feed hold.
    pub pins: String,
    /// Free space in the planner and the serial receive buffer.
    pub buffer: Option<(u32, u32)>,
    /// Whether the torch burns. One report alone does not always tell: the controller works it out from all of them.
    pub torch: bool,
    /// Feed rate override (%). grblHAL does not put it in every report; the last known one is kept.
    pub feed_ov: Option<u32>,
    /// Whether the torch output is on, if the report says so (`A:`).
    pub output: Option<bool>,
    /// Power asked of the output (`FS:`), 0 while it is off.
    pub power: f64,
    /// Job from the SD card: (percentage, file name). The percentage is negative for "SD:Pending".
    pub sd: Option<(f32, String)>,
    /// State of the head card; none if the card is not switched on in the settings.
    pub head: Option<HeadStatus>,
}

/// `|HEAD:<state>,<fault>,<height>`: the numbers of `sts_head::State` and `Fault`, height above the sheet in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadStatus {
    /// -1 if the board does not talk.
    pub state: i32,
    pub fault: u8,
    pub height: Option<f64>,
}

impl HeadStatus {
    fn parse(v: &str) -> Option<Self> {
        let mut f = v.split(',');
        Some(Self { state: f.next()?.parse().ok()?, fault: f.next()?.parse().ok()?, height: f.next()?.parse().ok() })
    }
    /// The main board's "cut" output is also on while the head looks for the sheet; the torch burns only in these states.
    pub fn torch(&self) -> bool {
        (sts_head::State::Arcing as i32..=sts_head::State::Cutting as i32).contains(&self.state)
    }
    /// The order to cut has come: looking for the sheet, firing the torch, or burning.
    pub fn lighting(&self) -> bool {
        self.torch() || [sts_head::State::Probing as i32, sts_head::State::ToPierce as i32].contains(&self.state)
    }
}

impl Status {
    /// Position of the torch relative to job zero.
    pub fn wpos(&self) -> P {
        let w = self.wco.unwrap_or_default();
        P::new(self.mpos[0] - w[0], self.mpos[1] - w[1])
    }
    /// With `$13=1` the board reports in inches.
    pub fn inches_to_mm(&mut self) {
        self.mpos.iter_mut().chain(self.wco.iter_mut().flatten()).chain([&mut self.feed]).for_each(|v| *v *= 25.4);
    }
    /// Whether the emergency stop input is active.
    pub fn estop(&self) -> bool {
        self.pins.contains('E')
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Ok,
    Error(u32),
    Alarm(u32),
    Status(Status),
    /// "GrblHAL 1.1f ['$' or '$HELP' for help]" — after start-up or a reset.
    Welcome(String),
    /// Information lines in square brackets such as [MSG:...], [BOARD:...].
    Info(String),
    Setting(u32, String),
    Other(String),
}

pub fn parse_line(line: &str) -> Reply {
    let line = line.trim();
    if line == "ok" {
        Reply::Ok
    } else if let Some(n) = line.strip_prefix("error:") {
        Reply::Error(n.trim().parse().unwrap_or(0))
    } else if let Some(n) = line.strip_prefix("ALARM:") {
        Reply::Alarm(n.trim().parse().unwrap_or(0))
    } else if line.starts_with('<') && line.ends_with('>') {
        match parse_status(line) {
            Some(s) => Reply::Status(s),
            None => Reply::Other(line.into()),
        }
    } else if line.starts_with("Grbl") {
        Reply::Welcome(line.into())
    } else if line.starts_with('[') {
        Reply::Info(line.trim_start_matches('[').trim_end_matches(']').into())
    } else if let Some(rest) = line.strip_prefix('$')
        && let Some((k, v)) = rest.split_once('=')
        && let Ok(k) = k.parse()
    {
        Reply::Setting(k, v.into())
    } else {
        Reply::Other(line.into())
    }
}

fn nums<const N: usize>(s: &str) -> Option<[f64; N]> {
    let mut out = [0.0; N];
    let mut it = s.split(',');
    for v in out.iter_mut() {
        *v = it.next()?.parse().ok()?;
    }
    Some(out)
}

pub fn parse_status(line: &str) -> Option<Status> {
    let body = line.strip_prefix('<')?.strip_suffix('>')?;
    let mut parts = body.split('|');
    let st = parts.next()?;
    let (name, sub) = st.split_once(':').map(|(a, b)| (a, b.parse().unwrap_or(0))).unwrap_or((st, 0));
    let state = match name {
        "Idle" => State::Idle,
        "Run" => State::Run,
        "Hold" => State::Hold(sub),
        "Jog" => State::Jog,
        "Alarm" => State::Alarm,
        "Door" => State::Door(sub),
        "Check" => State::Check,
        "Home" => State::Home,
        "Sleep" => State::Sleep,
        "Tool" => State::Tool,
        o => State::Other(o.into()),
    };
    let mut s = Status {
        alarm: (state == State::Alarm && sub > 0).then(|| sub.into()),
        state,
        mpos: [0.0; 3],
        wco: None,
        feed: 0.0,
        pins: String::new(),
        buffer: None,
        torch: false,
        feed_ov: None,
        output: None,
        power: 0.0,
        sd: None,
        head: None,
    };
    let xyz = |v: &str| nums::<3>(v).or_else(|| nums::<2>(v).map(|[a, b]| [a, b, 0.0]));
    let mut wpos = None;
    for p in parts {
        let (k, v) = p.split_once(':').unwrap_or((p, ""));
        match k {
            "MPos" => s.mpos = xyz(v)?,
            "WPos" => wpos = xyz(v),
            "WCO" => s.wco = xyz(v),
            "F" => s.feed = v.parse().unwrap_or(0.0),
            "FS" => [s.feed, s.power] = nums::<2>(v).unwrap_or_default(),
            "Pn" => s.pins = v.into(),
            "Bf" => s.buffer = nums::<2>(v).map(|[a, b]| (a.to_u32().unwrap_or(0), b.to_u32().unwrap_or(0))),
            "A" => {
                s.torch = sts_gate::torch::output(v);
                s.output = Some(s.torch);
            }
            "SD" => {
                s.sd = Some(match v.split_once(',') {
                    Some((pct, name)) => (pct.parse().unwrap_or(0.0), name.to_string()),
                    None => (-1.0, v.to_string()),
                })
            }
            "HEAD" => s.head = HeadStatus::parse(v),
            "Ov" => s.feed_ov = v.split(',').next().and_then(|f| f.parse().ok()),
            _ => {}
        }
    }
    if let Some(w) = wpos {
        // If only WPos arrives MPos cannot be found from the offset; without a WCO it is taken as 0.
        let o = s.wco.unwrap_or_default();
        s.mpos = [w[0] + o[0], w[1] + o[1], w[2] + o[2]];
    }
    Some(s)
}

/// Numeric value of setting `$n`; none if it has not been read or is zero.
pub fn positive(settings: &BTreeMap<u32, String>, n: u32) -> Option<f64> {
    settings.get(&n)?.trim().parse().ok().filter(|v| *v > 0.0)
}

/// Whether a value makes sense for setting `$n`. The board takes a speed, an acceleration or steps/mm of 0 as well, and then that axis cannot move.
pub fn setting_fits(n: u32, value: &str) -> bool {
    !matches!(n, 100..=122) || value.trim().replace(',', ".").parse().is_ok_and(|v: f64| v > 0.0 && v.is_finite())
}

/// Groups of the machine values under Settings: the ones looked at most come first.
pub fn setting_groups() -> [(&'static str, &'static [u32]); 4] {
    [(t!("Speed and acceleration"), &[110, 111, 120, 121]), (t!("Calibration"), &[100, 101]), (t!("Work area"), &[130, 131, 20, 21, 22]), (t!("Head board"), &[450, 451, 452, 453, 454, 455, 456])]
}

/// Steps per mm that make the axis go as far as it was told, from a move measured with a ruler.
pub fn calibrated(steps: f64, told: f64, measured: f64) -> Option<f64> {
    (told > 0.0 && (0.1..=10.0).contains(&(told / measured))).then_some(steps * told / measured)
}

/// Job of a pin in plain words, from the name grblHAL gives it in `$PINS`. None: a pin of the unused Z axis.
pub fn pin_job(name: &str) -> Option<String> {
    let (first, rest) = name.split_once([' ', ',']).unwrap_or((name, ""));
    Some(match (first, rest) {
        ("Z", _) => return None,
        (axis, "step") => t!("{} step", axis),
        (axis, "dir") => t!("{} direction", axis),
        (axis, "enable") => t!("{} driver enable", axis),
        (axis, "limit min") => t!("{} limit switch", axis),
        ("Emergency", _) => t!("Emergency stop").into(),
        ("Feed", _) => t!("Hold button").into(),
        ("Cycle", _) => t!("Start button").into(),
        ("Spindle", _) => t!("Torch").into(),
        ("SD", _) => format!("{} CS", t!("SD card")),
        (way @ ("RX" | "TX"), "Primary UART") => format!("{} {way}", t!("Network card")),
        (way @ ("RX" | "TX"), _) => format!("{} {way}", t!("Head board")),
        _ => name.into(),
    })
}

/// Whether the wire of an input is at GND now, from the active inputs in the status report. None: not an input that is reported.
/// The emergency stop and the limits are NC (active when they open), the two buttons are NO.
pub fn pin_at_gnd(name: &str, active: &str) -> Option<bool> {
    let on = |c: char| active.contains(c);
    Some(match name {
        "Emergency stop" => !on('E'),
        "X limit min" => !on('X'),
        "Y limit min" => !on('Y'),
        "Feed hold" => on('H'),
        "Cycle start" => on('S'),
        _ => return None,
    })
}

/// Name and unit of the grblHAL settings in common use.
pub fn setting_info(n: u32) -> Option<(&'static str, &'static str)> {
    Some(match n {
        0 => (t!("Step pulse time"), "µs"),
        1 => (t!("Motor hold time (255 = always)"), "ms"),
        2 => (t!("Step pulse invert"), t!("mask")),
        3 => (t!("Direction invert"), t!("mask")),
        4 => (t!("Enable invert"), t!("mask")),
        5 => (t!("Limit input invert"), t!("mask")),
        6 => (t!("Probe input invert"), "0/1"),
        8 => (t!("Ganged motor direction invert"), t!("mask")),
        10 => (t!("Status report contents"), t!("mask")),
        11 => (t!("Junction deviation"), "mm"),
        12 => (t!("Arc tolerance"), "mm"),
        13 => (t!("Report in inches"), "0/1"),
        14 => (t!("Control input invert"), t!("mask")),
        15 => (t!("Coolant output invert"), t!("mask")),
        16 => (t!("Spindle output invert"), t!("mask")),
        17 => (t!("Control input pull-up off"), t!("mask")),
        18 => (t!("Limit input pull-up off"), t!("mask")),
        20 => (t!("Soft limits"), "0/1"),
        21 => (t!("Hard limits (limit switch)"), "0/1"),
        22 => (t!("Homing cycle ($H)"), "0/1"),
        23 => (t!("Homing direction invert"), t!("mask")),
        24 => (t!("Homing slow speed"), t!("mm/min")),
        25 => (t!("Homing fast speed"), t!("mm/min")),
        26 => (t!("Homing debounce time"), "ms"),
        27 => (t!("Homing pull-off"), "mm"),
        30 => (t!("Maximum spindle speed"), "rpm"),
        31 => (t!("Minimum spindle speed"), "rpm"),
        32 => (t!("Laser mode"), "0/1"),
        100 => (t!("X steps/mm"), t!("steps/mm")),
        101 => (t!("Y steps/mm"), t!("steps/mm")),
        102 => (t!("Z steps/mm"), t!("steps/mm")),
        110 => (t!("X maximum speed"), t!("mm/min")),
        111 => (t!("Y maximum speed"), t!("mm/min")),
        112 => (t!("Z maximum speed"), t!("mm/min")),
        120 => (t!("X acceleration"), "mm/s²"),
        121 => (t!("Y acceleration"), "mm/s²"),
        122 => (t!("Z acceleration"), "mm/s²"),
        130 => (t!("X maximum travel"), "mm"),
        131 => (t!("Y maximum travel"), "mm"),
        132 => (t!("Z maximum travel"), "mm"),
        450 => (t!("Head board fitted"), "0/1"),
        451 => (t!("Pierce height"), "mm"),
        452 => (t!("Cut height"), "mm"),
        453 => (t!("Travel height"), "mm"),
        454 => (t!("Head steps/mm"), t!("steps/mm")),
        455 => (t!("Head speed"), t!("mm/min")),
        456 => (t!("Arc OK input fitted"), "0/1"),
        _ => return None,
    })
}

/// Fault reported by the head card (`sts_head::Fault`).
pub fn head_fault(n: u8) -> &'static str {
    match n {
        1 => t!("The head's top limit switch was not found"),
        2 => t!("No sheet found under the torch"),
        3 => t!("The arc did not transfer to the sheet"),
        4 => t!("The arc went out while cutting"),
        5 => t!("The torch hit something"),
        6 => t!("Emergency stop is pressed"),
        7 => t!("The head board does not answer"),
        _ => t!("Head board fault"),
    }
}

/// Explanation of grblHAL error codes (the common ones).
pub fn error_text(code: u32) -> &'static str {
    match code {
        1 => t!("Number without a letter in the line"),
        2 => t!("Bad number format"),
        3 => t!("Unknown $ command"),
        5 => t!("Homing is disabled"),
        7 => t!("Settings could not be read, defaults loaded"),
        8 => t!("$ command while the machine is not idle"),
        9 => t!("Locked by alarm or jog: unlock first"),
        10 => t!("Soft limits need homing"),
        11 => t!("Line too long"),
        15 => t!("Jog leaves the work area"),
        16 => t!("Bad jog command"),
        20 => t!("Unsupported G-code command"),
        22 => t!("Feed (F) is not set"),
        24 => t!("Two conflicting commands in one line"),
        33 => t!("Invalid arc target"),
        34 => t!("Bad arc radius"),
        36 => t!("Unused word in the line"),
        60 => t!("SD card could not be mounted"),
        61 => t!("SD file could not be read"),
        62 | 63 => t!("SD folder not found"),
        64 | 65 => t!("No SD card inserted"),
        66 => t!("SD card is read-only"),
        79 => t!("Emergency stop is pressed"),
        _ => t!("Command error"),
    }
}

pub fn alarm_text(code: u32) -> &'static str {
    match code {
        0 => t!("Locked"),
        1 => t!("Limit switch hit"),
        2 => t!("Soft limit exceeded"),
        3 => t!("Stopped while moving: the position may have shifted. Check the zero before going on"),
        6..=9 => t!("Homing failed"),
        10 => t!("EMERGENCY STOP pressed"),
        11 => t!("Homing required"),
        12 => t!("Limit switch is pressed"),
        14 => t!("The torch did not light"),
        15 => t!("Auto-square failed"),
        16 => t!("Motor driver fault"),
        _ => t!("Alarm"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_from_sim() {
        let Reply::Status(s) = parse_line("<Idle|MPos:12.500,4.000,0.000|Bf:100,1023|F:0|Pn:XYZ|WCO:2.5,1,0|A:S>") else { panic!() };
        assert_eq!(s.state, State::Idle);
        assert_eq!(s.wpos(), P::new(10.0, 3.0));
        assert_eq!(s.buffer, Some((100, 1023)));
        assert!(s.torch && !s.estop());
        assert_eq!(parse_line("ALARM:10"), Reply::Alarm(10));
        assert_eq!(parse_line("$100=271.186"), Reply::Setting(100, "271.186".into()));
        assert!(matches!(parse_line("<Hold:1|MPos:0,0,0>"), Reply::Status(Status { state: State::Hold(1), .. })));
    }

    #[test]
    fn accessory_and_sd_fields() {
        let Some(s) = parse_status("<Run|MPos:1,2,0|A:S|SD:42.5,/STS17.NC>") else { panic!() };
        assert!(s.output == Some(true) && s.torch);
        assert_eq!(s.sd, Some((42.5, "/STS17.NC".to_string())));
        let Some(s) = parse_status("<Run|MPos:1,2,0>") else { panic!() };
        assert!(s.output.is_none(), "without an A field nothing is said of the torch");
        let Some(s) = parse_status("<Idle|MPos:0,0,0|SD:Pending>") else { panic!() };
        assert_eq!(s.sd.unwrap().0, -1.0);
    }
}
