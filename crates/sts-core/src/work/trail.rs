//! The trail: places passed with the torch burning. The interface draws it.

use crate::controller::Track;
use crate::job::CutIndex;
use crate::program::{P, Program};
use num_traits::ToPrimitive;

/// Each time the torch fires is a separate piece.
#[derive(Clone, Debug, Default)]
pub struct Trail {
    segs: Vec<Vec<P>>,
    was_on: bool,
    /// Where the torch was seen to go out while the machine stood: a pause.
    out_at: Option<P>,
    /// Speed in the last report.
    feed: f64,
    /// The board lost its position since: the pieces are right relative to the zero that will be set again.
    adrift: bool,
}

impl Trail {
    pub fn segments(&self) -> &[Vec<P>] {
        &self.segs
    }
    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }
    pub fn clear(&mut self) {
        self.go_on(None, 0.0);
    }
    /// A job that goes on from `d` mm: what was cut before is shown as cut.
    pub fn go_on(&mut self, job: Option<(&Program, &CutIndex)>, d: f64) {
        self.segs = job.map(|(prog, ix)| ix.first(prog, d)).unwrap_or_default();
        self.pause();
        self.adrift = false;
    }
    /// Nobody was watching for a while: the way until the next report is not known.
    pub fn pause(&mut self) {
        self.was_on = false;
        self.out_at = None;
    }
    pub fn position_lost(&mut self) {
        self.adrift = true;
    }
    /// The job zero was moved: what was cut stays where it is on the sheet.
    pub fn shift(&mut self, by: P) {
        if self.adrift || self.segs.is_empty() {
            return;
        }
        self.segs.iter_mut().flatten().for_each(|p| *p = *p + by);
    }

    /// Position from a status report. `job`: the job on screen; the way between two reports is filled in from its path. Without it they
    /// are joined by a straight line, but only if they are so close in time that the line is about where the torch went.
    pub fn add(&mut self, t: &Track, job: Option<(&Program, &CutIndex)>) {
        let (p, torch) = (t.pos, t.torch);
        let mut last = self.segs.last().and_then(|s| s.last()).copied().filter(|_| self.was_on);
        let (way, over) = match (last, job) {
            (Some(from), Some((prog, ix))) if !torch || from.dist(p) > 0.2 => between(ix, prog, from, p, torch),
            _ => (Vec::new(), false),
        };
        let feed = t.feed.max(std::mem::replace(&mut self.feed, t.feed));
        let guess = way.is_empty() && !over;
        if guess && last.is_some_and(|from| from.dist(p) > (feed / 60.0 * MISSED_S).max(5.0)) {
            last = None;
        }
        if let Some(seg) = self.segs.last_mut() {
            way.into_iter().for_each(|q| add_trail(seg, q));
        }
        if torch {
            if last.is_none() || over {
                let before = self.out_at.take();
                self.segs.push(job.filter(|_| last.is_none()).map(|(prog, ix)| beginning(ix, prog, before, p)).unwrap_or_default());
            }
            if let Some(seg) = self.segs.last_mut() {
                add_trail(seg, p);
                if guess {
                    corner(seg, feed / 60.0 * BETWEEN_S + 1.0);
                }
            }
        } else if let Some(seg) = self.segs.last_mut().filter(|_| guess && last.is_some() && t.feed == 0.0) {
            add_trail(seg, p); // it stands where the torch went out
            self.out_at = Some(p);
        }
        self.was_on = torch;
    }
}

/// The way the machine went between two status reports (0.1 s), and whether a contour ended on it. If both are on the cutting path
/// the points in between are taken from the path, so small circles do not look angular and no contour ends short.
fn between(ix: &CutIndex, prog: &Program, a: P, b: P, torch: bool) -> (Vec<P>, bool) {
    let none = (Vec::new(), false);
    let (Some((d0, e0)), Some((d1, e1))) = (ix.nearest(a), ix.nearest(b)) else { return none };
    if e0 > 0.3 {
        return none;
    }
    let (here, end) = (ix.contour_of(d0), ix.contour_end(d0));
    let over = if torch { e1 < 0.3 && ix.contour_of(d1) == here + 1 } else { end - d0 < END_MM && ix.is_off(b, d0, (end - 0.5).max(d0)) };
    let gap = if over { end - d0 } else { d1 - d0 };
    if !over && (!torch || e1 > 0.3 || gap < 0.4 || gap > 2.0 * a.dist(b) + 1.0 || ix.contour_of(d1) != here) {
        return none;
    }
    let n = (gap / 0.3).clamp(1.0, 60.0).to_usize().unwrap_or(1);
    let last = if over { n } else { n - 1 };
    ((1..=last).filter_map(|i| ix.point_at(prog, d0 + (gap - 1e-6) * i as f64 / n as f64)).collect(), over)
}

