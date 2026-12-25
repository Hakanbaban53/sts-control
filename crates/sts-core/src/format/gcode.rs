//! G-code reader (general and AJAN dialects).
//!
//! Supported: G0 G1 G2 G3 (I/J or R), G4, G17, G20/G21, G90/G91, G90.1/G91.1, F, N, (comment) and ;comment,
//! M2/M30 end of program. Torch: usually M3/M4 turn it on and M5 off. In the AJAN dialect M7 starts the cut, M8 ends it,
//! M9/M10 marking. If the file has no torch commands at all (such as SteelsCAM's "XY preview" output) G1/G2/G3 count
//! as cutting and G0 as rapid, and torch commands are added accordingly.

use crate::program::{Format, Kind, Op, P, Program};
use crate::t;
use num_traits::ToPrimitive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Generic,
    Ajan,
}

#[derive(Clone, Copy, PartialEq)]
enum Motion {
    Rapid,
    Linear,
    Cw,
    Ccw,
}

pub fn parse(name: &str, text: &str, dialect: Dialect) -> Program {
    let format = if dialect == Dialect::Ajan { Format::AjanGCode } else { Format::GCode };
    let mut r = Reader {
        prog: Program::new(name, format),
        dialect,
        pos: P::default(),
        motion: Motion::Rapid,
        absolute: true,
        arc_abs: false,
        scale: 1.0,
        feed: None,
        torch: false,
        mark: false,
        has_torch: false,
    };
    for (no, raw) in text.lines().enumerate() {
        match words(raw) {
            Ok(words) => {
                let line = r.read(&words);
                r.run(no + 1, &line);
                if line.end {
                    break;
                }
            }
            Err(e) => {
                r.prog.warnings.push(t!("Line {}: {}", no + 1, e));
                // A stray line above the program is harmless; a coordinate or a command lost in the middle is not: without its M5 the torch
                // would burn on to the next part
                r.prog.lost_moves += usize::from(!r.prog.ops.is_empty() && matters(raw));
            }
        }
    }
    let mut prog = r.prog;
    if r.has_torch {
        mark_rapids(&mut prog)
    } else {
        infer_torch(&mut prog)
    }
    prog
}

/// What stays in force from one line to the next.
struct Reader {
    prog: Program,
    dialect: Dialect,
    pos: P,
    motion: Motion,
    absolute: bool,
    arc_abs: bool,
    scale: f64,
    feed: Option<f64>,
    torch: bool,
    mark: bool,
    /// The file has torch commands of its own.
    has_torch: bool,
}

/// What a single line says.
#[derive(Default)]
struct Line {
    x: Option<f64>,
    y: Option<f64>,
    i: Option<f64>,
    j: Option<f64>,
    r: Option<f64>,
    p: Option<f64>,
    dwell: bool,
    end: bool,
    motion: bool,
    /// G10, G28, G30, G52, G53, G92: X/Y is not a target (or is in machine coordinates)
    not_a_target: bool,
    torch: Vec<Op>,
}

impl Reader {
    fn read(&mut self, words: &[(char, f64)]) -> Line {
        let mut l = Line::default();
        for &(letter, value) in words {
            let length = Some(value * self.scale);
            match letter {
                'G' => self.g(value, &mut l),
                'M' => self.m(value, &mut l),
                'X' => l.x = length,
                'Y' => l.y = length,
                'I' => l.i = length,
                'J' => l.j = length,
                'R' => l.r = length,
                'F' => self.feed = length,
                'P' => l.p = Some(value),
                'Z' | 'A' | 'B' | 'C' | 'K' => self.prog.warn_once(t!("This machine has no Z or rotary axes; ignored.")),
                'N' | 'S' | 'T' | 'H' | 'D' | 'L' | 'O' => {}
                other => self.prog.warn_once(t!("Word {} not recognised, ignored.", other)),
            }
        }
        l
    }

