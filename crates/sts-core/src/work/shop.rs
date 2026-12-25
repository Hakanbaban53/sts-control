//! Workshop notebook: consumable counters and the cutting table.
//!
//! - [`Counters`]: number of pierces, arc time, distance cut. The life of electrodes and nozzles is measured in pierces;
//!   counterpart of the "cutting time" counter in AJAN.
//! - [`CutRow`]: cutting speed and pierce delay by material and thickness. When the material and thickness in the file
//!   header match the table the settings are suggested by themselves. Values are entered from the plasma source's own
//!   cutting table; the app does not make any up.

use crate::program::P;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Counters {
    /// How many times the torch has fired.
    pub pierces: u64,
    /// Total time the torch has been burning (seconds).
    pub arc_s: f64,
    /// Distance travelled with the torch burning (mm).
    pub cut_mm: f64,
    /// Number of jobs run to the end.
    pub jobs: u64,
}

/// The status report the counters look at.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub torch: bool,
    pub pos: P,
    pub at: f64,
}

impl Counters {
    /// Called on every status report with the previous one. No time is added for the first report after a lost connection.
    pub fn observe(&mut self, last: Option<Sample>, now: Sample) {
        if !now.torch {
            return;
        }
        match last.filter(|l| l.torch) {
            None => self.pierces += 1,
            Some(l) => {
                let dt = now.at - l.at;
                if (0.0..2.0).contains(&dt) {
                    self.arc_s += dt;
                }
                self.cut_mm += l.pos.dist(now.pos);
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CutRow {
    pub material: String,
    /// mm
    pub thickness: f64,
    /// Current selected on the plasma source (A). For information, the machine does not set it.
    pub amps: f64,
    /// mm/dk
    pub feed: f64,
    /// saniye
    pub pierce_s: f64,
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// The row that matches the material and thickness of the file. The thickness must be equal within 0.05 mm; the material
/// matches if one name contains the other, ignoring case and spaces. If the material is unknown
/// only the thickness is used, and only if a single row matches.
pub fn find_row(rows: &[CutRow], material: Option<&str>, thickness: Option<f64>) -> Option<usize> {
    let t = thickness?;
    let same_t: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| (r.thickness - t).abs() < 0.05).map(|(i, _)| i).collect();
    match material.map(norm).filter(|m| !m.is_empty()) {
        Some(m) => same_t.into_iter().find(|&i| {
            let r = norm(&rows[i].material);
            !r.is_empty() && (r.contains(&m) || m.contains(&r))
        }),
        None if same_t.len() == 1 => Some(same_t[0]),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_count_pierces_time_and_distance() {
        let mut c = Counters::default();
        let mut last = None;
        // The last step comes after a lost connection: no time is added
        for (torch, x, y, at) in [(false, 0.0, 0.0, 0.0), (true, 0.0, 0.0, 0.1), (true, 3.0, 4.0, 0.6), (false, 3.0, 4.0, 0.7), (true, 3.0, 4.0, 0.8), (true, 3.0, 5.0, 10.0)] {
            let now = Sample { torch, pos: P::new(x, y), at };
            c.observe(last.replace(now), now);
        }
        assert_eq!(c.pierces, 2);
        assert!((c.arc_s - 0.5).abs() < 1e-9, "{}", c.arc_s);
        assert!((c.cut_mm - 6.0).abs() < 1e-9);
    }

    #[test]
    fn cut_chart_matches_material_and_thickness() {
        let rows = vec![
            CutRow { material: "Mild Steel".into(), thickness: 3.0, amps: 45.0, feed: 2200.0, pierce_s: 0.4 },
            CutRow { material: "Stainless".into(), thickness: 3.0, amps: 45.0, feed: 1800.0, pierce_s: 0.5 },
            CutRow { material: "Mild Steel".into(), thickness: 6.0, amps: 65.0, feed: 1400.0, pierce_s: 0.8 },
        ];
        assert_eq!(find_row(&rows, Some("MildSteel"), Some(6.0)), Some(2));
        assert_eq!(find_row(&rows, Some("stainless"), Some(3.0)), Some(1));
        assert_eq!(find_row(&rows, None, Some(6.0)), Some(2), "a single row matches");
        assert_eq!(find_row(&rows, None, Some(3.0)), None, "two rows match, none is chosen");
        assert_eq!(find_row(&rows, Some("Aluminium"), Some(3.0)), None);
        assert_eq!(find_row(&rows, Some("MildSteel"), None), None);
    }
}
