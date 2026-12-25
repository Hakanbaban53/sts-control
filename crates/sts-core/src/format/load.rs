//! Opens a cutting file: which format it is comes from the extension and, where that says too little, from the first lines.

use crate::essi;
use crate::gcode::{self, Dialect};
use crate::program::{Format, Program};
use crate::t;
use std::borrow::Cow;

/// Supported extensions (used in the file picker).
pub const EXTENSIONS: &[&str] = &["mpg", "essi", "cam", "nc", "gcode", "ngc", "tap", "txt"];

pub fn load(name: &str, bytes: &[u8]) -> Program {
    let mut p = parse(name, bytes);
    p.explicit_start();
    p.repair_arcs();
    p
}

fn parse(name: &str, bytes: &[u8]) -> Program {
    let text = decode(bytes);
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "dxf" => {
            let mut p = Program::new(name, Format::Essi);
            p.warnings.push(t!("A DXF is a drawing, not a cutting path: open it in SteelsCAM and save it as MPG.").into());
            p
        }
        "mpg" | "essi" => essi::parse(name, &text),
        "cam" => gcode::parse(name, &text, Dialect::Ajan),
        "gcode" | "ngc" | "tap" => gcode::parse(name, &text, Dialect::Generic),
        // Programs of every kind write .nc and .txt, ESSI among them
        _ if !is_gcode(&text) => essi::parse(name, &text),
        "nc" => gcode::parse(name, &text, torch_dialect(&text)),
        _ => gcode::parse(name, &text, Dialect::Generic),
    }
}

/// UTF-8, or else Windows-1254, which Turkish Windows programs write. The code page has the letters of Latin-1 at the same
/// numbers but for six (Unicode, CP1254.TXT).
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    let letter = |&b: &u8| match b {
        0xD0 => 'Ğ',
        0xDD => 'İ',
        0xDE => 'Ş',
        0xF0 => 'ğ',
        0xFD => 'ı',
        0xFE => 'ş',
        _ => char::from(b),
    };
    std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(letter).collect(), Cow::Borrowed)
}

/// G-code is made of words, a letter and its number. An ESSI line is a bare number or a motion that starts with a sign, and text
/// only stands between the lines 3 and 4: a steel like "G40" or a part named "X9+rTw" there says nothing.
fn is_gcode(text: &str) -> bool {
    let mut note = false;
    for line in text.lines().map(str::trim) {
        match line {
            "3" => note = true,
            "4" => note = false,
            _ if note => {}
            _ if line.starts_with(['+', '-']) => return false,
            _ if has_gcode_word(line) => return true,
            _ => {}
        }
    }
    false
}

fn has_gcode_word(line: &str) -> bool {
    // A line may start with "/" (skip it when the switch is on) or with a bare line number
    let words = gcode::words(line.trim_start_matches(|c: char| c == '/' || c.is_ascii_digit()));
    words.is_ok_and(|w| w.iter().any(|(letter, _)| "GMXY".contains(*letter)))
}

