//! Lines between the main board and the head card (UART, 115200). Each sends its own line every `LINE_MS`: a missed line is replaced
//! by the next one, and no answer is awaited. The torch is not fired or put out over this line but over separate wires (CUT, READY, HEALTHY).
//!
//! `H <moving> <pierce> <cut> <idle> <steps/mm> <speed> <arc input>*<check>`   from the main board; lengths in µm, steps/mm in thousandths
//! `K <state> <fault> <height µm or -> <version>*<check>`                     from the head card
//! `G …*<check>`                                                              update, in both directions ([`crate::update`])
//! Check: XOR of the bytes up to `*`, two hex digits. Counterpart on the main board: `firmware/pico/grblhal/sts17_head.c`.

use core::fmt::{self, Write};
use num_traits::ToPrimitive;

pub const LINE_MS: u32 = 50;
/// An update line carries 112 bytes of data, the others stay under 50 characters.
const MAX: usize = 240;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    /// The gantry is moving: piercing is over, go down to the cutting height.
    pub moving: bool,
    /// Heights above the sheet (mm).
    pub pierce: f32,
    pub cut: f32,
    pub travel: f32,
    pub steps_mm: f32,
    /// mm/dk
    pub speed: f32,
    /// An "arc OK" input is fitted.
    pub arc_input: bool,
}

/// The same as the defaults on the main board (`sts17_head.c`); valid until a line comes from it.
impl Default for Order {
    fn default() -> Self {
        Self { moving: false, pierce: 3.8, cut: 1.5, travel: 15.0, steps_mm: 400.0, speed: 2500.0, arc_input: true }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub state: u8,
    pub fault: u8,
    /// Height above the sheet (mm); none if the sheet has not been found yet.
    pub height: Option<f32>,
}

/// A line from the main board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Msg<'a> {
    Order(Order),
    /// An update command, what follows `G `.
    Update(&'a str),
}

/// Collects lines that arrive byte by byte; a line whose check does not match is ignored.
pub struct Reader {
    buf: [u8; MAX],
    n: usize,
}

impl Default for Reader {
    fn default() -> Self {
        Self { buf: [0; MAX], n: 0 }
    }
}

impl Reader {
    fn line(&mut self, b: u8) -> Option<&str> {
        if b != b'\n' {
            // A line that is too long is damaged: drop it until its end
            if self.n < MAX {
                self.buf[self.n] = b;
            }
            self.n = (self.n + 1).min(MAX + 1);
            return None;
        }
        let n = core::mem::take(&mut self.n);
        let (body, sum) = core::str::from_utf8(self.buf.get(..n)?).ok()?.trim_end().rsplit_once('*')?;
        (u8::from_str_radix(sum, 16).ok()? == checksum(body)).then_some(body)
    }

    pub fn get(&mut self, b: u8) -> Option<Msg<'_>> {
        let l = self.line(b)?;
        if let Some(c) = l.strip_prefix("G ") {
            return Some(Msg::Update(c));
        }
        let mut f = l.strip_prefix("H ")?.split(' ').map(|v| v.parse::<i32>().ok());
        let mut n = || f.next().flatten();
        let mm = |v: i32| v as f32 / 1000.0;
        let o = Order { moving: n()? != 0, pierce: mm(n()?), cut: mm(n()?), travel: mm(n()?), steps_mm: mm(n()?), speed: n()? as f32, arc_input: n()? != 0 };
        (o.steps_mm >= 1.0 && o.speed >= 1.0).then_some(Msg::Order(o))
    }
}

/// A line to send.
pub struct Line {
    buf: [u8; MAX],
    n: usize,
}

impl Line {
    pub fn bytes(&self) -> &[u8] {
        &self.buf[..self.n]
    }
    /// Status line of the head card; `version`: package version of the running software.
    pub fn report(r: &Report, version: &str) -> Self {
        match r.height {
            Some(h) => Self::new(format_args!("K {} {} {} {version}", r.state, r.fault, (h * 1000.0).to_i32().unwrap_or(0))),
            None => Self::new(format_args!("K {} {} - {version}", r.state, r.fault)),
        }
    }
    pub(crate) fn new(body: fmt::Arguments) -> Self {
        let mut l = Self { buf: [0; MAX], n: 0 };
        let _ = l.write_fmt(body);
        let sum = l.bytes().iter().fold(0, |a, b| a ^ b);
        let _ = writeln!(l, "*{sum:02X}");
        l
    }
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let to = self.buf.get_mut(self.n..self.n + s.len()).ok_or(fmt::Error)?;
        to.copy_from_slice(s.as_bytes());
        self.n += s.len();
        Ok(())
    }
}

impl From<&Order> for Line {
    fn from(o: &Order) -> Self {
        let um = |v: f32| (v * 1000.0).to_i32().unwrap_or(0);
        Self::new(format_args!("H {} {} {} {} {} {} {}", o.moving as u8, um(o.pierce), um(o.cut), um(o.travel), um(o.steps_mm), o.speed.to_i32().unwrap_or(0), o.arc_input as u8))
    }
}

fn checksum(s: &str) -> u8 {
    s.bytes().fold(0, |a, b| a ^ b)
}
