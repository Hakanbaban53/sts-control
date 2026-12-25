//! Common form of a file that was read: whatever the source format, a list of motion and torch commands.

use crate::t;
use num_traits::ToPrimitive;
use std::fmt;

/// A point in the plane, in mm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

impl P {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn dist(self, o: P) -> f64 {
        (self.x - o.x).hypot(self.y - o.y)
    }
    pub fn near(self, o: P) -> bool {
        self.dist(o) < 1e-6
    }
    /// The point at fraction `t` (0..1) of the line to `o`.
    pub fn lerp(self, o: P, t: f64) -> P {
        P::new(self.x + (o.x - self.x) * t, self.y + (o.y - self.y) * t)
    }
}

impl std::ops::Add for P {
    type Output = P;
    fn add(self, o: P) -> P {
        P::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for P {
    type Output = P;
    fn sub(self, o: P) -> P {
        P::new(self.x - o.x, self.y - o.y)
    }
}

/// Kind of a motion: rapid with the torch off, cutting or marking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Rapid,
    Cut,
    Mark,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Straight motion. `feed` in mm/min; with `None` the default cutting speed is used.
    Line {
        to: P,
        kind: Kind,
        feed: Option<f64>,
    },
    /// Arc. The centre is in absolute coordinates. If `to == start` it is a full circle.
    Arc {
        to: P,
        center: P,
        cw: bool,
        kind: Kind,
        feed: Option<f64>,
    },
    TorchOn,
    TorchOff,
    MarkOn,
    MarkOff,
    /// Seconds.
    Dwell(f64),
}

impl Op {
    /// Whether this fires the torch (`marks`: markings are cut with the torch, so they too start with their own pierce).
    pub fn lights(&self, marks: bool) -> bool {
        *self == Op::TorchOn || (marks && *self == Op::MarkOn)
    }
}

/// Format of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// General G-code (.gcode, .ngc, .nc).
    GCode,
    /// AJAN G-code (.CAM / .NC): M7/M8 cutting, M9/M10 marking.
    AjanGCode,
    /// ESSI (.MPG): incremental coordinates in 1/10 mm, 7/8 cutting.
    Essi,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Format::GCode => "G-code",
            Format::AjanGCode => "AJAN G-code",
            Format::Essi => "ESSI (MPG)",
        })
    }
}

/// Sheet details read from an ESSI header (SteelsCAM / AJANCAM).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub width: f64,
    pub height: f64,
    pub material: Option<String>,
    pub thickness: Option<f64>,
    /// "Repeat by N times": for how many sheets the same program is cut (the operator changes the sheet each time).
    pub repeat: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub name: String,
    pub format: Format,
    pub ops: Vec<Op>,
    /// Warnings to show to the user, in the language of the screen.
    pub warnings: Vec<String>,
    /// Lines with a move or a torch command that could not be read. The path goes on without them, so it is not the part that was drawn.
    pub lost_moves: usize,
    pub sheet: Option<Sheet>,
}

/// A piece of the path flattened for the preview and the time estimate.
#[derive(Clone, Debug)]
pub struct Path {
    pub kind: Kind,
    pub points: Vec<P>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub min: P,
    pub max: P,
}

impl Bounds {
    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }
    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub cut_mm: f64,
    pub rapid_mm: f64,
    pub mark_mm: f64,
    pub pierces: usize,
    pub moves: usize,
}

impl Stats {
    /// Total path the machine will travel (without marking if it is skipped).
    pub fn travel_mm(&self, include_marks: bool) -> f64 {
        self.cut_mm + self.rapid_mm + if include_marks { self.mark_mm } else { 0.0 }
    }
}

impl Program {
    pub fn new(name: impl Into<String>, format: Format) -> Self {
        Self { name: name.into(), format, ops: Vec::new(), warnings: Vec::new(), lost_moves: 0, sheet: None }
    }