/// Which M codes fire the torch in this `.nc`: AJAN has M7 and M8 for it, others and our own files on the SD card M3 and M5.
fn torch_dialect(text: &str) -> Dialect {
    let (mut ajan, mut spindle) = (false, false);
    for code in text.lines().flat_map(gcode::m_codes) {
        ajan |= matches!(code, 7 | 8);
        spindle |= matches!(code, 3 | 4);
    }
    if spindle && !ajan { Dialect::Generic } else { Dialect::Ajan }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{Format, P};
    use num_traits::ToPrimitive;
    #[test]
    fn nc_from_other_programs_uses_m3_m5() {
        // Approaching with G1 and the torch off must not count as cutting (resume files do this too)
        let p = load("a.NC", b"G21 G90\nG1 X10 F1000\nM3 S1\nG4 P0.5\nG1 X20\nM5\nM30\n");
        assert_eq!(p.format, Format::GCode);
        assert!((p.stats().cut_mm - 10.0).abs() < 1e-9, "{:?}", p.ops);
        assert_eq!(load("a.NC", b"N1 G0 X1\nM7\nG1 X5\nM8\n").format, Format::AjanGCode);
        // The material name in an ESSI header is not taken for G-code
        assert_eq!(load("a.nc", b"3\nSheet 600X400\nMildSteel\n4\n7\n+10+0\n8\n").format, Format::Essi);
    }

    /// MPG arcs rounded to 0.1 mm: brought to a form that passes grblHAL's radius check.
    #[test]
    fn rounded_essi_arcs_are_accepted_by_grblhal() {
        let mut worst_before = 0.0f64;
        for deg in (5..=355).step_by(7) {
            for r in [2.0f64, 5.0, 12.5, 40.0, 250.0] {
                for start in [0.3f64, 1.1, 2.9, 4.4] {
                    let a = f64::from(deg).to_radians();
                    let t = |v: f64| (v * 10.0).round().to_i64().unwrap_or(i64::MAX);
                    let (dx, dy) = (r * ((start + a).cos() - start.cos()), r * ((start + a).sin() - start.sin()));
                    let text = format!("7\n{:+}{:+}{:+}{:+}+\n8\n", t(dx), t(dy), t(-r * start.cos()), t(-r * start.sin()));
                    let raw = parse("a.mpg", text.as_bytes());
                    let fixed = load("a.mpg", text.as_bytes());
                    let Some(crate::Op::Arc { to, center, .. }) = raw.ops.get(1).cloned() else { panic!("{text}") };
                    worst_before = worst_before.max((center.dist(P::default()) - center.dist(to)).abs());
                    // The lines sent (3 decimals) are checked with grblHAL's own calculation
                    let g = crate::export::to_grbl(&fixed, &crate::ExportOptions::default());
                    let mut pos = P::default();
                    for l in g.iter().filter(|l| l.starts_with("G1") || l.starts_with("G3")) {
                        let w = |k: char| l.split(' ').find_map(|x| x.strip_prefix(k)).and_then(|v| v.parse::<f64>().ok());
                        let end = P::new(w('X').unwrap(), w('Y').unwrap());
                        if l.starts_with("G3") {
                            let c = pos + P::new(w('I').unwrap(), w('J').unwrap());
                            assert!(crate::program::arc_ok(pos, end, c), "r={r} {deg}°: {l}");
                        }
                        pos = end;
                    }
                    assert!(pos.dist(to) < 1e-3, "the end point must not change");
                    let (a, b) = (raw.stats().cut_mm, fixed.stats().cut_mm);
                    assert!((a - b).abs() < 0.6, "the length must be kept: r={r} {deg}° {a} {b}");
                }
            }
        }
        assert!(worst_before > 0.05, "the test must really produce bad arcs: {worst_before}");
    }

    /// Wherever the torch stands, it goes to the start of the cut with the torch off before firing. "G0 X0 Y0" used to be
    /// dropped as unnecessary, and the cut started from wherever the torch had been jogged to.
    #[test]
    fn torch_goes_to_the_start_before_firing() {
        let body = "M3 S1\nG1 X100 F1500\nG1 Y100\nM5\nM30\n";
        let cases = [
            ("a.nc", format!("G21 G90\nG0 X0 Y0\n{body}")),
            ("a.nc", format!("G21 G90\n{body}")),
            ("a.nc", format!("G21 G90\nG0 X0\n{body}")),
            ("a.nc", format!("G21 G91\nG0 X0 Y0\n{body}")),
            ("a.cam", "G90\nG0 X0 Y0\nM7\nG1 X100\nM8\n".into()),
            ("a.mpg", "7\n+1000+0\n8\n".into()),
            ("a.gcode", "G1 X100 F1000\n".into()),
        ];
        for (name, text) in cases {
            let p = load(name, text.as_bytes());
            let plate = crate::job::Transform { rotate_deg: 90.0, offset: P::new(50.0, 20.0), ..Default::default() };
            for (p, start) in [(p.clone(), "G0 X0 Y0"), (p.transformed(&plate), "G0 X50 Y20")] {
                let g = crate::export::to_grbl(&p, &crate::ExportOptions::default());
                let fire = g.iter().position(|l| l.starts_with("M3")).unwrap();
                assert_eq!(g[..fire].iter().rfind(|l| l.starts_with('G') && l.contains('X')).map(String::as_str), Some(start), "{text}: {g:?}");
            }
        }
    }

    #[test]
    fn detect() {
        assert_eq!(load("a.MPG", b"5\n+10+0\n").format, Format::Essi);
        assert_eq!(load("a.NC", b"5\n+10+0\n").format, Format::Essi);
        assert_eq!(load("a.NC", b"N1 G0 X1\n").format, Format::AjanGCode);
        assert_eq!(load("a.CAM", b"G0 X1\n").format, Format::AjanGCode);
        assert_eq!(load("a.gcode", b"G0 X1\n").format, Format::GCode);
        // Text between 3 and 4 can look like a word of G-code: a steel, or the made-up name of a part
        assert_eq!(load("a.nc", b"3\nSheet 600X400\nG40\n4\n3\nX9+rTw\n4\n7\n+10+0\n8\n").format, Format::Essi);
        assert_eq!(load("a.txt", b"%\n(plate 3)\n/N10 G21\nG0 X1\n").format, Format::GCode);
        assert_eq!(load("a.txt", b"%\n1000\nG0 X1\n").format, Format::GCode);
        assert_eq!(load("a.txt", b"").format, Format::Essi);
    }
}
