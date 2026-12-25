//! ESSI (.MPG, .ESSI) reader, written from published documents and from the output of the programs this machine is fed with.
//!
//! Where each rule comes from:
//!
//! - **ISO**: ISO 6582:1983, "Shipbuilding: numerical control of machines, ESSI format", with the clause.
//! - **PHX**: Hypertherm, "EDGE Connect Programmer Reference" 809550, the chapter on ESSI codes.
//! - **FILE**: read off cutting files made with AJANCAM V6 and V9 and SteelsCAM V0.1 (`tests/fixtures`).
//!
//! | Rule | Source |
//! |---|---|
//! | One block per line, ended by LF or CR LF | ISO 4.2, FILE |
//! | A block that starts with a sign is a motion: two words `DX DY` are a line | ISO 3.3, A.3 |
//! | Five words `DX DY XC YC TC` are an arc. `TC` is `+` for counterclockwise and `-` for clockwise | ISO A.4, A.7 |
//! | `TC` is written as the bare sign, and is left out by some programs | FILE |
//! | The centre is measured from the start of the arc: only then are both ends equally far from it | FILE |
//! | Each word is an increment | ISO 3.3 |
//! | A zero may stand as `+-0` | FILE |
//! | The increment is 0.1 mm, with decimals: the standard leaves its size to the machine, the paths fill the `Sheet` only so | FILE |
//! | What follows `#` on a motion is the bevel of the torch, which this machine does not have | FILE |
//! | A block of up to three digits without a sign is a machine function | ISO 3.4.1 |
//! | 3 and 4 enclose text for people | ISO B, PHX |
//! | 5 and 6 switch rapid traverse. Here the tool decides: what is neither cut nor marked is a rapid | ISO B, PHX |
//! | 7 and 8 switch the torch, 9 and 10 the marker | ISO B, PHX |
//! | 39 sets the speed, the value (mm/min) follows on a line of its own | PHX, FILE |
//! | 0, 63 and 64 end the program | PHX (`ESSIProgramTermination`) |
//! | The text block at the top names the sheet: see [`SheetNote`] | FILE |

use crate::program::{Format, Kind, Op, P, Program, Sheet};
use crate::t;
use num_traits::ToPrimitive;
use std::collections::BTreeSet;

/// The increment of the file in millimetres.
const INCREMENT_MM: f64 = 0.1;

pub fn parse(name: &str, text: &str) -> Program {
    let mut reader = Reader { program: Program::new(name, Format::Essi), at: P::default(), cutting: false, marking: false, speed: None, bevel: false, unknown: BTreeSet::new() };
    reader.program.ops.reserve(text.len() / BYTES_PER_OP);
    reader.run(&mut Blocks { rest: text, number: 0 });
    reader.finish()
}

/// Bytes a motion or a switch takes in a file from AJANCAM, counted. Shorter ones only make the list grow once or twice.
const BYTES_PER_OP: usize = 24;

/// The lines of the file with their numbers, without the blanks around them. Empty lines are left out.
#[derive(Clone)]
struct Blocks<'a> {
    rest: &'a str,
    number: usize,
}

impl<'a> Iterator for Blocks<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        while !self.rest.is_empty() {
            let (line, rest) = self.rest.split_once('\n').unwrap_or((self.rest, ""));
            self.rest = rest;
            self.number += 1;
            let line = line.trim();
            if !line.is_empty() {
                return Some((self.number, line));
            }
        }
        None
    }
}

/// State of the machine the program is written for.
struct Reader {
    program: Program,
    /// Where the last motion ended, in mm.
    at: P,
    cutting: bool,
    marking: bool,
    speed: Option<f64>,
    /// The bevel was told about once.
    bevel: bool,
    /// Codes that were told about.
    unknown: BTreeSet<u32>,
}

/// What the machine function leaves the reader to do.
enum Then {
    Next,
    End,
}

impl Reader {
    fn run(&mut self, blocks: &mut Blocks) {
        while let Some((number, block)) = blocks.next() {
            if block.starts_with(['+', '-']) {
                let path = block.split_once('#').map(|(path, _)| path);
                match Motion::read(path.unwrap_or(block)) {
                    Some(m) => self.travel(&m),
                    None => {
                        // The number makes the text unlike any other, so it needs no search among the earlier ones
                        self.program.warnings.push(t!("Line {} could not be read: {}", number, block));
                        self.program.lost_moves += 1;
                    }
                }
                if path.is_some() && !self.bevel {
                    self.bevel = true;
                    self.program.warn_once(t!("The file contains a bevel angle; ignored because this machine has no bevel head."));
                }
            } else if let Ok(code) = block.parse::<u32>() {
                if let Then::End = self.function(code, blocks) {
                    return;
                }
            } else {
                self.program.warnings.push(t!("Line {} not recognised: {}", number, block));
                // Text is harmless, but a damaged number may have been the code that puts the torch out
                self.program.lost_moves += usize::from(!self.program.ops.is_empty() && block.starts_with(|c: char| c.is_ascii_digit()));
            }
        }
    }

