//! Turns a program that was read into plain G-code grblHAL understands.
//!
//! The output always has: mm, absolute coordinates, incremental I/J (the only arc form of grbl), torch with M3/M5,
//! pierce delay with G4. Marking is skipped by default because this machine has none.

use crate::program::{Kind, Op, P, Program, arc_sweep};
use num as n;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkMode {
    /// Skip marking paths (the machine has no marking head).
    Skip,
    /// Cut markings with the torch (careful: plasma cuts through the sheet).
    Cut,
}

#[derive(Clone, Debug)]
pub struct ExportOptions {
    /// Wait between the torch firing and the start of motion (seconds). Old firmware: 0.5 s.
    pub pierce_s: f64,
    /// Cutting speed used when the file has none (mm/min).
    pub default_feed: f64,
    pub mark: MarkMode,
    /// Return to X0 Y0 after the job.
    pub return_home: bool,
    /// Dry run: the torch never fires and there is no pierce delay; the machine follows the path at cutting speed.
    pub dry_run: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { pierce_s: 0.5, default_feed: 1000.0, mark: MarkMode::Skip, return_home: false, dry_run: false }
    }
}

/// The first line of a file written by this app starts like this.
pub const OURS: &str = "(STS17 |";

/// Writes a number for G-code: at most 3 decimals, trailing zeros dropped.
pub fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// G-code lines (without line ends).
pub fn to_grbl(prog: &Program, opt: &ExportOptions) -> Vec<String> {
    let marks = opt.mark == MarkMode::Cut;
    let mut out: Vec<String> = Vec::new();
    // grblHAL does not accept brackets inside a comment (error:93), so names are cleaned.
    out.push(format!("{OURS} {} | {})", sanitize(&prog.name), sanitize(&prog.format.to_string())));
    out.push("G21 G90 G17 G94".into());
    out.push("M5".into());

    let mut pos = P::default(); // position of the program
    // Last position sent to the machine. Unknown at first: wherever the torch stands, it goes to the program's start before firing
    let mut machine: Option<P> = None;
    let away = |machine: Option<P>, pos: P| machine.is_none_or(|m| !m.near(pos));
    let mut feed: Option<f64> = None;
    let mut torch = false;

    let emit_feed = |line: &mut String, f: f64, feed: &mut Option<f64>| {
        if *feed != Some(f) {
            let _ = write!(line, " F{}", n(f));
            *feed = Some(f);
        }
    };

    for (i, op) in prog.ops.iter().enumerate() {
        match *op {
            // When markings are cut with the torch they too start with their own pierce and end with the torch going off
            Op::TorchOn | Op::MarkOn if !torch && (*op == Op::TorchOn || marks) => {
                if away(machine, pos) {
                    out.push(format!("G0 X{} Y{}", n(pos.x), n(pos.y)));
                    machine = Some(pos);
                }
                if !opt.dry_run {
                    out.push("M3 S1".into());
                    let pierce = pierce_time(prog, i, opt.pierce_s);
                    if pierce > 0.0 {
                        out.push(format!("G4 P{}", n(pierce)));
                    }
                }
                torch = true;
            }
            Op::TorchOff | Op::MarkOff if torch && (*op == Op::TorchOff || marks) => {
                if !opt.dry_run {
                    out.push("M5".into());
                }
                torch = false;
            }
            // The wait right after the torch fires is the pierce delay, already written above
            Op::Dwell(_) if after_ignition(prog, i, marks) => {}
            Op::Dwell(s) if s > 0.0 && !(opt.dry_run && torch) => out.push(format!("G4 P{}", n(s))),
            Op::Line { to, kind, feed: f } => {
                let skip = kind == Kind::Mark && opt.mark == MarkMode::Skip && !torch;
                if !skip {
                    if kind == Kind::Rapid && !torch {
                        out.push(format!("G0 X{} Y{}", n(to.x), n(to.y)));
                    } else {
                        let mut l = format!("G1 X{} Y{}", n(to.x), n(to.y));
                        emit_feed(&mut l, f.unwrap_or(opt.default_feed), &mut feed);
                        out.push(l);
                    }
                    machine = Some(to);
                }
                pos = to;
            }
            Op::Arc { to, center, cw, kind, feed: f } => {
                let skip = kind == Kind::Mark && opt.mark == MarkMode::Skip && !torch;
                if !skip {
                    if away(machine, pos) {
                        out.push(format!("G0 X{} Y{}", n(pos.x), n(pos.y)));
                    }
                    // A tiny arc whose start and end round to the same point: grblHAL would take it for a full circle
                    // and cut it. It is sent as a straight line.
                    let tiny = n(to.x) == n(pos.x) && n(to.y) == n(pos.y) && arc_sweep(pos, to, center, cw) < std::f64::consts::PI;
                    let mut l = if tiny {
                        format!("G1 X{} Y{}", n(to.x), n(to.y))
                    } else {
                        format!("{} X{} Y{} I{} J{}", if cw { "G2" } else { "G3" }, n(to.x), n(to.y), n(center.x - pos.x), n(center.y - pos.y))
                    };
                    emit_feed(&mut l, f.unwrap_or(opt.default_feed), &mut feed);
                    out.push(l);
                    machine = Some(to);
                }
                pos = to;
            }
            _ => {}
        }
    }
    if torch && !opt.dry_run {
        out.push("M5".into());
    }
    if opt.return_home {
        out.push("G0 X0 Y0".into());
    }
    out.push("M30".into());
    out
}

/// Whether the command at this index comes right after the torch fires (`marks`: markings are cut with the torch).
pub fn after_ignition(prog: &Program, i: usize, marks: bool) -> bool {
    match i.checked_sub(1).and_then(|p| prog.ops.get(p)) {
        Some(Op::TorchOn) => true,
        Some(Op::MarkOn) => marks,
        _ => false,
    }
}