/// With a short pierce the torch is already on its way in the first report: the way there from the start of the contour, or from where it
/// went out on it (a pause).
fn beginning(ix: &CutIndex, prog: &Program, before: Option<P>, p: P) -> Vec<P> {
    let Some((d, _)) = ix.nearest(p).filter(|x| x.1 < 0.3) else { return Vec::new() };
    let start = ix.contour_starts().get(ix.contour_of(d)).copied().unwrap_or(d);
    let start = before.and_then(|b| ix.nearest(b)).filter(|x| x.1 < 0.3 && x.0 <= d).map_or(start, |x| x.0.max(start));
    if d - start > END_MM {
        return Vec::new();
    }
    let n = ((d - start) / 0.3).ceil().to_usize().unwrap_or(0);
    (0..n).filter_map(|i| ix.point_at(prog, start + (d - start) * i as f64 / n as f64)).collect()
}

/// Usual time between two reports, with some to spare.
const BETWEEN_S: f64 = 0.2;
/// Longest time between two reports that are joined.
const MISSED_S: f64 = 0.35;

/// Longest start or end of a contour that can fall between two reports. Longer than this the torch went out for another reason.
const END_MM: f64 = 15.0;

/// Without the job the corner between two reports is not known, only that the torch went straight before and after it. Where the two lines
/// meet is the corner, if the way over it is no longer (`most`) than the torch can go between two reports.
fn corner(seg: &mut Vec<P>, most: f64) {
    let [.., a, b, c, d] = *seg.as_slice() else { return };
    let (u, v, gap) = (b - a, d - c, c - b);
    let (straight, cross) = (1.5 * gap.x.hypot(gap.y), u.x * v.y - u.y * v.x);
    let (lu, lv) = (u.x.hypot(u.y), v.x.hypot(v.y));
    if lu < straight || lv < straight || cross.abs() < 0.2 * lu * lv {
        return;
    }
    // b + s * u = c - r * v
    let (s, r) = ((gap.x * v.y - gap.y * v.x) / cross, (u.x * gap.y - u.y * gap.x) / cross);
    if s >= 0.0 && r >= 0.0 && s * lu + r * lv <= most {
        let n = seg.len();
        seg.splice(n - 3..n - 1, [P::new(b.x + s * u.x, b.y + s * u.y)]);
    }
}

