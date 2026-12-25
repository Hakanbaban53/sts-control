//! What a cut part does once it comes loose: rests on the slats, drops between them, or topples over the one slat
//! under it and slides down beside it. Seen from the side: the machine's x and the height, in mm. Only for the picture.

use crate::spec::{Slats, Spec};
use std::f64::consts::PI;

const GRAVITY: f64 = 9810.0;
/// Tilt of a part toppling off a slat: this steep it passes between two slats.
const STEEP: f64 = 70.0 * PI / 180.0;
const TOPPLE_S: f64 = 0.35;
const SETTLE_S: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fall {
    Stays,
    Straight {
        depth: f64,
    },
    /// `dir`: the heavy side, +1 or -1. `arm`: from the edge of the slat to the middle of the part; `half`: half its width.
    Topples {
        dir: f64,
        arm: f64,
        half: f64,
        depth: f64,
    },
}

/// Middle of the underside of the part, relative to where it started.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rest {
    pub x: f64,
    pub z: f64,
    /// Around the machine's y axis (rad), positive: the +x side is lower.
    pub tilt: f64,
    /// Wobble while dropping straight (rad).
    pub wobble: f64,
}

impl Fall {
    /// `left`, `right`: x range of the part on the machine.
    pub fn new(left: f64, right: f64, thickness: f64, t: &Spec) -> Self {
        let (middle, half) = ((left + right) / 2.0, (right - left) / 2.0);
        let g = &t.chassis.slats;
        let depth = if t.chassis.tank > 0.0 { t.chassis.tank } else { t.chassis.table_z - t.sheet.thickness };
        let fits = 2.0 * half * STEEP.cos() + thickness * STEEP.sin() < g.gap - Slats::WIDTH && 2.0 * half * STEEP.sin() < depth - g.height;
        let under: Vec<f64> = g.slats_at(right + Slats::WIDTH / 2.0).filter(|l| l + Slats::WIDTH / 2.0 > left).collect();
        let Some(l) = under.iter().copied().min_by(|a, b| (a - middle).abs().total_cmp(&(b - middle).abs())) else { return Fall::Straight { depth } };
        let arm = (middle - l).abs() - Slats::WIDTH / 2.0;
        // Balanced if its middle is between two slats or right on top of one; if an end reaches the next slat it leans on that too
        if !fits || arm <= 0.0 || arm + half > g.gap - Slats::WIDTH - 1.0 || (under[0] <= middle && middle <= under[under.len() - 1]) {
            return Fall::Stays;
        }
        Fall::Topples { dir: (middle - l).signum(), arm, half, depth }
    }

    /// When it hits the bottom (s after it came loose); never if it stays on the slats.
    pub fn lands_after(&self) -> Option<f64> {
        let drop_s = |h: f64| (2.0 * h / GRAVITY).sqrt();
        match *self {
            Fall::Stays => None,
            Fall::Straight { depth } => Some(drop_s(depth)),
            Fall::Topples { half, depth, .. } => Some(TOPPLE_S + drop_s(depth - 2.0 * half * STEEP.sin())),
        }
    }

    /// `s` seconds after it came loose.
    pub fn rest_at(&self, s: f64) -> Rest {
        match *self {
            Fall::Stays => Rest::default(),
            Fall::Straight { depth } => {
                let o = self.lands_after().map_or(1.0, |last| (s / last).min(1.0));
                Rest { z: -depth * o * o, wobble: 0.35 * (o * PI).sin(), ..Default::default() }
            }
            Fall::Topples { dir, arm, half, depth } => {
                let start = -half * STEEP.sin();
                let drop_s = self.lands_after().map_or(0.0, |last| last - TOPPLE_S);
                let (x, z, tilt) = if s < TOPPLE_S {
                    // Turns on the edge of the slat, sliding as it gets steeper until its end reaches the edge
                    let o = (s / TOPPLE_S).powi(2);
                    let (e, r) = (STEEP * o, arm + (half - arm) * o.powi(3));
                    (r * e.cos(), -r * e.sin(), e)
                } else if s < TOPPLE_S + drop_s {
                    (half * STEEP.cos(), start - GRAVITY * (s - TOPPLE_S).powi(2) / 2.0, STEEP)
                } else {
                    // The lower end is on the bottom, the top falls over and it lies flat
                    let e = STEEP * (1.0 - ((s - TOPPLE_S - drop_s) / SETTLE_S).min(1.0).powi(2));
                    (half * (2.0 * STEEP.cos() - e.cos()), -depth + half * e.sin(), e)
                };
                Rest { x: dir * (x - arm), z, tilt: dir * tilt, wobble: 0.0 }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The section of the part never enters a slat, never goes below the bottom, and ends up flat.
    #[test]
    fn a_part_never_passes_through_a_slat() {
        let t = Spec::cldmstr1();
        let depth = t.chassis.tank;
        for (left, right) in [(28.0, 63.0), (35.0, 70.0), (49.0, 84.0), (15.5, 71.5), (5.0, 102.0), (55.0, 105.0)] {
            let d = Fall::new(left, right, 6.0, &t);
            assert!(!matches!(d, Fall::Stays), "{left}..{right}");
            for ms in 0..1500 {
                let p = d.rest_at(ms as f64 / 1000.0);
                let (sine, cs) = p.tilt.sin_cos();
                for i in 0..=200 {
                    let u = (right - left) * (i as f64 / 200.0 - 0.5);
                    for k in [0.0, 6.0] {
                        let (x, z) = ((left + right) / 2.0 + p.x + u * cs + k * sine, p.z - u * sine + k * cs);
                        let clamp_in = t.chassis.slats.slats_at(300.0).any(|l| (x - l).abs() < Slats::WIDTH / 2.0 - 0.01 && z < -0.01 && z > -t.chassis.slats.height);
                        assert!(!clamp_in && z > -depth - 0.01, "{left}..{right} {ms} ms: x {x:.1} z {z:.1} {p:?}");
                    }
                }
            }
            let last = d.rest_at(9.0);
            assert!((last.z + depth).abs() < 1e-6 && last.tilt.abs() < 1e-9 && last.wobble.abs() < 1e-9, "{last:?}");
        }
    }

    #[test]
    fn a_part_resting_on_two_slats_stays() {
        let t = Spec::cldmstr1();
        assert_eq!(Fall::new(30.0, 130.0, 6.0, &t), Fall::Stays);
        assert_eq!(Fall::new(30.0, 70.0, 6.0, &t), Fall::Stays, "balanced right on top of a slat");
        assert_eq!(Fall::new(55.0, 105.0, 6.0, &t), Fall::Straight { depth: t.chassis.tank });
    }
}