    fn function(&mut self, code: u32, blocks: &mut Blocks) -> Then {
        match code {
            0 | 63 | 64 => return Then::End,
            3 => {
                let mut note = SheetNote::default();
                for (_, line) in blocks.by_ref().take_while(|(_, line)| *line != "4") {
                    note.line(line);
                }
                if let Some(sheet) = note.finish() {
                    self.program.sheet = Some(sheet);
                }
            }
            4..=6 => {}
            7 | 8 => self.torch(code == 7),
            9 | 10 => self.marker(code == 9),
            39 => {
                // Without a number on the next line, that line is read as what it is
                let mut after = blocks.clone();
                if let Some(value) = after.next().filter(|(n, _)| *n == blocks.number + 1).and_then(|(_, line)| line.parse().ok()) {
                    self.speed = Some(value);
                    *blocks = after;
                }
            }
            _ => {
                if self.unknown.insert(code) {
                    self.program.warnings.push(t!("ESSI code {} is not supported, ignored.", code));
                }
            }
        }
        Then::Next
    }

    /// A torch that is told twice to fire fires once: it must not pierce again.
    fn torch(&mut self, on: bool) {
        if self.cutting != on {
            self.cutting = on;
            self.program.ops.push(if on { Op::TorchOn } else { Op::TorchOff });
        }
    }

    fn marker(&mut self, on: bool) {
        self.marking = on;
        self.program.ops.push(if on { Op::MarkOn } else { Op::MarkOff });
    }

    fn travel(&mut self, m: &Motion) {
        let start = self.at;
        self.at = start + m.by;
        let kind = match (self.cutting, self.marking) {
            (true, _) => Kind::Cut,
            (false, true) => Kind::Mark,
            (false, false) => Kind::Rapid,
        };
        let feed = self.speed.filter(|_| kind != Kind::Rapid);
        let to = self.at;
        self.program.ops.push(match m.arc {
            Some(Turn { center, cw }) => Op::Arc { to, center: start + center, cw, kind, feed },
            None => Op::Line { to, kind, feed },
        });
    }

    fn finish(mut self) -> Program {
        if self.cutting {
            self.program.ops.push(Op::TorchOff);
            self.program.warn_once(t!("The file ends with the torch on; torch off was added at the end.").to_owned());
        }
        self.program
    }
}

/// A motion block, in mm.
struct Motion {
    by: P,
    arc: Option<Turn>,
}

struct Turn {
    /// From the start of the arc.
    center: P,
    cw: bool,
}

impl Motion {
    fn read(block: &str) -> Option<Self> {
        let mut words = Words { rest: block };
        let by = P::new(words.mm()?, words.mm()?);
        if words.rest.trim_start().is_empty() {
            return Some(Self { by, arc: None });
        }
        let center = P::new(words.mm()?, words.mm()?);
        let cw = match words.rest.trim() {
            "-" => true,
            "+" | "" => false,
            _ => return None,
        };
        Some(Self { by, arc: Some(Turn { center, cw }) })
    }
}

/// The signed words of a block, one after the other.
struct Words<'a> {
    rest: &'a str,
}

impl Words<'_> {
    /// The next word in mm.
    fn mm(&mut self) -> Option<f64> {
        let negative = self.rest.starts_with('-');
        let digits = self.rest.strip_prefix(['+', '-'])?;
        // SteelsCAM V0.1.3 writes a zero that came out negative as "+-0" (FILE). Any other double sign is a broken word.
        let zero = self.rest.strip_prefix("+-0").filter(|after| !after.starts_with(|c: char| c.is_ascii_digit() || c == '.'));
        if let Some(after) = zero {
            self.rest = after;
            return Some(0.0);
        }
        let end = digits.bytes().position(|b| b == b'+' || b == b'-').unwrap_or(digits.len());
        let mm = decimal(digits[..end].trim_ascii_end())? * INCREMENT_MM;
        self.rest = &digits[end..];
        Some(if negative { -mm } else { mm })
    }
}

/// Reads `123.45678`: no sign, no exponent. The numbers of a cutting file have few digits; both the digits and the power of ten
/// are then exact in an `f64`, so one division gives the same nearest value as the general parser, which is several times slower.
fn decimal(text: &str) -> Option<f64> {
    const EXACT: usize = 15;
    const TENS: [f64; EXACT + 1] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15];
    let mut digits = 0u64;
    let mut point = None;
    for (i, b) in text.bytes().enumerate() {
        match b {
            // A number too long for this wraps, and is read by the general parser below
            b'0'..=b'9' => digits = digits.wrapping_mul(10).wrapping_add(u64::from(b - b'0')),
            b'.' if point.is_none() => point = Some(i),
            _ => return None,
        }
    }
    let decimals = point.map_or(0, |i| text.len() - i - 1);
    if text.len() == usize::from(point.is_some()) {
        return None;
    }
    if text.len() > EXACT {
        return text.parse().ok();
    }
    Some(digits.to_f64()? / TENS[decimals])
}