/// Adds a point to the trail. A trail that goes straight stays in one piece, so that a long job does not collect tens of
/// thousands of points and slow the drawing down.
fn add_trail(seg: &mut Vec<P>, p: P) {
    if seg.last().is_some_and(|l| l.dist(p) <= 0.2) {
        return;
    }
    if let [.., a, b] = seg.as_slice() {
        let turn = (p.y - b.y).atan2(p.x - b.x) - (b.y - a.y).atan2(b.x - a.x);
        if turn.sin().abs() < 0.017 && turn.cos() > 0.0 {
            seg.pop();
        }
    }
    seg.push(p);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pos: P, torch: bool) -> Track {
        Track { pos, torch, feed: 3000.0, new_job: false }
    }

    #[test]
    fn trail_between_reports_follows_the_arc() {
        let p = crate::load("t.gcode", b"M3\nG3 X0 Y0 I-4 J0 F1000\nM5\n");
        let ix = CutIndex::new(&p, false);
        let on = |a: f64| P::new(4.0 * a.cos() - 4.0, 4.0 * a.sin());
        let (q, over) = between(&ix, &p, on(0.5), on(1.0), true);
        assert!(!over);
        assert!(q.len() >= 4 && q.iter().all(|p| (p.dist(P::new(-4.0, 0.0)) - 4.0).abs() < 0.01), "{q:?}");
        assert!(between(&ix, &p, P::new(50.0, 0.0), P::new(52.0, 0.0), true).0.is_empty(), "no points are made up away from the path");
    }

    /// The last bit of a contour falls between two reports; two parts may also be so close that the torch is never seen off.
    #[test]
    fn a_contour_is_shown_cut_to_its_end_but_not_past_a_stop() {
        let p = crate::load("t.gcode", b"G0 X10 Y0\nM3\nG1 X60 F3000\nM5\nG0 X62\nM3\nG1 X100\nM5\nG0 X0 Y50\n");
        let ix = CutIndex::new(&p, false);
        let ends = |t: &Trail| t.segments().iter().map(|s| (s[0].x, s[s.len() - 1].x)).collect::<Vec<_>>();
        let mut t = Trail::default();
        for (x, y, torch) in [(10.0, 0.0, true), (54.0, 0.0, true), (62.0, 0.0, true), (96.0, 0.0, true), (90.0, 5.0, false)] {
            t.add(&at(P::new(x, y), torch), Some((&p, &ix)));
        }
        assert!(ends(&t).iter().zip([(10.0, 60.0), (62.0, 100.0)]).all(|(a, b)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.3), "{:?}", ends(&t));
        let mut t = Trail::default();
        for (x, torch) in [(10.0, true), (50.0, true), (52.0, false)] {
            t.add(&at(P::new(x, 0.0), torch), Some((&p, &ix)));
        }
        assert_eq!(ends(&t), [(10.0, 50.0)], "stopped on the contour: nothing is made up");
    }

    #[test]
    fn a_contour_first_seen_on_its_way_is_shown_cut_from_its_start() {
        let p = crate::load("t.gcode", b"G0 X10 Y0\nM3\nG1 X60 F3000\nM5\n");
        let ix = CutIndex::new(&p, false);
        for (x, start) in [(10.0, 10.0), (14.0, 10.0), (40.0, 40.0)] {
            let mut t = Trail::default();
            for x in [x, 50.0] {
                t.add(&at(P::new(x, 0.0), true), Some((&p, &ix)));
            }
            assert_eq!((t.segments().len(), t.segments()[0][0].x), (1, start));
        }
    }

    /// Without the file: corners are where the lines meet, a round stays round, and over a hole in the reports nothing is drawn.
    #[test]
    fn without_the_job_the_corners_are_worked_out_and_holes_stay_open() {
        let square = |d: f64| match d {
            ..100.0 => P::new(d, 0.0),
            ..200.0 => P::new(100.0, d - 100.0),
            ..300.0 => P::new(300.0 - d, 100.0),
            _ => P::new(0.0, (400.0 - d).max(0.0)),
        };
        for step in [3.7, 5.0, 7.3] {
            let mut t = Trail::default();
            (0..).map(|i| f64::from(i) * step).take_while(|d| *d < 400.0).for_each(|d| t.add(&at(square(d), true), None));
            t.add(&Track { feed: 0.0, ..at(P::default(), false) }, None);
            let want = [P::default(), P::new(100.0, 0.0), P::new(100.0, 100.0), P::new(0.0, 100.0), P::default()];
            let got = &t.segments()[0];
            assert!(got.len() == 5 && got.iter().zip(want).all(|(a, b)| a.dist(b) < 0.01), "{step}: {got:?}");
        }
        let mut t = Trail::default();
        (0..60).for_each(|i| t.add(&at(P::new(25.0 * (f64::from(i) / 5.0).cos(), 25.0 * (f64::from(i) / 5.0).sin()), true), None));
        assert!(t.segments()[0].iter().all(|p| (p.x.hypot(p.y) - 25.0).abs() < 0.01), "a round has no corners");
        t.clear();
        [0.0, 5.0, 60.0, 65.0].iter().for_each(|x| t.add(&at(P::new(*x, 0.0), true), None));
        assert_eq!(t.segments().iter().map(|s| s[0].x).collect::<Vec<_>>(), [0.0, 60.0]);
    }

    #[test]
    fn trail_stays_small_on_straight_cuts_and_follows_curves() {
        let mut seg = Vec::new();
        for i in 0..5000 {
            add_trail(&mut seg, P::new(f64::from(i) * 0.5, 10.0));
        }
        assert_eq!(seg.len(), 2);
        let (mut arc, r) = (Vec::new(), 50.0);
        for i in 0..=720 {
            let a = f64::from(i).to_radians() / 2.0;
            add_trail(&mut arc, P::new(r * a.cos(), r * a.sin()));
        }
        assert!(arc.len() < 400);
        // The middle of a chord is at most 0.1 mm off the circle
        let worst = arc.windows(2).map(|w| r - ((w[0].x + w[1].x) / 2.0).hypot((w[0].y + w[1].y) / 2.0)).fold(0.0f64, f64::max);
        assert!(worst < 0.1, "{worst}");
    }
}
