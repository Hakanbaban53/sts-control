//! Jobs made at random (from a fixed seed, so a failure repeats): what goes to the machine is the part that was drawn,
//! also after placing it and after resuming from any point.

use sts_core::export::to_grbl;
use sts_core::gcode::{Dialect, parse};
use sts_core::job::{Approach, CutIndex, Transform, resume};
use sts_core::{ExportOptions, Format, Kind, MarkMode, Op, P, Program};

struct Rng(u64);

impl Rng {
    /// 0..1
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 12) as f64 / (1u64 << 52) as f64
    }
    /// 1..=n
    fn up_to(&mut self, n: u64) -> u64 {
        self.unit();
        1 + (self.0 >> 12) % n
    }
    fn within(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
    fn yes(&mut self, chance: f64) -> bool {
        self.unit() < chance
    }
}

/// A few contours of lines and arcs of every size, full circles too.
fn job(r: &mut Rng) -> Program {
    let mut p = Program::new("random", Format::GCode);
    for _ in 0..r.up_to(4) {
        let mark = r.yes(0.2);
        let (on, off, kind) = if mark { (Op::MarkOn, Op::MarkOff, Kind::Mark) } else { (Op::TorchOn, Op::TorchOff, Kind::Cut) };
        let mut pos = P::new(r.within(0.0, 900.0), r.within(0.0, 700.0));
        p.ops.push(Op::Line { to: pos, kind: Kind::Rapid, feed: None });
        p.ops.push(on);
        if r.yes(0.3) {
            p.ops.push(Op::Dwell(0.3));
        }
        for _ in 0..r.up_to(6) {
            let size = 10f64.powf(r.within(-1.0, 2.5));
            let turn = r.within(0.0, std::f64::consts::TAU);
            let feed = Some(r.within(200.0, 3000.0).round());
            if r.yes(0.5) {
                pos = pos + P::new(size * turn.cos(), size * turn.sin());
                p.ops.push(Op::Line { to: pos, kind, feed });
            } else {
                let center = pos + P::new(size * turn.cos(), size * turn.sin());
                let cw = r.yes(0.5);
                let angle = turn + std::f64::consts::PI + r.within(0.05, 6.2) * if cw { -1.0 } else { 1.0 };
                if !r.yes(0.2) {
                    pos = center + P::new(size * angle.cos(), size * angle.sin());
                }
                p.ops.push(Op::Arc { to: pos, center, cw, kind, feed });
            }
        }
        p.ops.push(off);
    }
    p
}

/// Two programs burn the same path: as long as each other, and no point of one is off the other. The first is taken from `from` mm on.
fn same(a: &Program, a_marks: bool, from: f64, b: &Program, what: &str) {
    let (ia, ib) = (CutIndex::new(a, a_marks), CutIndex::new(b, true));
    let left = ia.total() - from;
    assert!((left - ib.total()).abs() < 0.05, "{what}: {} mm instead of {left}", ib.total());
    for i in 0..=200 {
        let part = f64::from(i) / 200.0;
        let (pa, pb) = (ia.point_at(a, from + left * part).unwrap(), ib.point_at(b, ib.total() * part).unwrap());
        assert!(ib.nearest(pa).unwrap().1 < 0.06, "{what}: {pa:?} is not cut");
        assert!(ia.nearest(pb).unwrap().1 < 0.06, "{what}: {pb:?} should not be cut");
    }
}