/// Delay of this pierce: the file's own if it has a G4 right after the torch, otherwise the one in the settings.
pub fn pierce_time(prog: &Program, torch_on: usize, default_s: f64) -> f64 {
    match prog.ops.get(torch_on + 1) {
        Some(Op::Dwell(s)) => *s,
        _ => default_s,
    }
}

/// Name for the comment line. grblHAL takes `! ? ~` and bytes above 0x80 as real-time commands even in the middle of a line
/// (such as 0x9E inside the UTF-8 "Ş"), so only plain ASCII is left; the name is kept short.
fn sanitize(s: &str) -> String {
    s.chars()
        .take(48)
        .map(|c| match c {
            'ç' => 'c',
            'Ç' => 'C',
            'ğ' => 'g',
            'Ğ' => 'G',
            'ı' => 'i',
            'İ' => 'I',
            'ö' => 'o',
            'Ö' => 'O',
            'ş' => 's',
            'Ş' => 'S',
            'ü' => 'u',
            'Ü' => 'U',
            '(' | ')' => ' ',
            '!' | '?' | '~' | '$' => '_',
            c if c == ' ' || c.is_ascii_graphic() => c,
            _ => '_',
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::essi;

    #[test]
    fn comment_is_plain_ascii_without_realtime_characters() {
        let p = essi::parse("Şase?ğ!~.mpg", "7\n+10+0\n8\n");
        let head = &to_grbl(&p, &ExportOptions::default())[0];
        assert!(head.is_ascii() && !head.contains(['?', '!', '~']), "{head}");
        assert!(head.contains("Sase_g__.mpg"), "{head}");
    }

    #[test]
    fn file_pierce_delay_replaces_the_setting() {
        let p = crate::gcode::parse("t", "M3\nG4 P1.2\nG1 X10 F1000\nM5\nM3\nG1 X20\nM5\n", crate::gcode::Dialect::Generic);
        let g = to_grbl(&p, &ExportOptions::default());
        let dwell: Vec<_> = g.iter().filter(|l| l.starts_with("G4")).collect();
        assert_eq!(dwell, ["G4 P1.2", "G4 P0.5"], "the delay in the file is not added twice: {g:?}");
        assert!((crate::estimate::estimate(&p, &ExportOptions::default(), &Default::default()).pierce_s - 1.7).abs() < 1e-9);
        assert!(!to_grbl(&p, &ExportOptions { dry_run: true, ..Default::default() }).iter().any(|l| l.starts_with("G4")));
    }

    /// With "Cut markings with the torch" on, the torch must really fire; with it off, the path must be skipped.
    #[test]
    fn marking_with_the_torch_lights_it() {
        let p = essi::parse("t", "5\n+100+100\n9\n+100+0\n10\n7\n+100+0\n8\n");
        let g = to_grbl(&p, &ExportOptions { mark: MarkMode::Cut, ..Default::default() });
        assert_eq!(g[3..], ["G0 X10 Y10", "M3 S1", "G4 P0.5", "G1 X20 Y10 F1000", "M5", "M3 S1", "G4 P0.5", "G1 X30 Y10", "M5", "M30"]);
        let g = to_grbl(&p, &ExportOptions::default());
        assert_eq!(g.iter().filter(|l| *l == "M3 S1").count(), 1);
    }

    #[test]
    fn microscopic_arc_does_not_become_a_full_circle() {
        let mut p = Program::new("t", crate::Format::GCode);
        let (s, c) = 0.00002f64.sin_cos();
        p.ops = vec![Op::TorchOn, Op::Arc { to: P::new(10.0 * c - 10.0, 10.0 * s), center: P::new(-10.0, 0.0), cw: false, kind: Kind::Cut, feed: None }, Op::TorchOff];
        let g = to_grbl(&p, &ExportOptions::default());
        assert!(!g.iter().any(|l| l.starts_with("G3")), "{g:?}");
    }

    #[test]
    fn dry_run_never_lights_the_torch() {
        let p = essi::parse("t", "5\n+50+50\n6\n7\n+100+0\n+0+0+0+50+\n8\n");
        let g = to_grbl(&p, &ExportOptions { dry_run: true, ..Default::default() });
        assert!(!g.iter().any(|l| l == "M3 S1" || l.starts_with("G4")), "{g:?}");
        assert!(g.iter().any(|l| l.starts_with("G1 X15 Y5")), "the path is still followed at cutting speed: {g:?}");
        assert!(g.iter().any(|l| l.starts_with("G3")));
    }

    #[test]
    fn comment_has_no_nested_parentheses() {
        let p = essi::parse("a(1).mpg", "7\n+10+0\n8\n");
        let head = &to_grbl(&p, &ExportOptions::default())[0];
        assert_eq!(head.matches('(').count(), 1, "{head}");
        assert_eq!(head.matches(')').count(), 1, "{head}");
    }

    #[test]
    fn essi_to_grbl() {
        let p = essi::parse("part", "39\n1600\n5\n+1200+1600\n6\n7\n+0+0+450+0-\n8\n9\n+100+0\n10\n7\n+10+0\n8\n");
        let g = to_grbl(&p, &ExportOptions::default());
        assert_eq!(
            g[1..],
            [
                "G21 G90 G17 G94",
                "M5",
                "G0 X120 Y160",
                "M3 S1",
                "G4 P0.5",
                "G2 X120 Y160 I45 J0 F1600",
                "M5",
                // the marking was skipped, and the torch goes to its new place before firing
                "G0 X130 Y160",
                "M3 S1",
                "G4 P0.5",
                "G1 X131 Y160",
                "M5",
                "M30"
            ]
        );
    }
}
