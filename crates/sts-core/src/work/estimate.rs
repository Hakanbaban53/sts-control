//! Approximate job time. Each motion is computed with a trapezoidal speed profile that starts and ends at rest
//! (grblHAL does not stop completely at corners, so the real time is a little shorter).

use crate::export::{ExportOptions, MarkMode, after_ignition, pierce_time};
use crate::grbl::positive;
use crate::program::{Kind, Op, P, Program, arc_length};
use crate::t;
use num_traits::ToPrimitive;

/// Top speed of the STS17 (mm/min): used until `$110` has been read.
pub const MAX_RATE: f64 = 4400.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Top speed, mm/min (the smaller of $110/$111).
    pub max_rate: f64,
    /// mm/s² (the smaller of $120/$121).
    pub accel: f64,
}

impl Limits {
    /// From the `$` settings read from the machine; missing ones keep their defaults.
    pub fn from_settings(s: &std::collections::BTreeMap<u32, String>) -> Self {
        let min = |a, b| Some(f64::min(positive(s, a)?, positive(s, b)?));
        let d = Self::default();
        Self { max_rate: min(110, 111).unwrap_or(d.max_rate), accel: min(120, 121).unwrap_or(d.accel) }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_rate: MAX_RATE, accel: 1000.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Estimate {
    pub total_s: f64,
    pub cut_s: f64,
    pub rapid_s: f64,
    pub pierce_s: f64,
}

fn move_time(len: f64, rate_mm_min: f64, accel: f64) -> f64 {
    if len <= 0.0 {
        return 0.0;
    }
    let v = rate_mm_min / 60.0;
    if len >= v * v / accel { len / v + v / accel } else { 2.0 * (len / accel).sqrt() }
}

pub fn estimate(prog: &Program, opt: &ExportOptions, lim: &Limits) -> Estimate {
    let mut e = Estimate::default();
    let mut pos = P::default();
    let marks = opt.mark == MarkMode::Cut;
    for (i, op) in prog.ops.iter().enumerate() {
        let (len, kind, feed) = match *op {
            Op::Line { to, kind, feed } => {
                let l = pos.dist(to);
                pos = to;
                (l, kind, feed)
            }
            Op::Arc { to, center, cw, kind, feed } => {
                let l = arc_length(pos, to, center, cw);
                pos = to;
                (l, kind, feed)
            }
            Op::TorchOn | Op::MarkOn if *op == Op::TorchOn || marks => {
                e.pierce_s += pierce_time(prog, i, opt.pierce_s);
                continue;
            }
            Op::Dwell(_) if after_ignition(prog, i, marks) => continue,
            Op::Dwell(s) => {
                e.pierce_s += s;
                continue;
            }
            _ => continue,
        };
        match kind {
            Kind::Rapid => e.rapid_s += move_time(len, lim.max_rate, lim.accel),
            Kind::Mark if opt.mark == MarkMode::Skip => {}
            _ => e.cut_s += move_time(len, feed.unwrap_or(opt.default_feed).min(lim.max_rate), lim.accel),
        }
    }
    e.total_s = e.cut_s + e.rapid_s + e.pierce_s;
    e
}

/// "1 h 02 min", "3 min 05 s", "12 s"
pub fn human(secs: f64) -> String {
    let s = secs.round().max(0.0).to_u64().unwrap_or(u64::MAX);
    match (s / 3600, (s % 3600) / 60, s % 60) {
        (0, 0, s) => t!("{} s", s),
        (0, m, s) => t!("{} min {} s", m, format!("{s:02}")),
        (h, m, _) => t!("{} h {} min", h, format!("{m:02}")),
    }
}

/// Path length: mm for short pieces, metres for long ones.
pub fn length(mm: f64) -> String {
    if mm < 1000.0 { format!("{mm:.0} mm") } else { format!("{:.1} m", mm / 1000.0) }
}

/// The torch's position in mm. A step of the motors is about 0.004 mm: a third decimal would show 0.001 at the zero just set.
pub fn coord(mm: f64) -> String {
    format!("{:.2}", if mm.abs() < 0.005 { 0.0 } else { mm })
}

/// "812 bytes", "12.4 KB", "1.2 MB".
pub fn size_text(b: u64) -> String {
    match b {
        0..=1023 => t!("{} bytes", b),
        1024..=1_048_575 => format!("{:.1} KB", b as f64 / 1024.0),
        _ => format!("{:.1} MB", b as f64 / 1_048_576.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trapezoid() {
        // 100 mm, 3000 mm/min = 50 mm/s, acceleration 1000: speeding up takes 0.05 s / 1.25 mm
        assert!((move_time(100.0, 3000.0, 1000.0) - 2.05).abs() < 1e-9);
        // a short motion has a triangular profile
        assert!((move_time(1.0, 3000.0, 1000.0) - 2.0 * (0.001f64).sqrt()).abs() < 1e-9);
        assert_eq!(human(3725.0), "1 h 02 min");
        assert_eq!(human(185.0), "3 min 05 s");
    }
}