#[test]
fn the_machine_gets_the_part_that_was_drawn() {
    for seed in 1..=150_u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let p = job(&mut r);
        let marks = r.yes(0.5);
        let opt = ExportOptions { mark: if marks { MarkMode::Cut } else { MarkMode::Skip }, ..Default::default() };
        let ix = CutIndex::new(&p, marks);
        if ix.total() < 1.0 {
            continue;
        }
        let read = |p: &Program| parse("back", &to_grbl(p, &opt).join("\n"), Dialect::Generic);
        same(&p, marks, 0.0, &read(&p), &format!("seed {seed}"));
        assert_eq!(read(&p).stats().pierces, ix.contour_starts().len(), "seed {seed}");

        // Placed: mirrored, turned and moved
        let t = Transform { mirror_x: r.yes(0.5), mirror_y: r.yes(0.5), rotate_deg: r.within(-180.0, 180.0), offset: P::new(r.within(-50.0, 50.0), 3.0) };
        let moved = p.transformed(&t);
        same(&moved, marks, 0.0, &read(&moved), &format!("seed {seed} placed"));
        for q in [0.1, 0.5, 0.9].map(|f| ix.total() * f) {
            let (a, b) = (t.apply(ix.point_at(&p, q).unwrap()), CutIndex::new(&moved, marks).point_at(&moved, q).unwrap());
            assert!(a.dist(b) < 1e-6, "seed {seed}: {a:?} {b:?}");
        }

        // Resumed: exactly the rest, from the place that was asked for
        let d = r.within(0.0, ix.total() * 0.999);
        for approach in [Approach::Direct, Approach::AlongPath] {
            let rest = resume(&p, d, approach, marks).unwrap();
            let what = format!("seed {seed} from {d:.3} of {:.3} {approach:?}", ix.total());
            same(&p, marks, d, &read(&rest), &what);
        }
    }
}

/// Stopped at a random moment, from the SD card or line by line: the journal knows where the cut ended.
#[test]
fn the_journal_knows_where_a_random_stop_was() {
    use sts_core::demo::Demo;
    use sts_core::desk::Desk;
    sts_core::DATA_DIR.get_or_init(|| std::env::temp_dir().join(format!("sts-random-data-{}", std::process::id())));
    for seed in 1..=150_u64 {
        let mut r = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let mut d = Desk::new(Default::default());
        d.pending = None;
        d.connect(Box::new(Demo::new()));
        d.load("random.nc", to_grbl(&job(&mut r), &ExportOptions::default()).join("\n").as_bytes());
        let mut now = 0.0;
        let mut run = |d: &mut Desk, s: f64, done: &mut dyn FnMut(&Desk) -> bool| {
            let end = now + s;
            while now < end && !done(d) {
                now += 0.02;
                d.poll(now);
                d.tick();
            }
        };
        run(&mut d, 3.0, &mut |_| false);
        d.use_sd = r.yes(0.5);
        // Between two reports the way is measured as a straight line, so small circles come out too short; with quick reports less so
        let (every, slack) = if r.yes(0.5) { (0.02, 0.02) } else { (0.1, 0.25) };
        d.ctl.as_mut().unwrap().status_interval = every;
        if d.blocking_issue() || d.cut_ix.total() < 5.0 {
            continue;
        }
        d.start_job();
        let stop_at = r.unit() * d.cut_ix.total();
        let (mut burnt, mut last): (f64, Option<P>) = (0.0, None);
        run(&mut d, 4000.0, &mut |d| {
            let at = d.torch().then(|| d.tool_pos()).flatten();
            if let (Some(a), Some(b)) = (last, at) {
                burnt += a.dist(b);
            }
            last = at;
            burnt > stop_at || !d.running() && burnt > 0.0
        });
        if !d.running() {
            continue;
        }
        d.stop();
        run(&mut d, 1.0, &mut |_| false);
        let what = format!("seed {seed}, sd {}", d.use_sd);
        let j = d.pending.clone().unwrap_or_else(|| panic!("{what}: nothing to resume"));
        let at = j.cut_mm;
        // Stopped at the very end of a contour it goes on with the next one: the place just before counts too
        let place = |x: f64| d.cut_ix.point_at(d.program.as_ref().unwrap(), x).unwrap();
        let off = last.map_or(0.0, |p| p.dist(place(at)).min(p.dist(place(at - 0.01))));
        assert!(off < 1.0 && (at - burnt).abs() < 8.0 + burnt * slack, "{what}: burnt {burnt:.1} mm, resumes at {at:.1}, {off:.2} mm away");
    }
}
