//! Job journal: while cutting, the place reached is written to disk. Even if the app crashes, the connection breaks or
//! the power fails, the job can be resumed at the same place when the file is opened again.
//!
//! The format is plain text with `key=value` lines (readable by people, robust between versions).
//! The place is one number, how far along the cutting path the torch has got; the running job follows it from report to report.

use crate::job::{CutIndex, Transform};
use crate::program::P;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Journal {
    /// Path of the source file (on a computer) or its name.
    pub file: String,
    /// FNV-1a digest of the source file, so that it is not mixed up with another one.
    pub hash: u64,
    pub job: String,
    /// How far along the cutting path it has been cut (mm).
    pub cut_mm: f64,
    /// Where the torch stands after the whole job; none once the app has seen the job end or stop.
    pub end: Option<P>,
    pub plate: Vec<P>,
    /// Job zero in machine coordinates while it was cut; none if the board has lost its position since.
    pub zero: Option<P>,
    pub part: Transform,
    /// Whether the marking was cut too: the place along the path counts it or not. None in a journal of an older version.
    pub marks: Option<bool>,
    /// Whether the job ran to the end.
    pub done: bool,
    /// Whether the job is cut from the SD card.
    pub sd: bool,
    /// End of the contour the torch is burning on (not written to disk).
    pub burning_to: Option<f64>,
    /// It went on for a while when nobody was connected; the place is where the torch stood afterwards (not written to disk).
    pub unseen: bool,
}

pub fn fnv64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn pt(p: P) -> String {
    format!("{},{}", p.x, p.y)
}

fn parse_pt(s: &str) -> Option<P> {
    let (x, y) = s.split_once(',')?;
    Some(P::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
}

impl Journal {
    pub fn to_text(&self) -> String {
        let mut s = String::from("# Steel's Plazma ST-S job journal\n");
        let mut kv = |k: &str, v: String| s.push_str(&format!("{k}={v}\n"));
        kv("file", self.file.replace('\n', " "));
        kv("digest", format!("{:016x}", self.hash));
        kv("job", self.job.replace('\n', " "));
        kv("cut_mm", self.cut_mm.to_string());
        kv("end", self.end.map(pt).unwrap_or_default());
        kv("plate", self.plate.iter().map(|p| pt(*p)).collect::<Vec<_>>().join(";"));
        kv("zero", self.zero.map(pt).unwrap_or_default());
        let t = &self.part;
        kv("placement", format!("{},{},{},{},{}", u8::from(t.mirror_x), u8::from(t.mirror_y), t.rotate_deg, t.offset.x, t.offset.y));
        kv("marks", self.marks.map(|m| u8::from(m).to_string()).unwrap_or_default());
        kv("done", u8::from(self.done).to_string());
        kv("sd", u8::from(self.sd).to_string());
        s
    }

    pub fn from_text(text: &str) -> Option<Journal> {
        let mut j = Journal::default();
        let mut seen = false;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            seen = true;
            match k.trim() {
                "file" => j.file = v.into(),
                "digest" => j.hash = u64::from_str_radix(v.trim(), 16).ok()?,
                "job" => j.job = v.into(),
                "cut_mm" => j.cut_mm = v.trim().parse().ok()?,
                "end" => j.end = parse_pt(v),
                "zero" => j.zero = parse_pt(v),
                "plate" => j.plate = v.split(';').filter_map(parse_pt).collect(),
                "placement" => {
                    let f: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if let [mx, my, r, ox, oy] = f[..] {
                        j.part = Transform { mirror_x: mx != 0.0, mirror_y: my != 0.0, rotate_deg: r, offset: P::new(ox, oy) };
                    }
                }
                "marks" => j.marks = Some(v.trim()).filter(|v| !v.is_empty()).map(|v| v == "1"),
                "done" => j.done = v.trim() == "1",
                "sd" => j.sd = v.trim() == "1",
                _ => {}
            }
        }
        seen.then_some(j)
    }

    /// A status report of the running job: follows the torch along the path.
    pub fn seen(&mut self, ix: &CutIndex, p: P, torch: bool) {
        if torch {
            self.cut_mm = ix.follow(p, self.cut_mm).unwrap_or(self.cut_mm);
            if self.burning_to.is_none_or(|end| self.cut_mm > end) {
                self.burning_to = Some(ix.contour_end(self.cut_mm));
            }
        } else if let Some(end) = self.burning_to
            && ix.is_off(p, self.cut_mm, end)
        {
            self.burning_to = None; // off the path with the torch out: the contour is finished, also the bit since the last report
            self.cut_mm = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::essi;

    fn part() -> crate::Program {
        // 10×10 square from (5,5), then a circle with r=5 starting at (35,5)
        essi::parse("t", "5\n+50+50\n6\n7\n+100+0\n+0+100\n-100+0\n+0-100\n8\n5\n+300+0\n6\n7\n+0+0+0+50+\n8\n")
    }

    #[test]
    fn text_roundtrip() {
        let j = Journal {
            file: "/home/me/flange.mpg".into(),
            hash: fnv64(b"abc"),
            job: "flange.mpg".into(),
            cut_mm: 812.25,
            end: Some(P::new(-3.5, 40.0)),
            plate: vec![P::new(60.0, 40.0), P::new(980.0, 72.0)],
            zero: Some(P::new(12.5, -3.0)),
            part: Transform { mirror_x: true, mirror_y: false, rotate_deg: 90.0, offset: P::new(5.0, 6.0) },
            marks: Some(true),
            done: false,
            sd: true,
            burning_to: None,
            unseen: false,
        };
        let back = Journal::from_text(&j.to_text()).unwrap();
        assert_eq!(back, j);
        assert_eq!(fnv64(b"abc"), 0xe71fa2190541574b);
        assert!(Journal::from_text("random text").is_none());
    }

    #[test]
    fn the_place_goes_on_with_the_torch_and_never_jumps_ahead() {
        let ix = CutIndex::new(&part(), false);
        let mut j = Journal::default();
        let mut at = |x: f64, y: f64, torch: bool| {
            j.seen(&ix, P::new(x, y), torch);
            j.cut_mm
        };
        assert_eq!(at(0.0, 0.0, false), 0.0, "on the way to the first pierce");
        assert!(at(5.002, 4.997, true) < 0.01, "piercing: the end of the square is at the same place");
        assert!((at(12.0, 15.0, true) - 23.0).abs() < 0.01);
        assert!((at(12.0, 15.0, false) - 23.0).abs() < 0.01, "the torch is out during a hold");
        assert!((at(5.0, 9.0, true) - 36.0).abs() < 0.01);
        assert_eq!(at(20.0, 5.0, false), 40.0, "on the way to the circle: the square is finished");
        assert_eq!(at(500.0, 500.0, true), 40.0, "a place off the path says nothing");
        assert!((at(35.0, 5.0, true) - 40.0).abs() < 0.01);
    }
}