    pub(crate) fn warn_once(&mut self, w: impl Into<String>) {
        let w = w.into();
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    /// Adds a move with the torch off to the starting point before the first cut if there is none. Readers assume the program
    /// starts at X0 Y0, but the torch can be anywhere at that moment.
    pub fn explicit_start(&mut self) {
        let first = self.ops.iter().find(|o| !matches!(o, Op::Dwell(_) | Op::TorchOff | Op::MarkOff));
        if first.is_some_and(|o| !matches!(o, Op::Line { kind: Kind::Rapid, .. })) {
            self.ops.insert(0, Op::Line { to: P::default(), kind: Kind::Rapid, feed: None });
        }
    }

    /// Repairs rounded arcs. grblHAL refuses an arc whose start and end are not equally far from the centre with
    /// `error:33` (when the difference exceeds 0.005 mm and a thousandth of the radius), and the job stops in the middle
    /// of the cut. Since ESSI/MPG is rounded to 0.1 mm this is common for small arcs. The end
    /// points do not change: the centre moves onto the perpendicular bisector of the chord; if the arc is almost a full circle
    /// its end is placed on the circle and the small gap left is closed with a straight line.
    pub fn repair_arcs(&mut self) {
        // The closing lines are rare: the arcs change where they stand, and the list is rebuilt only when there is a line to add
        let mut closing = Vec::new();
        let mut pos = P::default();
        let mut worst = 0.0f64;
        for (i, op) in self.ops.iter_mut().enumerate() {
            let start = pos;
            match op {
                Op::Line { to, .. } => pos = *to,
                Op::Arc { to, center, kind, feed, .. } => {
                    pos = *to;
                    let (rs, re) = (start.dist(*center), to.dist(*center));
                    let gap = (rs - re).abs();
                    // An arc that is too far off is not repaired; `job::check` reports an error before cutting.
                    if gap < 5e-4 || rs < 1e-3 || re < 1e-3 || gap > ARC_REPAIR_MM {
                        continue;
                    }
                    worst = worst.max(gap);
                    let chord = start.dist(*to);
                    let dir = P::new((to.x - start.x) / chord, (to.y - start.y) / chord);
                    let mid = start.lerp(*to, 0.5);
                    let shift = (center.x - mid.x) * dir.x + (center.y - mid.y) * dir.y;
                    if shift.abs() <= 1.5 * gap + 0.05 && shift.abs() < rs * 0.25 {
                        *center = P::new(center.x - dir.x * shift, center.y - dir.y * shift);
                    } else {
                        closing.push((i, Op::Line { to: *to, kind: *kind, feed: *feed }));
                        *to = center.lerp(*to, rs / re);
                    }
                }
                _ => {}
            }
        }
        if !closing.is_empty() {
            let mut out = Vec::with_capacity(self.ops.len() + closing.len());
            let mut closing = closing.into_iter().peekable();
            for (i, op) in self.ops.drain(..).enumerate() {
                out.push(op);
                if let Some((_, line)) = closing.next_if(|(at, _)| *at == i) {
                    out.push(line);
                }
            }
            self.ops = out;
        }
        if worst > 0.2 {
            self.warn_once(t!("Some arc ends did not match their centre (by up to {:.2} mm) and were corrected. Check the preview.", worst));
        }
    }

    /// Flattens the paths. `tol` is the chord deviation of arcs (mm).
    pub fn paths(&self, tol: f64) -> Vec<Path> {
        let mut out: Vec<Path> = Vec::new();
        let mut pos = P::default();
        for op in &self.ops {
            let (kind, pts) = match *op {
                Op::Line { to, kind, .. } => (kind, vec![pos, to]),
                Op::Arc { to, center, cw, kind, .. } => (kind, arc_points(pos, to, center, cw, tol)),
                _ => continue,
            };
            pos = *pts.last().unwrap();
            match out.last_mut() {
                Some(last) if last.kind == kind && last.points.last().is_some_and(|p| p.near(pts[0])) => {
                    last.points.extend_from_slice(&pts[1..]);
                }
                _ => out.push(Path { kind, points: pts }),
            }
        }
        out
    }

    /// Where the torch stands after the last motion.
    pub fn end(&self) -> P {
        self.ops.iter().rev().find_map(|op| if let Op::Line { to, .. } | Op::Arc { to, .. } = op { Some(*to) } else { None }).unwrap_or_default()
    }

    /// Area covered by cutting and marking paths (rapids not included).
    pub fn bounds(&self) -> Option<Bounds> {
        let mut b: Option<Bounds> = None;
        for path in self.paths(0.05) {
            if path.kind == Kind::Rapid {
                continue;
            }
            for p in &path.points {
                let bb = b.get_or_insert(Bounds { min: *p, max: *p });
                bb.min.x = bb.min.x.min(p.x);
                bb.min.y = bb.min.y.min(p.y);
                bb.max.x = bb.max.x.max(p.x);
                bb.max.y = bb.max.y.max(p.y);
            }
        }
        b
    }

    pub fn stats(&self) -> Stats {
        let mut s = Stats::default();
        let mut pos = P::default();
        for op in &self.ops {
            match *op {
                Op::Line { to, kind, .. } => {
                    add_len(&mut s, kind, pos.dist(to));
                    s.moves += 1;
                    pos = to;
                }
                Op::Arc { to, center, cw, kind, .. } => {
                    add_len(&mut s, kind, arc_length(pos, to, center, cw));
                    s.moves += 1;
                    pos = to;
                }
                Op::TorchOn => s.pierces += 1,
                _ => {}
            }
        }
        s
    }
}

/// An arc error larger than this is not rounding, it is not repaired.
const ARC_REPAIR_MM: f64 = 0.6;

/// Whether grblHAL accepts this arc (the same check as in gcode.c).
pub fn arc_ok(start: P, end: P, center: P) -> bool {
    let (rs, re) = (start.dist(center), end.dist(center));
    let gap = (rs - re).abs();
    rs > 1e-3 && gap <= 0.5 && (gap <= 0.005 || gap <= 0.001 * rs)
}

fn add_len(s: &mut Stats, kind: Kind, l: f64) {
    match kind {
        Kind::Rapid => s.rapid_mm += l,
        Kind::Cut => s.cut_mm += l,
        Kind::Mark => s.mark_mm += l,
    }
}

/// Angle swept by an arc (radians, always positive). A full circle if start = end.
pub fn arc_sweep(start: P, end: P, center: P, cw: bool) -> f64 {
    let a0 = (start.y - center.y).atan2(start.x - center.x);
    let a1 = (end.y - center.y).atan2(end.x - center.x);
    let mut d = if cw { a0 - a1 } else { a1 - a0 };
    while d <= 1e-9 {
        d += std::f64::consts::TAU;
    }
    d
}

/// The point at fraction `t` (0..1) of an arc.
pub fn arc_at(start: P, end: P, center: P, cw: bool, t: f64) -> P {
    arc_turn(start, center, cw, arc_sweep(start, end, center, cw) * t)
}

fn arc_turn(start: P, center: P, cw: bool, angle: f64) -> P {
    let r = start.dist(center);
    let a = (start.y - center.y).atan2(start.x - center.x) + if cw { -angle } else { angle };
    P::new(center.x + r * a.cos(), center.y + r * a.sin())
}

pub fn arc_length(start: P, end: P, center: P, cw: bool) -> f64 {
    start.dist(center) * arc_sweep(start, end, center, cw)
}

pub fn arc_points(start: P, end: P, center: P, cw: bool, tol: f64) -> Vec<P> {
    let r = start.dist(center);
    let sweep = arc_sweep(start, end, center, cw);
    let step = if r > tol { 2.0 * (1.0 - tol / r).acos() } else { sweep };
    let n = (sweep / step.max(1e-3)).ceil().to_usize().unwrap_or(2048).clamp(2, 2048);
    let mut pts: Vec<P> = (0..n).map(|i| arc_turn(start, center, cw, sweep * i as f64 / n as f64)).collect();
    pts.push(end);
    pts
}