/// The text block the drawing programs put at the top (FILE):
///
/// ```text
/// Steel's CAM V0.1.2    the program
/// Sheet 2000X1000       width and height, mm
/// MildSteel             material
/// 30A                   cutting current
/// +0.5                  thickness, mm (AJANCAM V6 writes it without the sign)
/// +1                    kerf width, mm
/// Repeat by 3 times     only when there is more than one sheet
/// Origin 0|0
/// ```
#[derive(Default)]
struct SheetNote {
    sheet: Option<Sheet>,
    done: bool,
}

impl SheetNote {
    fn line(&mut self, line: &str) {
        let Some(sheet) = &mut self.sheet else {
            let size = line.split_once(' ').filter(|(word, _)| word.eq_ignore_ascii_case("Sheet")).and_then(|(_, size)| size.split_once(['X', 'x']));
            if let Some((Ok(width), Ok(height))) = size.map(|(w, h)| (w.trim().parse(), h.trim().parse())) {
                self.sheet = Some(Sheet { width, height, ..Sheet::default() });
            }
            return;
        };
        if let Some(times) = line.strip_prefix("Repeat by ") {
            sheet.repeat = times.split(' ').next().and_then(|n| n.parse().ok());
            self.done = true;
        } else if line.starts_with("Origin") {
            self.done = true;
        } else if self.done || sheet.thickness.is_some() {
            // What is left is the kerf, which this machine takes from its own settings
        } else if let Ok(number) = line.trim_start_matches('+').parse::<f64>() {
            sheet.thickness = Some(number);
        } else if sheet.material.is_none() && !line.starts_with('+') {
            sheet.material = Some(line.to_owned());
        }
    }