    fn g(&mut self, value: f64, l: &mut Line) {
        let mut motion = |m| {
            self.motion = m;
            l.motion = true;
        };
        match (value * 10.0).round().to_i64().unwrap_or(i64::MAX) {
            0 => motion(Motion::Rapid),
            10 => motion(Motion::Linear),
            20 => motion(Motion::Cw),
            30 => motion(Motion::Ccw),
            40 => l.dwell = true,
            170 | 940 | 400 | 490 | 540 | 800 | 610 | 640 => {}
            180 | 190 => self.prog.warn_once(t!("Planes G18/G19 are not supported; arcs were read in the XY plane.")),
            200 => self.scale = 25.4,
            210 => self.scale = 1.0,
            900 => self.absolute = true,
            910 => self.absolute = false,
            901 => self.arc_abs = true,
            911 => self.arc_abs = false,
            100 | 280 | 300 | 520 | 530 | 920 => {
                l.not_a_target = true;
                self.prog.warn_once(t!("G{} line skipped: zero and position are set at the machine.", (value * 10.0).round() / 10.0));
            }
            g => self.prog.warn_once(t!("G{} is not supported, ignored.", g as f64 / 10.0)),
        }
    }

    fn m(&mut self, value: f64, l: &mut Line) {
        let m = value.round().to_i64().unwrap_or(i64::MAX);
        let op = match (self.dialect, m) {
            (_, 2 | 30) => return l.end = true,
            (Dialect::Generic, 3 | 4) | (Dialect::Ajan, 7) => Op::TorchOn,
            (Dialect::Generic, 5) | (Dialect::Ajan, 8) => Op::TorchOff,
            (Dialect::Ajan, 9) => Op::MarkOn,
            (Dialect::Ajan, 10) => Op::MarkOff,
            (Dialect::Generic, 7..=9) | (_, 0 | 1 | 6) => return,
            _ => return self.prog.warn_once(t!("M{} is not supported, ignored.", m)),
        };
        self.has_torch |= matches!(op, Op::TorchOn | Op::TorchOff);
        l.torch.push(op);
    }

    fn run(&mut self, no: usize, l: &Line) {
        // M commands apply before the motion on the same line (the torch comes on, then it cuts).
        for op in &l.torch {
            let on = matches!(op, Op::TorchOn | Op::MarkOn);
            let burning = if matches!(op, Op::TorchOn | Op::TorchOff) { &mut self.torch } else { &mut self.mark };
            if std::mem::replace(burning, on) != on {
                self.prog.ops.push(op.clone());
            }
        }
        if l.dwell {
            let mut s = l.p.unwrap_or(0.0).max(0.0);
            // Some programs write the G4 time in milliseconds; grblHAL waits seconds
            if s >= 60.0 {
                self.prog.warn_once(t!("G4 P{:.0} was read as milliseconds.", s));
                s /= 1000.0;
            }
            self.prog.ops.push(Op::Dwell(s));
        } else if !l.not_a_target && (l.x.is_some() || l.y.is_some() || l.motion && (l.i.is_some() || l.j.is_some() || l.r.is_some())) {
            self.go(no, l);
        }
    }

    fn go(&mut self, no: usize, l: &Line) {
        let pos = self.pos;
        let to = if self.absolute { P::new(l.x.unwrap_or(pos.x), l.y.unwrap_or(pos.y)) } else { pos + P::new(l.x.unwrap_or(0.0), l.y.unwrap_or(0.0)) };
        // With the torch off it counts as a cut for now: `mark_rapids` or `infer_torch` corrects it
        let (kind, feed) = match self.motion {
            Motion::Rapid => (Kind::Rapid, None),
            _ if self.mark && !self.torch => (Kind::Mark, self.feed),
            _ => (Kind::Cut, self.feed),
        };
        if matches!(self.motion, Motion::Rapid | Motion::Linear) {
            if !to.near(pos) {
                self.prog.ops.push(Op::Line { to, kind, feed });
            }
        } else {
            let cw = self.motion == Motion::Cw;
            let center = match l.r {
                Some(r) => center_from_radius(pos, to, r, cw),
                None if self.arc_abs => Some(P::new(l.i.unwrap_or(pos.x), l.j.unwrap_or(pos.y))),
                None => Some(pos + P::new(l.i.unwrap_or(0.0), l.j.unwrap_or(0.0))),
            };
            let Some(center) = center else {
                self.prog.warnings.push(t!("Line {}: radius R is too small for the two points", no));
                self.prog.lost_moves += 1;
                return;
            };
            self.prog.ops.push(Op::Arc { to, center, cw, kind, feed });
        }
        self.pos = to;
    }
}

