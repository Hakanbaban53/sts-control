//! Calculations needed before cutting a job and when a cut is interrupted.
//!
//! - [`Transform`]: mirror, turn (sheet angle), move the part, or bring it to zero.
//! - [`CutIndex`]: distance along the cutting path. The cut point closest to a position, the point at a distance,
//!   and where each pierce starts.
//! - [`resume`]: a new program that carries on the cut from a given distance (resume where it stopped, resume from further
//!   back, start from pierce N). Counterpart of AJAN's "kaldığı yerden" and QtPlasmaC's "cut recovery".
//! - [`frame`]: G-code that goes round the outer frame of the part with the torch off (to see that the sheet is large enough).
//! - [`Plate`]: aligning a tilted plate from 2 points (lower edge) or 4 corners.
//! - [`check`]: checks dimensions, speed, limits and plate before cutting.

use crate::export::{ExportOptions, MarkMode};
use crate::grbl::positive;
use crate::program::{Bounds, Kind, Op, P, Program, arc_at, arc_points};
use crate::t;
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------------------------
// Transform

/// Mirroring is applied first, then the turn around job zero, and moving last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transform {
    /// Flip X (mirror left to right).
    pub mirror_x: bool,
    /// Flip Y.
    pub mirror_y: bool,
    /// Degrees, counter-clockwise positive. If the sheet lies at an angle on the table the job is turned by this much.
    pub rotate_deg: f64,
    pub offset: P,
}

impl Transform {
    pub fn is_identity(&self) -> bool {
        !self.mirror_x && !self.mirror_y && self.rotate_deg.abs() < 1e-9 && self.offset == P::default()
    }

    pub fn apply(&self, p: P) -> P {
        let x = if self.mirror_x { -p.x } else { p.x };
        let y = if self.mirror_y { -p.y } else { p.y };
        let (s, c) = self.rotate_deg.to_radians().sin_cos();
        P::new(x * c - y * s + self.offset.x, x * s + y * c + self.offset.y)
    }

    /// Mirroring on a single axis changes the direction of arcs.
    pub fn flips_arcs(&self) -> bool {
        self.mirror_x ^ self.mirror_y
    }
}