    fn finish(self) -> Option<Sheet> {
        self.sheet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(text: &str) -> Vec<Op> {
        parse("t", text).ops
    }

    fn line(x: f64, y: f64, kind: Kind, feed: Option<f64>) -> Op {
        Op::Line { to: P::new(x, y), kind, feed }
    }

    /// ISO 6582 A.3 and A.4: two words are a line, four and a sign are an arc whose centre is counted from its start.
    #[test]
    fn motions_add_up_in_tenths_of_a_millimetre() {
        let p = parse("t", "5\n+300+40\n6\n7\n+0+500\n-250+250-250+0+\n+250+250+0+250-\n8\n");
        assert_eq!(p.ops[0], line(30.0, 4.0, Kind::Rapid, None));
        assert_eq!(p.ops[2], line(30.0, 54.0, Kind::Cut, None));
        assert_eq!(p.ops[3], Op::Arc { to: P::new(5.0, 79.0), center: P::new(5.0, 54.0), cw: false, kind: Kind::Cut, feed: None });
        assert_eq!(p.ops[4], Op::Arc { to: P::new(30.0, 104.0), center: P::new(5.0, 104.0), cw: true, kind: Kind::Cut, feed: None });
        assert_eq!((p.lost_moves, p.warnings.len()), (0, 0));
        // An arc without the last sign turns like one with "+"
        assert_eq!(ops("+0+20+0+10"), ops("+0+20+0+10+"));
        // Back to the start is a full circle
        assert!((parse("t", "7\n+0+0+300+0-\n8\n").stats().cut_mm - std::f64::consts::TAU * 30.0).abs() < 1e-9);
    }

    #[test]
    fn torch_and_marker() {
        assert_eq!(
            ops("9\n+10+0\n10\n+10+0\n7\n7\n+10+0\n8\n8\n"),
            [Op::MarkOn, line(1.0, 0.0, Kind::Mark, None), Op::MarkOff, line(2.0, 0.0, Kind::Rapid, None), Op::TorchOn, line(3.0, 0.0, Kind::Cut, None), Op::TorchOff]
        );
        let p = parse("t", "7\n+10+0\n");
        assert_eq!((p.ops.last(), p.warnings.len()), (Some(&Op::TorchOff), 1));
    }

    #[test]
    fn speed_belongs_to_cuts_and_marks() {
        let p = ops("39\n1800\n+10+0\n7\n+10+0\n39\n600\n+0+10\n8\n9\n+10+0\n10\n");
        let feeds: Vec<_> = p.iter().filter_map(|o| if let Op::Line { feed, .. } = o { Some(*feed) } else { None }).collect();
        assert_eq!(feeds, [None, Some(1800.0), Some(600.0), Some(600.0)]);
        // No value after 39: the line keeps its own meaning
        assert_eq!(parse("t", "39\n%\n7\n+10+0\n8\n").warnings.len(), 1);
    }

    #[test]
    fn program_ends_at_0_63_and_64() {
        for end in ["0", "63", "64"] {
            assert_eq!(ops(&format!("+10+0\n{end}\n+10+0\n")).len(), 1);
        }
    }

    /// SteelsCAM V0.1.3 writes a negative zero as "+-0". Such files used to be refused as unreadable.
    #[test]
    fn negative_zero() {
        assert_eq!(ops("-2400+-0"), [line(-240.0, 0.0, Kind::Rapid, None)]);
        assert_eq!(ops("+-0-28+14-14+"), ops("+0-28+14-14+"));
        assert_eq!(parse("t", "+-0-28+14-14+").lost_moves, 0);
        for broken in ["+-05+3", "+-0.5+3", "+-5+3", "++0+3", "--0+3"] {
            assert_eq!(parse("t", broken).lost_moves, 1, "{broken}");
        }
    }

    /// A motion that cannot be read is counted, and the job is not cut (`job::check`): the rest of the path would be shifted.
    #[test]
    fn broken_motions_are_counted() {
        for broken in ["+", "+1", "+1+2+3", "+1+2+3+4+5", "+1+x", "+1e2+3", "+inf+1", "+1.2.3+4", "+1 + 2", "#+1+2"] {
            let p = parse("t", &format!("+10+0\n{broken}\n"));
            let motion = broken.starts_with('+');
            assert_eq!((p.ops.len(), p.lost_moves, p.warnings.len()), (1, usize::from(motion), 1), "{broken}");
        }
    }

    /// Without its 8 the torch would burn on to the next part, so the job is not cut.
    #[test]
    fn a_damaged_code_counts_as_lost() {
        let lost = |line: &str| parse("t", &format!("5\n+100+100\n7\n+100+0\n{line}\n+500+0\n")).lost_moves;
        for line in ["8*", "8 x", "8.", "99999999999"] {
            assert_eq!(lost(line), 1, "{line}");
        }
        for line in ["8", "08", "part 8", "%"] {
            assert_eq!(lost(line), 0, "{line}");
        }
        assert_eq!(parse("t", "2 parts\n+100+0\n").lost_moves, 0, "a title above the program");
    }

    #[test]
    fn bevel_is_left_out() {
        let p = parse("t", "7\n+100+0#+45+30\n+100+0#+45+30\n8\n");
        assert_eq!((p.ops, p.warnings.len()), (ops("7\n+100+0\n+100+0\n8\n"), 1));
    }

    #[test]
    fn sheet_note() {
        let sheet = |note: &str| parse("t", &format!("3\n{note}\n4\n+10+0\n")).sheet;
        let whole = Sheet { width: 1250.5, height: 800.0, material: Some("St37".into()), thickness: Some(4.0), repeat: Some(2) };
        assert_eq!(sheet("Some CAM\nSheet 1250.5X800\nSt37\n60A\n+4\n+1.6\nRepeat by 2 times\nOrigin 0|0"), Some(whole.clone()));
        // AJANCAM V6: no signs, and the current is not the thickness
        assert_eq!(sheet("AJANCAM V6\nSheet 1250.5X800\nSt37\n130 AMPER\n12\n2.2"), Some(Sheet { thickness: Some(12.0), repeat: None, ..whole }));
        // No material: neither the thickness nor what follows it stands in for one
        assert_eq!(sheet("Sheet 50X40\n+\n+3\nOrigin 0|0"), Some(Sheet { width: 50.0, height: 40.0, thickness: Some(3.0), ..Sheet::default() }));
        assert_eq!(sheet("part 7"), None);
        // The names of the parts come later in blocks of their own and do not hide the sheet
        assert!(parse("t", "3\nSheet 50X40\n4\n3\nabc\n4\n").sheet.is_some());
    }

    /// The quick way must give the same bits as the general parser.
    #[test]
    fn decimal_equals_the_general_parser() {
        let mut n = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..200_000 {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            let (whole, part) = (n % 10u64.pow((n >> 60) as u32 % 13 + 1), (n >> 20) % 100_000);
            for text in [format!("{whole}.{part:05}"), format!("{whole}"), format!(".{part}"), format!("{whole}.")] {
                assert_eq!(decimal(&text).map(f64::to_bits), text.parse().ok().map(f64::to_bits), "{text}");
            }
        }
        for broken in ["", ".", "1.2.3", "1e5", "nan", "+1", " 1", "ı"] {
            assert_eq!(decimal(broken), None, "{broken}");
        }
    }
}
