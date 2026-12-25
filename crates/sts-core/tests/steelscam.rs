//! The same drawing saved twice by SteelsCAM V0.1.3, as ESSI and as AJAN G-code: both must give the same path. The drawings
//! are ours, made for this test.

use sts_core::{Kind, P, Program, load};

macro_rules! drawing {
    ($name:literal) => {
        ($name, include_bytes!(concat!("fixtures/", $name, ".mpg")).as_slice(), include_bytes!(concat!("fixtures/", $name, ".nc")).as_slice())
    };
}

/// Farthest that `path` gets from `other`, in mm.
fn distance(path: &[P], other: &[P]) -> f64 {
    let to_segment = |p: P, a: P, b: P| {
        let d = b - a;
        let length = d.x * d.x + d.y * d.y;
        let t = if length < 1e-12 { 0.0 } else { (((p.x - a.x) * d.x + (p.y - a.y) * d.y) / length).clamp(0.0, 1.0) };
        p.dist(a.lerp(b, t))
    };
    path.iter().map(|p| other.windows(2).map(|s| to_segment(*p, s[0], s[1])).fold(f64::MAX, f64::min)).fold(0.0, f64::max)
}

fn worked(p: &Program) -> Vec<(Kind, Vec<P>)> {
    p.paths(0.01).into_iter().filter(|p| p.kind != Kind::Rapid).map(|p| (p.kind, p.points)).collect()
}

#[test]
fn essi_and_gcode_of_one_drawing_give_one_path() {
    for (name, essi, gcode) in [drawing!("concave-corners"), drawing!("marking"), drawing!("slot-and-holes")] {
        let (essi, gcode) = (load("a.mpg", essi), load("a.nc", gcode));
        assert_eq!((essi.lost_moves, essi.warnings.len(), gcode.warnings.len()), (0, 0, 0), "{name}: {:?}", essi.warnings);
        assert_eq!(essi.stats().pierces, gcode.stats().pierces, "{name}");
        // The G-code follows the last millimetre of a contour again with the torch already off, the ESSI with the torch on
        let everywhere: Vec<P> = gcode.paths(0.01).into_iter().flat_map(|p| p.points).collect();
        let (a, b) = (worked(&essi), worked(&gcode));
        assert_eq!(a.len(), b.len(), "{name}");
        for ((kind_a, a), (kind_b, b)) in a.iter().zip(&b) {
            assert_eq!(kind_a, kind_b, "{name}");
            let off = distance(a, &everywhere).max(distance(b, a));
            assert!(off < 0.02, "{name}: {off} mm apart");
        }
    }
}

#[test]
fn bevelled_part_is_read_as_a_straight_cut() {
    let p = load("a.mpg", include_bytes!("fixtures/bevel.mpg"));
    assert_eq!((p.lost_moves, p.stats().pierces), (0, 2));
    let sheet = p.sheet.unwrap();
    assert_eq!((sheet.width, sheet.height, sheet.thickness), (1000.0, 500.0, Some(0.5)));
}