impl Program {
    pub fn transformed(&self, t: &Transform) -> Program {
        if t.is_identity() {
            return self.clone();
        }
        let mut out = self.clone();
        for op in &mut out.ops {
            match op {
                Op::Line { to, .. } => *to = t.apply(*to),
                Op::Arc { to, center, cw, .. } => {
                    *to = t.apply(*to);
                    *center = t.apply(*center);
                    if t.flips_arcs() {
                        *cw = !*cw;
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The move that brings the lower left corner of the part to job zero after mirroring and turning.
    pub fn align_to_origin(&self, t: Transform) -> Transform {
        let base = Transform { offset: P::default(), ..t };
        match self.transformed(&base).bounds() {
            Some(b) => Transform { offset: P::new(-b.min.x, -b.min.y), ..base },
            None => base,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Distance along the cutting path

#[derive(Clone, Debug)]
struct Seg {
    op: usize,
    start: P,
    kind: Kind,
    /// Cutting distance at the start of this piece (mm).
    d0: f64,
    len: f64,
    /// Flattened points for searching.
    pts: Vec<P>,
}

/// Distance along the motions during which the torch burns (cutting; marking too if wanted), end to end.
#[derive(Clone, Debug, Default)]
pub struct CutIndex {
    segs: Vec<Seg>,
    starts: Vec<f64>,
    total: f64,
}

/// Whether the torch burns on this motion (`marks`: markings are cut with the torch).
pub(crate) fn burns(kind: Kind, marks: bool) -> bool {
    kind == Kind::Cut || (marks && kind == Kind::Mark)
}

impl CutIndex {
    /// `marks`: if markings are cut with the torch (MarkMode::Cut) marking paths count too.
    pub fn new(prog: &Program, marks: bool) -> Self {
        let mut ix = CutIndex::default();
        let mut pos = P::default();
        let mut new_contour = true;
        for (i, op) in prog.ops.iter().enumerate() {
            let (to, kind, len, pts) = match *op {
                Op::Line { to, kind, .. } => (to, kind, pos.dist(to), vec![pos, to]),
                Op::Arc { to, center, cw, kind, .. } => (to, kind, crate::program::arc_length(pos, to, center, cw), arc_points(pos, to, center, cw, 0.05)),
                Op::TorchOn | Op::MarkOn => {
                    new_contour = true;
                    continue;
                }
                _ => continue,
            };
            if burns(kind, marks) && len > 0.0 {
                if new_contour {
                    ix.starts.push(ix.total);
                    new_contour = false;
                }
                ix.segs.push(Seg { op: i, start: pos, kind, d0: ix.total, len, pts });
                ix.total += len;
            }
            pos = to;
        }
        ix
    }

    pub fn total(&self) -> f64 {
        self.total
    }

    /// Cutting distance of each pierce (start of a contour).
    pub fn contour_starts(&self) -> &[f64] {
        &self.starts
    }

    /// Which contour the distance `d` is on (from 0).
    pub fn contour_of(&self, d: f64) -> usize {
        self.starts.iter().rposition(|&s| s <= d + 1e-9).unwrap_or(0)
    }

    /// Start of the contour that `d` is on; if it is already there, of the one before.
    pub fn previous_start(&self, d: f64) -> f64 {
        let k = self.contour_of(d);
        let start = |i: usize| self.starts.get(i).copied().unwrap_or(0.0);
        if d - start(k) > 0.5 { start(k) } else { start(k.saturating_sub(1)) }
    }

    /// Start of the next contour; `d` itself on the last one.
    pub fn next_start(&self, d: f64) -> f64 {
        self.starts.get(self.contour_of(d) + 1).copied().unwrap_or(d)
    }

    /// End of the contour that `d` is on.
    pub fn contour_end(&self, d: f64) -> f64 {
        self.starts.get(self.contour_of(d) + 1).copied().unwrap_or(self.total)
    }

    /// `d` kept where there is still something left to cut.
    pub fn restart_at(&self, d: f64) -> f64 {
        d.clamp(0.0, (self.total - 0.01).max(0.0))
    }

    fn seg_at(&self, d: f64) -> Option<&Seg> {
        if self.segs.is_empty() || d < 0.0 || d > self.total + 1e-9 {
            return None;
        }
        let i = self.segs.partition_point(|s| s.d0 + s.len <= d + 1e-9).min(self.segs.len() - 1);
        Some(&self.segs[i])
    }

    /// The point at `d` mm on the cutting path.
    pub fn point_at(&self, prog: &Program, d: f64) -> Option<P> {
        let s = self.seg_at(d)?;
        Some(split_point(&prog.ops[s.op], s.start, (d - s.d0).clamp(0.0, s.len), s.len))
    }

    /// The first `d` mm of the cutting path, one line for each contour.
    pub fn first(&self, prog: &Program, d: f64) -> Vec<Vec<P>> {
        let mut out: Vec<Vec<P>> = Vec::new();
        for s in self.segs.iter().take_while(|s| s.d0 < d - 1e-6) {
            if self.starts.binary_search_by(|x| x.total_cmp(&s.d0)).is_ok() {
                out.push(vec![s.start]);
            }
            let Some(line) = out.last_mut() else { continue };
            let mut at = s.d0;
            for w in s.pts.windows(2) {
                at += w[0].dist(w[1]);
                if at <= d + 1e-6 {
                    line.push(w[1]);
                }
            }
            if s.d0 + s.len > d + 1e-6 {
                line.push(split_point(&prog.ops[s.op], s.start, d - s.d0, s.len));
            }
        }
        out
    }

    /// The cut point closest to `p`: (distance, how far it is from p).
    pub fn nearest(&self, p: P) -> Option<(f64, f64)> {
        self.places(p, 0.0, f64::INFINITY).fold(None, |best, x| if best.is_none_or(|(_, e)| x.1 < e - 1e-12) { Some(x) } else { best })
    }

    /// Where the torch is now if it was at `from`: the first place ahead that is at `p`. The end of a closed contour is the same
    /// place as its start, so the closest one alone would not do.
    pub fn follow(&self, p: P, from: f64) -> Option<f64> {
        self.places(p, from, f64::INFINITY).find(|x| x.1 < ON_PATH_MM).map(|x| x.0)
    }

    /// Whether `p` is away from the path between `from` and `to` mm.
    pub fn is_off(&self, p: P, from: f64, to: f64) -> bool {
        self.places(p, from, to).all(|x| x.1 > ON_PATH_MM)
    }

    /// The closest place to `p` on each straight piece between `from` and `to` mm: (distance, how far it is from p).
    fn places(&self, p: P, from: f64, to: f64) -> impl Iterator<Item = (f64, f64)> {
        let first = self.segs.partition_point(|s| s.d0 + s.len < from);
        self.segs[first..]
            .iter()
            .take_while(move |s| s.d0 <= to)
            .flat_map(move |s| {
                s.pts.windows(2).scan(s.d0, move |at, w| {
                    let (a, b, d) = (w[0], w[1], *at);
                    let l = a.dist(b);
                    *at += l;
                    let on = |x: f64| ((x - d) / l).clamp(0.0, 1.0);
                    let (t0, t1) = if l > 1e-12 { (on(from), on(to)) } else { (0.0, 0.0) };
                    let t = if l > 1e-12 { ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / (l * l) } else { 0.0 }.clamp(t0, t1);
                    Some((d, l, (d + l * t).min(s.d0 + s.len), a.lerp(b, t).dist(p)))
                })
            })
            .filter(move |(d, l, ..)| d + l >= from && *d <= to)
            .map(|(_, _, d, e)| (d, e))
    }
}

/// The machine stays this close to the path it is given; status reports are rounded, arcs flattened.
const ON_PATH_MM: f64 = 0.2;

/// The point `along` mm after the start of the motion (exact for arcs, without flattening).
fn split_point(op: &Op, start: P, along: f64, len: f64) -> P {
    let t = if len > 0.0 { along / len } else { 0.0 };
    match *op {
        Op::Line { to, .. } => start.lerp(to, t),
        Op::Arc { to, center, cw, .. } => arc_at(start, to, center, cw, t),
        _ => start,
    }
}

// ---------------------------------------------------------------------------------------------
// Resuming where it stopped

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approach {
    /// Goes to the cut point with a straight rapid.
    Direct,
    /// Goes to the pierce point of the contour and reaches the resume point by following the part already cut with the torch off.
    /// Lowers the risk of hitting tipped-up parts (like MASSO's "restart assist").
    AlongPath,
}

/// A new program that starts the program from `d` mm along the cutting path. `None` if `d` is at or beyond the end
/// of the last cut.
pub fn resume(prog: &Program, d: f64, approach: Approach, marks: bool) -> Option<Program> {
    let ix = CutIndex::new(prog, marks);
    if d >= ix.total() - 1e-6 {
        return None;
    }
    let seg = ix.seg_at(d.max(0.0))?.clone();
    let along = (d.max(0.0) - seg.d0).clamp(0.0, seg.len);
    let split = split_point(&prog.ops[seg.op], seg.start, along, seg.len);

    // Pierce command of this contour, and the position at that moment
    let mut pos = P::default();
    let mut pierce: Option<(usize, P)> = None;
    for (i, op) in prog.ops.iter().enumerate().take(seg.op) {
        match *op {
            Op::Line { to, .. } | Op::Arc { to, .. } => pos = to,
            Op::TorchOn | Op::MarkOn => pierce = Some((i, pos)),
            _ => {}
        }
    }
    let on = if seg.kind == Kind::Mark { Op::MarkOn } else { Op::TorchOn };
    // If the file gives its own pierce delay on this contour, the new pierce uses it too
    let pierce_wait = pierce.and_then(|(i, _)| prog.ops.get(i + 1)).filter(|o| matches!(o, Op::Dwell(_))).cloned();

    let mut out = Program { name: t!("{} (resumed)", prog.name), ops: Vec::new(), ..prog.clone() };
    out.warnings.clear();
    let ops = &mut out.ops;
    match (approach, pierce) {
        (Approach::AlongPath, Some((pi, pp))) if !pp.near(split) => {
            ops.push(Op::Line { to: pp, kind: Kind::Rapid, feed: None });
            // Motions from the pierce to the resume point are repeated with the torch off (G1/G2/G3).
            for op in &prog.ops[pi + 1..seg.op] {
                if matches!(op, Op::Line { .. } | Op::Arc { .. }) {
                    ops.push(op.clone());
                }
            }
            if along > 1e-9 {
                ops.push(with_end(&prog.ops[seg.op], split));
            }
        }
        _ => ops.push(Op::Line { to: split, kind: Kind::Rapid, feed: None }),
    }
    ops.push(on);
    ops.extend(pierce_wait);
    if along < seg.len - 1e-9 {
        ops.push(prog.ops[seg.op].clone()); // same end, new start: the arc centre stays the same
    }
    ops.extend(prog.ops[seg.op + 1..].iter().cloned());
    Some(out)
}

fn with_end(op: &Op, end: P) -> Op {
    let mut o = op.clone();
    if let Op::Line { to, .. } | Op::Arc { to, .. } = &mut o {
        *to = end;
    }
    o
}

// ---------------------------------------------------------------------------------------------
// Frame

/// Corners of the rectangle (lower left, lower right, upper right, upper left), `margin` mm outside.
pub fn box_corners(b: Bounds, margin: f64) -> [P; 4] {
    let (x0, y0, x1, y1) = (b.min.x - margin, b.min.y - margin, b.max.x + margin, b.max.y + margin);
    [P::new(x0, y0), P::new(x1, y0), P::new(x1, y1), P::new(x0, y1)]
}

/// G-code that goes round the given corners with the torch off and returns to job zero. With an aligned plate the corners
/// are given turned, and the frame is traced tilted too.
pub fn frame(corners: &[P], feed: f64) -> Vec<String> {
    let f = crate::export::num;
    let mut out: Vec<String> = vec!["(STS17 | frame)".into(), "G21 G90 G17 G94".into(), "M5".into()];
    let Some(first) = corners.first() else { return out };
    out.push(format!("G0 X{} Y{}", f(first.x), f(first.y)));
    for (i, c) in corners.iter().chain(std::iter::once(first)).skip(1).enumerate() {
        out.push(if i == 0 { format!("G1 X{} Y{} F{}", f(c.x), f(c.y), f(feed)) } else { format!("G1 X{} Y{}", f(c.x), f(c.y)) });
    }
    out.push("G0 X0 Y0".into());
    out
}

/// Path length of [`frame`] (for the progress bar).
pub fn frame_length(corners: &[P]) -> f64 {
    let Some(first) = corners.first() else { return 0.0 };
    let around: f64 = corners.iter().zip(corners.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum();
    2.0 * first.dist(P::default()) + around
}

// ---------------------------------------------------------------------------------------------
// Checks before cutting

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub level: Level,
    pub text: String,
}

/// Limits read from the machine ($110/$111 top speed, $130/$131 longest travel).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MachineInfo {
    pub max_rate: Option<P>,
    pub travel: Option<P>,
}

impl MachineInfo {
    pub fn from_settings(s: &BTreeMap<u32, String>) -> Self {
        let pair = |a, b| Some(P::new(positive(s, a)?, positive(s, b)?));
        Self { max_rate: pair(110, 111), travel: pair(130, 131) }
    }
}

fn mm(v: f64) -> String {
    format!("{v:.1}")
}

/// Upper limit of the pierce delay. The firmware's guard against a stalled stream (STS17_STALL_MS = 4 s) turns the torch
/// off when it burns without motion; the pierce delay must stay below that.
pub const MAX_PIERCE_S: f64 = 3.5;

/// The check before cutting. With a `plate`, `part` is the program placed relative to the plate's corner: whether it fits is
/// looked up on the plate, and the machine limits are compared with the turned version.
pub fn check(part: &Program, plate: Option<&Plate>, opt: &ExportOptions, mi: &MachineInfo) -> Vec<Issue> {
    let turned = plate.map(|pl| part.transformed(&pl.transform()));
    let prog = turned.as_ref().unwrap_or(part);
    let mut out = Vec::new();
    let mut add = |level, text: String| out.push(Issue { level, text });
    let st = prog.stats();
    if st.moves == 0 {
        add(Level::Error, t!("The file contains no movement.").into());
        return out;
    }
    if prog.lost_moves > 0 {
        add(Level::Error, t!("{} lines in the file could not be read, so the part would be cut wrong. Export the file again from the drawing program.", prog.lost_moves));
    }
    if st.pierces == 0 && !opt.dry_run {
        add(Level::Warn, t!("The file never turns the torch on: the machine follows the path without cutting.").into());
    }
    check_place(prog, plate.is_some(), mi, &mut add);
    check_speed(prog, opt, mi, &mut add);
    if st.mark_mm > 0.0 && opt.mark == MarkMode::Skip {
        add(Level::Info, t!("{} mm of marking path will be skipped (no marking head).", mm(st.mark_mm)));
    }
    let burn = if opt.dry_run { 0.0 } else { longest_burn(prog, opt) };
    if burn > MAX_PIERCE_S {
        add(
            Level::Error,
            t!("Pierce delay {:.1} s: at most {} s is possible. If the torch burns longer than 4 s without moving, the firmware assumes the stream stopped and turns it off.", burn, MAX_PIERCE_S),
        );
    }
    check_lines(prog, opt, &mut add);
    if opt.dry_run {
        add(Level::Info, t!("Dry run: the torch never lights, the machine follows the path.").into());
    }
    if let Some(pl) = plate {
        check_plate(part, pl, &mut add);
    }
    out.sort_by_key(|i| std::cmp::Reverse(i.level));
    out
}

/// Beyond the work zero, the machine's travel or the sheet in the file.
fn check_place(prog: &Program, on_plate: bool, mi: &MachineInfo, add: &mut impl FnMut(Level, String)) {
    let Some(b) = prog.bounds() else { return };
    let (left, below) = (b.min.x < -EDGE_TOLERANCE, b.min.y < -EDGE_TOLERANCE);
    if !on_plate && (left || below) {
        let side = match (left, below) {
            (true, true) => t!("left of and below"),
            (true, false) => t!("left of"),
            _ => t!("below"),
        };
        add(Level::Warn, t!("The part extends {} the work zero (smallest X {} mm, Y {} mm). Set the zero accordingly or align the part to zero.", side, mm(b.min.x), mm(b.min.y)));
    }
    if let Some(t) = mi.travel
        && (b.width() > t.x + 1e-6 || b.height() > t.y + 1e-6)
    {
        add(Level::Error, t!("Part {} × {} mm, machine travel {} × {} mm ($130/$131): it does not fit.", mm(b.width()), mm(b.height()), mm(t.x), mm(t.y)));
    }
    // If the plate was measured it is used instead of the sheet in the file
    if let Some(s) = prog.sheet.as_ref().filter(|s| !on_plate && s.width > 0.0 && s.height > 0.0)
        && (left || below || b.max.x > s.width + EDGE_TOLERANCE || b.max.y > s.height + EDGE_TOLERANCE)
    {
        add(Level::Warn, t!("The cut goes outside the {} × {} mm sheet given in the file.", mm(s.width), mm(s.height)));
    }
}

fn check_speed(prog: &Program, opt: &ExportOptions, mi: &MachineInfo, add: &mut impl FnMut(Level, String)) {
    let Some(r) = mi.max_rate else { return };
    let limit = r.x.min(r.y);
    let feeds = prog.ops.iter().filter_map(|op| match op {
        Op::Line { feed, kind, .. } | Op::Arc { feed, kind, .. } if *kind != Kind::Rapid => Some(feed.unwrap_or(opt.default_feed)),
        _ => None,
    });
    let fastest = feeds.fold(0.0_f64, f64::max);
    if fastest > limit + 1e-6 {
        add(Level::Warn, t!("Highest cutting speed is {:.0} mm/min; the machine limits it to {:.0} mm/min ($110/$111).", fastest, limit));
    }
}

/// What a job is cut with, slowest and fastest: a file may bring its own delays and speeds, the rest comes from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutValues {
    pub pierce_s: [f64; 2],
    pub feed: [f64; 2],
}

impl CutValues {
    /// Nothing if the torch never burns.
    pub fn new(prog: &Program, opt: &ExportOptions) -> Option<Self> {
        let marks = opt.mark == MarkMode::Cut;
        let widen = |r: &mut Option<[f64; 2]>, v: f64| *r = Some(r.map_or([v; 2], |[a, b]| [a.min(v), b.max(v)]));
        let (mut pierce, mut speed) = (None, None);
        for (i, op) in prog.ops.iter().enumerate() {
            match op {
                Op::TorchOn => widen(&mut pierce, crate::export::pierce_time(prog, i, opt.pierce_s)),
                Op::MarkOn if marks => widen(&mut pierce, crate::export::pierce_time(prog, i, opt.pierce_s)),
                Op::Line { feed, kind, .. } | Op::Arc { feed, kind, .. } if *kind == Kind::Cut || (marks && *kind == Kind::Mark) => {
                    widen(&mut speed, feed.unwrap_or(opt.default_feed));
                }
                _ => {}
            }
        }
        Some(Self { pierce_s: pierce?, feed: speed? })
    }

    /// Pierce delay and cutting speed as they are shown before a start, each with its name.
    pub fn rows(&self) -> [(String, &'static str); 2] {
        let range = |[a, b]: [f64; 2], digits: usize| {
            let (a, b) = (format!("{a:.digits$}"), format!("{b:.digits$}"));
            if a == b { a } else { format!("{a} - {b}") }
        };
        [(t!("{} s", range(self.pierce_s, 2)), t!("Pierce delay")), (t!("{} mm/min", range(self.feed, 0)), t!("Cutting speed"))]
    }
}

/// Longest wait without motion while the torch burns (pierce, and G4s in the file).
fn longest_burn(prog: &Program, opt: &ExportOptions) -> f64 {
    let marks = opt.mark == MarkMode::Cut;
    let (mut torch, mut wait, mut longest) = (false, 0.0f64, 0.0f64);
    for (i, op) in prog.ops.iter().enumerate() {
        match op {
            Op::TorchOn | Op::MarkOn if *op == Op::TorchOn || marks => {
                torch = true;
                wait = crate::export::pierce_time(prog, i, opt.pierce_s);
            }
            Op::TorchOff | Op::MarkOff => torch = false,
            Op::Dwell(s) if torch && !crate::export::after_ignition(prog, i, marks) => wait += s,
            Op::Line { .. } | Op::Arc { .. } => wait = 0.0,
            _ => {}
        }
        if torch {
            longest = longest.max(wait);
        }
    }
    longest
}

/// A line the board would refuse stops the job in the middle of the cut: says so beforehand.
fn check_lines(prog: &Program, opt: &ExportOptions, add: &mut impl FnMut(Level, String)) {
    let mut pos = P::default();
    let bad = |feed: Option<f64>| !(1.0..1e6).contains(&feed.unwrap_or(opt.default_feed));
    let (mut bad_arcs, mut bad_feed) = (0, false);
    for op in &prog.ops {
        match *op {
            Op::Line { to, kind, feed } => {
                bad_feed |= kind != Kind::Rapid && bad(feed);
                pos = to;
            }
            Op::Arc { to, center, feed, .. } => {
                bad_feed |= bad(feed);
                bad_arcs += usize::from(!crate::program::arc_ok(pos, to, center));
                pos = to;
            }
            _ => {}
        }
    }
    if bad_arcs > 0 {
        add(
            Level::Error,
            t!("The file has {} broken arcs (start and end are not equally far from the centre). The board stops the job at that line; export the file again from the drawing program.", bad_arcs),
        );
    }
    if bad_feed {
        add(Level::Error, t!("The file has an invalid cutting speed (0, negative or far too high).").into());
    }
}

/// Whether the part fits the measured plate, and whether the plate was measured well.
fn check_plate(part: &Program, pl: &Plate, add: &mut impl FnMut(Level, String)) {
    if let Some(b) = part.bounds() {
        let past = b.min.x < -EDGE_TOLERANCE || b.min.y < -EDGE_TOLERANCE;
        let past_text = t!("The part extends past the plate corner. Align the part to zero.");
        match pl.fits(&b) {
            // Past the corner it would not fit either, but the sizes would look as if it did
            Some(false) if past => add(Level::Error, past_text.into()),
            Some(false) => {
                let s = pl.size.unwrap_or_default();
                add(Level::Error, t!("The cutting area ({} × {} mm from the corner) does not fit the measured plate ({} × {} mm).", mm(b.max.x), mm(b.max.y), mm(s.x), mm(s.y)));
            }
            None if past => add(Level::Warn, past_text.into()),
            _ => {}
        }
    }
    if let Some(d) = pl.diagonal_diff.filter(|d| *d > 3.0) {
        add(Level::Warn, t!("The diagonals differ by {:.1} mm: the plate may not be square or a corner was taken wrong.", d));
    }
    add(Level::Info, t!("Plate alignment: rotated by {:.2}° and moved to corner ({}, {}).", pl.angle_deg, mm(pl.origin.x), mm(pl.origin.y)));
}

// ---------------------------------------------------------------------------------------------
// Plate alignment (a sheet lying at an angle)

/// Position and angle of a plate lying at an angle on the table. The operator takes the torch to the corners of the plate and
/// saves the points; the cutting path is turned by this angle and moved to the first corner. The firmware has no G68, so the
/// transform is done here, before the G-code to send is made.
///
/// The points are corners of the sheet in job coordinates (WPos), in any order. Two corners give the angle (lower or left edge);
/// three or four also give the size of the sheet. X0 Y0 of the program goes to the lower left corner of the sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub origin: P,
    /// Angle of the lower edge to the X axis, in degrees (counter-clockwise positive).
    pub angle_deg: f64,
    /// Measured width and height of the plate if four corners were given.
    pub size: Option<P>,
    /// Difference of the two diagonals with four corners (mm): grows if the plate is not square or a point was taken wrongly.
    pub diagonal_diff: Option<f64>,
}

/// Two points closer than this (mm) do not count as separate corners: the angle would be unreliable.
pub const MIN_EDGE: f64 = 20.0;
/// A corner may differ from 90 degrees by at most this much; more means a point was taken wrongly.
const CORNER_TOLERANCE: f64 = 12.0;
/// How far a part may reach past an edge and still count as on it (mm). Relative moves add up to numbers like -0.000007.
const EDGE_TOLERANCE: f64 = 0.01;

impl Plate {
    /// 2, 3 or 4 corners, in whatever order they were taken.
    pub fn from_points(pts: &[P]) -> Result<Plate, String> {
        let near = |a: usize, b: usize| pts[a].dist(pts[b]) < MIN_EDGE;
        if (0..pts.len()).any(|a| (0..a).any(|b| near(a, b))) {
            return Err(t!("Two corners are too close: at least {} mm apart.", MIN_EDGE).to_string());
        }
        match *pts {
            [] | [_] => Err(t!("At least two corners are needed.").into()),
            [a, b] => {
                // An edge close to horizontal is the lower edge, one close to vertical the left edge
                let flat = (b.x - a.x).abs() >= (b.y - a.y).abs();
                let (a, b) = if if flat { a.x <= b.x } else { a.y <= b.y } { (a, b) } else { (b, a) };
                Ok(Plate { origin: a, angle_deg: angle(a, b) - if flat { 0.0 } else { 90.0 }, size: None, diagonal_diff: None })
            }
            [a, b, c] => {
                // The middle corner is the point whose opposite side (the diagonal) is the longest
                let (m, p, q) = [(a, b, c), (b, a, c), (c, a, b)].into_iter().max_by(|x, y| x.1.dist(x.2).total_cmp(&y.1.dist(y.2))).unwrap();
                Self::from_corners([m, p, p + (q - m), q]).map(|p| Plate { diagonal_diff: None, ..p })
            }
            [a, b, c, d] => Self::from_corners([a, b, c, d]),
            _ => Err(t!("At most four corners can be taken.").into()),
        }
    }

    fn from_corners(mut c: [P; 4]) -> Result<Plate, String> {
        // Sort counter-clockwise around the centre, then start with the edge closest to the X axis
        let mid = P::new(c.iter().map(|p| p.x).sum::<f64>() / 4.0, c.iter().map(|p| p.y).sum::<f64>() / 4.0);
        c.sort_by(|a, b| angle(mid, *a).total_cmp(&angle(mid, *b)));
        let first = (0..4).min_by(|&i, &j| angle(c[i], c[(i + 1) % 4]).abs().total_cmp(&angle(c[j], c[(j + 1) % 4]).abs())).unwrap();
        c.rotate_left(first);
        for i in 0..4 {
            let turn = (angle(c[i], c[(i + 1) % 4]) - angle(c[i], c[(i + 3) % 4])).rem_euclid(360.0);
            if !(turn - 270.0).abs().le(&CORNER_TOLERANCE) {
                return Err(t!("These points are not the corners of a rectangle. Delete the wrong corner and take it again.").into());
            }
        }
        let [c1, c2, c3, c4] = c;
        Ok(Plate {
            origin: c1,
            // Average of the lower and upper edges; both are close to the X axis
            angle_deg: (angle(c1, c2) + angle(c4, c3)) / 2.0,
            size: Some(P::new((c1.dist(c2) + c4.dist(c3)) / 2.0, (c1.dist(c4) + c2.dist(c3)) / 2.0)),
            diagonal_diff: Some((c1.dist(c3) - c2.dist(c4)).abs()),
        })
    }

    /// The transform that takes the program (drawn relative to the lower left corner of the plate) to job coordinates.
    pub fn transform(&self) -> Transform {
        Transform { rotate_deg: self.angle_deg, offset: self.origin, ..Default::default() }
    }

    /// The four corners of the plate in job coordinates (if its size is known).
    pub fn corners(&self) -> Option<[P; 4]> {
        let s = self.size?;
        let t = self.transform();
        Some([t.apply(P::new(0.0, 0.0)), t.apply(P::new(s.x, 0.0)), t.apply(P::new(s.x, s.y)), t.apply(P::new(0.0, s.y))])
    }

    /// Whether the cutting area in plate coordinates fits the plate (`None` if its size is unknown).
    pub fn fits(&self, b: &Bounds) -> Option<bool> {
        let s = self.size?;
        Some(b.min.x >= -EDGE_TOLERANCE && b.min.y >= -EDGE_TOLERANCE && b.max.x <= s.x + EDGE_TOLERANCE && b.max.y <= s.y + EDGE_TOLERANCE)
    }
}

fn angle(a: P, b: P) -> f64 {
    (b.y - a.y).atan2(b.x - a.x).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{essi, export};

    /// 10×10 square: pierce at (5,5), then (15,5) (15,15) (5,15) (5,5). Then a circle with centre (30,10), r=5.
    fn part() -> Program {
        essi::parse("t", "5\n+50+50\n6\n7\n+100+0\n+0+100\n-100+0\n+0-100\n8\n5\n+300+0\n6\n7\n+0+0+0+50+\n8\n")
    }

    #[test]
    fn cut_index_lengths_and_contours() {
        let p = part();
        let ix = CutIndex::new(&p, false);
        let circle = std::f64::consts::TAU * 5.0;
        assert!((ix.total() - (40.0 + circle)).abs() < 1e-9, "{}", ix.total());
        assert_eq!(ix.contour_starts(), &[0.0, 40.0]);
        assert_eq!(ix.contour_of(39.0), 0);
        assert_eq!(ix.contour_of(41.0), 1);
        let q = ix.point_at(&p, 15.0).unwrap();
        assert!(q.dist(P::new(15.0, 10.0)) < 1e-9, "{q:?}");
        // The circle starts at (35,5), centre (35,10); a quarter turn CCW → (40,10)
        let q = ix.point_at(&p, 40.0 + circle / 4.0).unwrap();
        assert!(q.dist(P::new(40.0, 10.0)) < 1e-6, "{q:?}");
        let (d, e) = ix.nearest(P::new(16.0, 12.0)).unwrap();
        assert!((d - 17.0).abs() < 1e-9 && (e - 1.0).abs() < 1e-9, "{d} {e}");
    }

    #[test]
    fn resume_direct_mid_line() {
        let p = part();
        let r = resume(&p, 15.0, Approach::Direct, false).unwrap();
        let g = export::to_grbl(&r, &ExportOptions::default());
        // Go to the cut point, pierce, cut the rest of the same edge
        let i = g.iter().position(|l| l == "M3 S1").unwrap();
        assert_eq!(g[i - 1], "G0 X15 Y10");
        assert!(g[i + 2].starts_with("G1 X15 Y15"), "{g:?}");
        assert_eq!(g.iter().filter(|l| l.as_str() == "M3 S1").count(), 2, "the rest of the contour + the circle");
        assert!((CutIndex::new(&r, false).total() - (CutIndex::new(&p, false).total() - 15.0)).abs() < 1e-9);
    }

    #[test]
    fn resume_along_path_traces_with_torch_off() {
        let p = part();
        let r = resume(&p, 15.0, Approach::AlongPath, false).unwrap();
        let g = export::to_grbl(&r, &ExportOptions::default());
        let first_on = g.iter().position(|l| l == "M3 S1").unwrap();
        // The pierce point first, then (15,5) and (15,10) with the torch off
        assert_eq!(&g[3..first_on], ["G0 X5 Y5", "G1 X15 Y5 F1000", "G1 X15 Y10"]);
    }

    #[test]
    fn resume_inside_arc_keeps_center() {
        let p = part();
        let circle = std::f64::consts::TAU * 5.0;
        let r = resume(&p, 40.0 + circle / 4.0, Approach::Direct, false).unwrap();
        let g = export::to_grbl(&r, &ExportOptions::default());
        let i = g.iter().position(|l| l == "M3 S1").unwrap();
        assert_eq!(g[i - 1], "G0 X40 Y10");
        assert!(g[i + 2].starts_with("G3 X35 Y5 I-5 J0"), "{g:?}");
        assert!(resume(&p, 1e9, Approach::Direct, false).is_none());
    }

    #[test]
    fn resume_at_contour_start_is_a_fresh_pierce() {
        let p = part();
        let r = resume(&p, 40.0, Approach::AlongPath, false).unwrap();
        let g = export::to_grbl(&r, &ExportOptions::default());
        assert_eq!(&g[3..5], ["G0 X35 Y5", "M3 S1"]);
    }

    #[test]
    fn mirror_flips_arcs_and_align_moves_to_zero() {
        let p = part();
        let t = Transform { mirror_x: true, ..Default::default() };
        let m = p.transformed(&t);
        let Some(Op::Arc { cw, .. }) = m.ops.iter().find(|o| matches!(o, Op::Arc { .. })) else { panic!() };
        assert!(*cw, "mirrored CCW → CW");
        let a = p.align_to_origin(t);
        let b = p.transformed(&a).bounds().unwrap();
        assert!(b.min.x.abs() < 1e-9 && b.min.y.abs() < 1e-9, "{b:?}");
        assert!((b.width() - 35.0).abs() < 0.05, "{b:?}"); // the arc is flattened with chords within 0.05 mm
    }

    #[test]
    fn rotate_90_swaps_size() {
        let p = part();
        let b0 = p.bounds().unwrap();
        let r = p.transformed(&Transform { rotate_deg: 90.0, ..Default::default() });
        let b = r.bounds().unwrap();
        assert!((b.width() - b0.height()).abs() < 1e-6 && (b.height() - b0.width()).abs() < 1e-6);
        assert!((CutIndex::new(&r, false).total() - CutIndex::new(&p, false).total()).abs() < 1e-6);
    }

    #[test]
    fn frame_goes_around_and_home() {
        let b = Bounds { min: P::new(5.0, 5.0), max: P::new(40.0, 15.0) };
        let c = box_corners(b, 0.0);
        let g = frame(&c, 2000.0);
        assert_eq!(&g[3..], ["G0 X5 Y5", "G1 X40 Y5 F2000", "G1 X40 Y15", "G1 X5 Y15", "G1 X5 Y5", "G0 X0 Y0"]);
        assert!(!g.iter().any(|l| l == "M3 S1"), "the torch does not fire on the frame");
        assert!((frame_length(&c) - (2.0 * 50f64.sqrt() + 90.0)).abs() < 1e-9);
    }

    #[test]
    fn checks_catch_what_the_board_would_reject() {
        let has = |p: &Program, t: &str| check(p, None, &ExportOptions::default(), &MachineInfo::default()).iter().any(|i| i.level == Level::Error && i.text.contains(t));
        let g = |t: &str| crate::load("t.gcode", t.as_bytes());
        assert!(has(&g("M3\nG2 X10 Y0 I3 J0 F1000\nM5\n"), "broken arc"));
        assert!(!has(&g("M3\nG2 X10 Y0 I4.98 J0 F1000\nM5\n"), "broken arc"), "a rounding error is repaired");
        for f in ["F0", "F-5", "F99999999"] {
            assert!(has(&g(&format!("M3\nG1 X10 {f}\nM5\n")), "invalid cutting speed"), "{f}");
        }
        assert!(has(&g("M3\nG4 P2\nG4 P2\nG1 X10 F500\nM5\n"), "Pierce delay 4.0"));
        assert!(!has(&g("M3\nG4 P2\nG1 X10 F500\nG4 P2\nG1 X20\nM5\nG4 P9\n"), "Pierce delay"));
    }

    /// Relative moves that should end on the edge end a hair outside it.
    /// The rest of an incremental file is shifted by a lost move: it must not be cut.
    #[test]
    fn a_file_with_a_lost_move_does_not_start() {
        let blocked = |p: &Program| check(p, None, &ExportOptions::default(), &MachineInfo::default()).iter().any(|i| i.level == Level::Error);
        let g = |text: &str| crate::gcode::parse("t", text, crate::gcode::Dialect::Generic);
        assert!(blocked(&essi::parse("t", "5\n+100+100\n6\n7\n+100+0\n+1x0+50\n+0+100\n8\n")));
        assert!(blocked(&g("G0 X10 Y10\nM3\nG1 X50\nG1 X5O Y60\nG1 X10\nM5\n")));
        assert!(blocked(&g("G0 X10 Y10\nM3\nG2 X50 Y10 R3\nM5\n")), "the arc cannot be drawn");
        assert!(!blocked(&g("Exported by XCAM <1.0>\nG0 X10 Y10\nM3\nG1 X50\nM5\n<end>\n")), "text around the program is harmless");
    }

    #[test]
    fn a_rounding_error_does_not_put_the_part_off_the_plate() {
        let plate = Plate::from_points(&[P::new(0.0, 0.0), P::new(100.0, 0.0), P::new(100.0, 100.0)]).unwrap();
        let said = |y: f64| {
            let p = crate::load("t.gcode", format!("M3\nG1 X50 Y{y:.6} F1000\nM5\n").as_bytes());
            check(&p, Some(&plate), &ExportOptions::default(), &MachineInfo::default()).into_iter().map(|i| i.text).collect::<Vec<_>>().join("\n")
        };
        assert!(!said(-0.000_007).contains("plate"), "{}", said(-0.000_007));
        assert!(said(-1.0).contains("past the plate corner"), "{}", said(-1.0));
        assert!(said(101.0).contains("does not fit the measured plate"), "{}", said(101.0));
    }

    #[test]
    fn resume_keeps_the_pierce_delay_of_the_file() {
        let p = crate::load("t.gcode", b"M3\nG4 P1.5\nG1 X100 F500\nM5\n");
        let r = resume(&p, 40.0, Approach::Direct, false).unwrap();
        let g = export::to_grbl(&r, &ExportOptions::default());
        let i = g.iter().position(|l| l == "M3 S1").unwrap();
        assert_eq!(&g[i - 1..i + 3], ["G0 X40 Y0", "M3 S1", "G4 P1.5", "G1 X100 Y0 F500"]);
    }

    #[test]
    fn checks() {
        let p = part();
        let mut s = BTreeMap::new();
        s.insert(110, "4400".to_string());
        s.insert(111, "4500".to_string());
        s.insert(130, "30".to_string());
        s.insert(131, "1500".to_string());
        let mi = MachineInfo::from_settings(&s);
        let opt = ExportOptions { default_feed: 5000.0, ..Default::default() };
        let issues = check(&p, None, &opt, &mi);
        assert_eq!(issues[0].level, Level::Error, "{issues:?}");
        assert!(issues[0].text.contains("does not fit"));
        assert!(issues.iter().any(|i| i.text.contains("4400 mm/min")));

        let moved = p.transformed(&Transform { offset: P::new(-10.0, 0.0), ..Default::default() });
        let issues = check(&moved, None, &ExportOptions::default(), &MachineInfo::default());
        assert!(issues.iter().any(|i| i.level == Level::Warn && i.text.contains("left of")), "{issues:?}");
        assert!(check(&p, None, &ExportOptions::default(), &MachineInfo::default()).is_empty());
    }
    #[test]
    fn plate_from_two_points_rotates_and_moves_the_path() {
        let a = P::new(100.0, 50.0);
        let ang: f64 = 3.0;
        let b = P::new(a.x + 800.0 * ang.to_radians().cos(), a.y + 800.0 * ang.to_radians().sin());
        let pl = Plate::from_points(&[a, b]).unwrap();
        assert!((pl.angle_deg - 3.0).abs() < 1e-9);
        let p = part();
        let placed = p.transformed(&pl.transform());
        // The program's point (15,5): 15 mm right of the corner, 5 mm up, tilted by 3°
        let Some(Op::Line { to, .. }) = placed.ops.get(2) else { panic!() };
        let (s, c) = ang.to_radians().sin_cos();
        let want = P::new(a.x + 15.0 * c - 5.0 * s, a.y + 15.0 * s + 5.0 * c);
        assert!(to.dist(want) < 1e-9, "{to:?} ≠ {want:?}");
        // Lengths do not change
        assert!((CutIndex::new(&placed, false).total() - CutIndex::new(&p, false).total()).abs() < 1e-6);
        assert!(Plate::from_points(&[a, P::new(105.0, 50.0)]).is_err(), "points too close together");
    }

    #[test]
    fn plate_from_four_corners_measures_size_and_fit() {
        let t = Transform { rotate_deg: -2.0, offset: P::new(30.0, 40.0), ..Default::default() };
        let (w, h) = (1000.0, 600.0);
        let c = [P::new(0.0, 0.0), P::new(w, 0.0), P::new(w, h), P::new(0.0, h)].map(|p| t.apply(p));
        let pl = Plate::from_points(&c).unwrap();
        assert!((pl.angle_deg + 2.0).abs() < 1e-9);
        let s = pl.size.unwrap();
        assert!((s.x - w).abs() < 1e-9 && (s.y - h).abs() < 1e-9);
        assert!(pl.diagonal_diff.unwrap() < 1e-9);
        for (got, want) in pl.corners().unwrap().iter().zip(c.iter()) {
            assert!(got.dist(*want) < 1e-9);
        }
        let p = part();
        assert_eq!(pl.fits(&p.bounds().unwrap()), Some(true));
        let small = Plate { size: Some(P::new(30.0, 30.0)), ..pl };
        assert_eq!(small.fits(&p.bounds().unwrap()), Some(false));
        let issues = check(&p, Some(&small), &ExportOptions::default(), &MachineInfo::default());
        assert_eq!(issues[0].level, Level::Error, "{issues:?}");
        assert!(issues.iter().any(|i| i.text.contains("-2.00°")));
        // Whatever the order and number of corners taken, the plate comes out the same
        for skip in 0..5 {
            for turn in 0..4 {
                for flip in [false, true] {
                    let mut q: Vec<P> = (0..4).filter(|i| *i != skip).map(|i| c[(i + turn) % 4]).collect();
                    if flip {
                        q.reverse();
                    }
                    let got = Plate::from_points(&q).unwrap();
                    let gs = got.size.unwrap();
                    assert!(got.origin.dist(pl.origin) < 1e-6 && (got.angle_deg - pl.angle_deg).abs() < 1e-6 && gs.dist(s) < 1e-6, "{q:?} {got:?}");
                }
            }
        }
        // Two corners: lower edge or left edge, in both directions
        for (a, b) in [(0, 1), (1, 0), (0, 3), (3, 0)] {
            let got = Plate::from_points(&[c[a], c[b]]).unwrap();
            assert!(got.origin.dist(pl.origin) < 1e-6 && (got.angle_deg - pl.angle_deg).abs() < 1e-6, "{a}{b} {got:?}");
        }
        let odd = P::new((c[0].x + c[1].x) / 2.0, (c[0].y + c[1].y) / 2.0);
        assert!(Plate::from_points(&[c[0], c[1], odd]).is_err() && Plate::from_points(&[c[0], c[1], c[2], odd]).is_err(), "a point that is not a corner");
    }

    #[test]
    fn plate_with_skewed_corner_warns() {
        let c = [P::new(0.0, 0.0), P::new(1000.0, 0.0), P::new(1000.0, 600.0), P::new(10.0, 600.0)];
        let pl = Plate::from_points(&c).unwrap();
        let issues = check(&part(), Some(&pl), &ExportOptions::default(), &MachineInfo::default());
        assert!(issues.iter().any(|i| i.text.contains("diagonals")), "{issues:?}");
    }
}
