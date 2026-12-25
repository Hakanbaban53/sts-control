//! Machine recording: position, torch and errors of the real machine over time. The virtual bench plays it.
//!
//! Plain text line by line, with [`HEADER`] as the first line:
//!   `p <ms> <x> <y> <z> <torch 0|1>`   position (machine coordinates, mm)
//!   `e <ms> <text>`                    event: status change, alarm, error

use crate::grbl::{State, Status};
use crate::t;
use num_traits::ToPrimitive;
use std::fmt::Write;

pub const HEADER: &str = "# sts-recording 1";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub ms: u64,
    pub pos: [f64; 3],
    pub torch: bool,
}

/// Collects a recording; [`Recorder::text`] is written to a file.
#[derive(Debug)]
pub struct Recorder {
    start: f64,
    last: Option<Frame>,
    state: Option<State>,
    out: String,
}

impl Recorder {
    pub fn new(now: f64) -> Self {
        Self { start: now, last: None, state: None, out: format!("{HEADER}\n") }
    }

    fn ms(&self, now: f64) -> u64 {
        ((now - self.start).max(0.0) * 1000.0).to_u64().unwrap_or(u64::MAX)
    }

    pub fn status(&mut self, now: f64, s: &Status) {
        let f = Frame { ms: self.ms(now), pos: s.mpos, torch: s.torch };
        if self.state.as_ref() != Some(&s.state) {
            self.event(now, s.state.label());
            self.state = Some(s.state.clone());
        } else if self.last.is_some_and(|l| l.pos == f.pos && l.torch == f.torch) {
            return; // a machine that stands still must not bloat the file
        } else if let Some(l) = self.last.filter(|l| f.ms > l.ms + 1000) {
            self.frame(Frame { ms: f.ms - 200, ..l }); // end of the wait: so that playback does not creep
        }
        self.frame(f);
        self.last = Some(f);
    }

    fn frame(&mut self, f: Frame) {
        let [x, y, z] = f.pos;
        let _ = writeln!(self.out, "p {} {x:.3} {y:.3} {z:.3} {}", f.ms, f.torch as u8);
    }

    pub fn event(&mut self, now: f64, text: &str) {
        let _ = writeln!(self.out, "e {} {}", self.ms(now), text.replace(['\n', '\r'], " "));
    }

    pub fn text(&self) -> &str {
        &self.out
    }
}

/// A recording that has been read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    pub frames: Vec<Frame>,
    pub events: Vec<(u64, String)>,
}

impl Recording {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        if lines.next().map(str::trim) != Some(HEADER) {
            return Err(t!("This is not a machine recording").into());
        }
        let mut r = Recording::default();
        for (i, l) in lines.enumerate() {
            let bad = || t!("Recording damaged: line {}", i + 2);
            match l.split_once(' ') {
                None if l.trim().is_empty() => {}
                Some(("p", rest)) => {
                    let v: Vec<f64> = rest.split_whitespace().map(|w| w.parse().ok().filter(|v: &f64| v.is_finite())).collect::<Option<_>>().ok_or_else(bad)?;
                    let [ms, x, y, z, t] = v[..] else { return Err(bad()) };
                    let f = Frame { ms: ms.to_u64().unwrap_or(0), pos: [x, y, z], torch: t != 0.0 };
                    if r.frames.last().is_some_and(|p| p.ms > f.ms) {
                        return Err(bad());
                    }
                    r.frames.push(f);
                }
                Some(("e", rest)) => {
                    let (ms, t) = rest.split_once(' ').ok_or_else(bad)?;
                    r.events.push((ms.parse().map_err(|_| bad())?, t.to_string()));
                }
                _ => return Err(bad()),
            }
        }
        if r.frames.is_empty() { Err(t!("The recording has no position").into()) } else { Ok(r) }
    }

    pub fn end_ms(&self) -> u64 {
        self.frames.last().map_or(0, |f| f.ms)
    }

    /// Position at `ms`; linear between two entries.
    pub fn at(&self, ms: u64) -> Frame {
        let i = self.frames.partition_point(|f| f.ms <= ms);
        let Some(&a) = self.frames.get(i.saturating_sub(1)) else { return Frame::default() };
        let Some(&b) = self.frames.get(i).filter(|_| i > 0) else { return Frame { ms, ..a } };
        let k = (ms - a.ms) as f64 / (b.ms - a.ms).max(1) as f64;
        Frame { ms, pos: std::array::from_fn(|j| a.pos[j] + (b.pos[j] - a.pos[j]) * k), torch: a.torch }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grbl::parse_status;

    #[test]
    fn records_and_plays_back() {
        let mut r = Recorder::new(10.0);
        for (t, l) in [
            (10.0, "<Idle|MPos:0.000,0.000,0.000|F:0>"),
            (10.2, "<Idle|MPos:0.000,0.000,0.000|F:0>"),
            (15.0, "<Run|MPos:0.000,0.000,0.000|F:0|A:S>"),
            (16.0, "<Run|MPos:10.000,20.000,0.000|F:900|A:S>"),
        ] {
            r.status(t, &parse_status(l).unwrap());
        }
        r.event(16.5, "Alarm 10:\nemergency stop");
        let p = Recording::parse(r.text()).unwrap();
        assert_eq!(p.at(4000), Frame { ms: 4000, ..Default::default() });
        assert_eq!(p.at(5500), Frame { ms: 5500, pos: [5.0, 10.0, 0.0], torch: true });
        assert_eq!(p.at(99_000).pos, [10.0, 20.0, 0.0]);
        assert_eq!(p.events.last().unwrap(), &(6500, "Alarm 10: emergency stop".to_string()));
        assert!(Recording::parse("G1 X5").is_err() && Recording::parse(&format!("{HEADER}\np 1 2")).is_err());
    }
}