/// In a file with torch commands, G1 moves made with the torch off are rapids.
fn mark_rapids(prog: &mut Program) {
    let (mut torch, mut mark) = (false, false);
    for op in &mut prog.ops {
        match op {
            Op::TorchOn => torch = true,
            Op::TorchOff => torch = false,
            Op::MarkOn => mark = true,
            Op::MarkOff => mark = false,
            Op::Line { kind, .. } | Op::Arc { kind, .. } if *kind != Kind::Rapid && !torch => *kind = if mark { Kind::Mark } else { Kind::Rapid },
            _ => {}
        }
    }
    if torch {
        prog.ops.push(Op::TorchOff);
        prog.warn_once(t!("The file ends with the torch on; torch off was added at the end."));
    }
}

/// A file without torch commands: adds torch on at the start of each cutting chain and off at its end.
fn infer_torch(prog: &mut Program) {
    let mut out = Vec::with_capacity(prog.ops.len() + 16);
    let mut on = false;
    let mut any = false;
    for op in prog.ops.drain(..) {
        let cutting = matches!(op, Op::Line { kind: Kind::Cut, .. } | Op::Arc { kind: Kind::Cut, .. });
        let moving = matches!(op, Op::Line { .. } | Op::Arc { .. });
        if moving && cutting && !on {
            out.push(Op::TorchOn);
            on = true;
            any = true;
        } else if moving && !cutting && on {
            out.push(Op::TorchOff);
            on = false;
        }
        out.push(op);
    }
    if on {
        out.push(Op::TorchOff);
    }
    prog.ops = out;
    if any {
        prog.warn_once(t!("The file has no torch command: G1/G2/G3 were read as cuts, G0 as rapid moves."));
    }
}

fn center_from_radius(a: P, b: P, r: f64, cw: bool) -> Option<P> {
    let d = a.dist(b);
    if d < 1e-9 || d > 2.0 * r.abs() + 1e-6 {
        return None;
    }
    let h = (r * r - d * d / 4.0).max(0.0).sqrt();
    let m = a.lerp(b, 0.5);
    let (ux, uy) = ((b.x - a.x) / d, (b.y - a.y) / d);
    // R > 0 short arc, R < 0 long arc (G-code convention).
    let left = cw == (r < 0.0);
    let s = if left { 1.0 } else { -1.0 };
    Some(P::new(m.x - s * uy * h, m.y + s * ux * h))
}

/// Whether a line that cannot be read had a coordinate or a G or M command on it.
fn matters(raw: &str) -> bool {
    let line = raw.to_ascii_uppercase();
    line.contains(['X', 'Y']) || line.split(['G', 'M']).skip(1).any(|after| after.trim_start().starts_with(|c: char| c.is_ascii_digit()))
}

/// M codes on the line (to recognise the dialect).
pub(crate) fn m_codes(line: &str) -> Vec<i64> {
    words(line).unwrap_or_default().into_iter().filter(|w| w.0 == 'M').filter_map(|w| w.1.round().to_i64()).collect()
}

/// Splits a line into (letter, number) words; drops comments.
pub(crate) fn words(raw: &str) -> Result<Vec<(char, f64)>, String> {
    let mut out = Vec::new();
    let mut chars = raw.chars().peekable();
    let mut depth = 0;
    while let Some(c) = chars.next() {
        if depth > 0 {
            if c == ')' {
                depth -= 1;
            }
            continue;
        }
        match c {
            '(' => depth += 1,
            ';' | '%' => break,
            c if c.is_whitespace() => {}
            c if c.is_ascii_alphabetic() => {
                let mut num = String::new();
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_digit() || n == '.' || n == '-' || n == '+' || (n.is_whitespace() && num.is_empty()) {
                        if !n.is_whitespace() {
                            num.push(n);
                        }
                        chars.next();
                    } else {
                        break;
                    }
                }
                // "X1.2e-5" as some programs write very small numbers; "X10 E5" is another word
                if !num.is_empty() && chars.peek().is_some_and(|e| matches!(e, 'e' | 'E')) {
                    let mut rest = chars.clone().skip(1).peekable();
                    let sign = rest.next_if(|s| matches!(s, '-' | '+'));
                    let digits: String = std::iter::from_fn(|| rest.next_if(char::is_ascii_digit)).collect();
                    if !digits.is_empty() {
                        chars.by_ref().take(1 + usize::from(sign.is_some()) + digits.len()).for_each(drop);
                        num = format!("{num}e{}{digits}", sign.unwrap_or('+'));
                    }
                }
                let v = num.parse::<f64>().map_err(|_| t!("'{}{}' is not a number", c, num))?;
                out.push((c.to_ascii_uppercase(), v));
            }
            '/' if out.is_empty() => {} // block skip mark
            other => return Err(t!("unexpected character '{}'", other)),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without its M5 the torch would burn across the sheet to the next part.
    #[test]
    fn a_command_that_cannot_be_read_counts_as_lost() {
        let lost = |line: &str| parse("t", &format!("G0 X10 Y10\nM3\nG1 X20 F1200\n{line}\nG0 X90\nM30\n"), Dialect::Generic).lost_moves;
        for line in ["M5 *7", "N40M05#", "G1 #3", "g21 =", "X5 Y?"] {
            assert_eq!(lost(line), 1, "{line}");
        }
        for line in ["M5", "PART #7", "(M5 *7)", "T1 *2"] {
            assert_eq!(lost(line), 0, "{line}");
        }
        assert_eq!(parse("t", "PROGRAM M12 #7\nG0 X10\n", Dialect::Generic).lost_moves, 0, "a title above the program");
    }

    #[test]
    fn small_numbers_with_an_exponent() {
        assert_eq!(words("G1 X1.5e-5 Y-2E1E3").unwrap(), [('G', 1.0), ('X', 1.5e-5), ('Y', -20.0), ('E', 3.0)]);
        assert_eq!(words("X10 E5").unwrap(), [('X', 10.0), ('E', 5.0)]);
    }

    #[test]
    fn generic_without_torch_commands_infers_cuts() {
        let p = parse("t", "G21 G90\nG0 X10 Y10\nG1 X20 F1200\nG2 X30 Y10 I5 J0\nG0 X0 Y0\nM30\n", Dialect::Generic);
        assert_eq!(p.ops[0], Op::Line { to: P::new(10.0, 10.0), kind: Kind::Rapid, feed: None });
        assert_eq!(p.ops[1], Op::TorchOn);
        assert_eq!(p.ops[2], Op::Line { to: P::new(20.0, 10.0), kind: Kind::Cut, feed: Some(1200.0) });
        assert!(matches!(p.ops[3], Op::Arc { center, cw: true, kind: Kind::Cut, .. } if center == P::new(25.0, 10.0)));
        assert_eq!(p.ops[4], Op::TorchOff);
        assert_eq!(p.stats().pierces, 1);
    }

    #[test]
    fn ajan_m7_m8_and_feed_moves_without_torch_are_rapid() {
        let p = parse("t", "N10 G90 G21\nN20 G1 X5 Y5 F800\nN30 M7\nN40 G1 X10 (cut)\nN50 M8\nN60 M30\n", Dialect::Ajan);
        assert_eq!(p.ops[0], Op::Line { to: P::new(5.0, 5.0), kind: Kind::Rapid, feed: Some(800.0) });
        assert_eq!(p.ops[1], Op::TorchOn);
        assert_eq!(p.ops[2], Op::Line { to: P::new(10.0, 5.0), kind: Kind::Cut, feed: Some(800.0) });
        assert_eq!(p.ops[3], Op::TorchOff);
    }

    #[test]
    fn offsets_are_not_moves_and_millisecond_dwell() {
        let p = parse("t", "G21 G90\nG92 X0 Y0\nM3\nG4 P600\nG1 X10 F1000\nG10 L20 P1 X5 Y5\nM5\nG28 X0 Y0\n", Dialect::Generic);
        assert_eq!(p.ops, [Op::TorchOn, Op::Dwell(0.6), Op::Line { to: P::new(10.0, 0.0), kind: Kind::Cut, feed: Some(1000.0) }, Op::TorchOff]);
        assert_eq!(p.warnings.len(), 4, "{:?}", p.warnings);
    }

    #[test]
    fn inch_incremental_and_radius() {
        let p = parse("t", "G20 G91\nG1 X1 F10\nG3 X1 Y1 R1\n", Dialect::Generic);
        let Op::Line { to, feed, .. } = p.ops[1] else { panic!() };
        assert!((to.x - 25.4).abs() < 1e-9 && feed == Some(254.0));
        let Op::Arc { to, center, cw: false, .. } = p.ops[2] else { panic!() };
        assert!(to.near(P::new(50.8, 25.4)));
        assert!(center.near(P::new(25.4, 25.4)), "R>0 short arc: {center:?}");
    }
}
