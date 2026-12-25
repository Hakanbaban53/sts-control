//! Built-in 3D parts of the bench, made of bevelled boxes and cylinders. Dimensions in mm, machine axes (x right, y forward, z up);
//! converted to metres and Y up for the screen. This is how the "CLDMSTR-1" model looks; a model with a drawing file comes from `design` instead.

use crate::spec::{Duty, Slats, Spec};
use three_d::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Housing,
    Orange,
    Steel,
    Aluminium,
    Black,
    Copper,
    Slat,
    Ground,
    Red,
    Yellow,
    Person,
}

impl Paint {
    pub fn material_of(self, c: &Context) -> PhysicalMaterial {
        let (r, g, b, metal, rough) = match self {
            Paint::Housing => (44, 52, 64, 0.1, 0.55),
            Paint::Orange => (240, 104, 16, 0.05, 0.42),
            Paint::Steel => (150, 156, 164, 0.85, 0.38),
            Paint::Aluminium => (196, 200, 206, 0.7, 0.42),
            Paint::Black => (24, 25, 28, 0.2, 0.5),
            Paint::Copper => (214, 126, 72, 0.9, 0.3),
            Paint::Slat => (92, 82, 74, 0.55, 0.75),
            Paint::Ground => (58, 61, 66, 0.0, 0.92),
            Paint::Red => (212, 28, 28, 0.05, 0.35),
            Paint::Yellow => (236, 178, 20, 0.05, 0.5),
            Paint::Person => (60, 98, 168, 0.0, 0.8),
        };
        PhysicalMaterial::new_opaque(c, &CpuMaterial { albedo: Srgba::new_opaque(r, g, b), metallic: metal, roughness: rough, ..Default::default() })
    }
}

/// Machine axes (mm) → world (metres, Y up).
pub fn to_world(x: f64, y: f64, z: f64) -> Vec3 {
    vec3(x as f32, z as f32, -y as f32) / 1000.0
}

/// Parts that move together; one mesh for each paint and duty.
#[derive(Default)]
pub struct Group {
    mesh: Vec<(Paint, Option<Duty>, CpuMesh)>,
    /// Duty of what is added from here on.
    duty: Option<Duty>,
}

impl Group {
    fn add_to(&mut self, b: Paint, m: CpuMesh) {
        let duty = self.duty;
        let Some((.., t)) = self.mesh.iter_mut().find(|(k, g, _)| (*k, *g) == (b, duty)) else { return self.mesh.push((b, duty, m)) };
        let number = t.vertex_count() as u32;
        let (Positions::F32(p), Positions::F32(q)) = (&mut t.positions, m.positions) else { return };
        p.extend(q);
        t.normals.get_or_insert_default().extend(m.normals.unwrap_or_default());
        if let (Indices::U32(a), Indices::U32(e)) = (&mut t.indices, m.indices) {
            a.extend(e.iter().map(|i| i + number));
        }
    }

    /// `a` and `b` are opposite corners. The edges are bevelled: they catch the light and the box does not look like cardboard.
    pub fn bbox(&mut self, paint: Paint, a: [f64; 3], b: [f64; 3]) {
        let middle: [f64; 3] = std::array::from_fn(|i| (a[i] + b[i]) / 2.0);
        let half: [f64; 3] = std::array::from_fn(|i| (b[i] - a[i]).abs() / 2.0);
        let bevel = (half.iter().copied().fold(f64::INFINITY, f64::min) * 0.35).min(4.0);
        let mut points: Vec<Vec3> = Vec::new();
        let mut normal: Vec<Vec3> = Vec::new();
        // Point of the corner on the face along axis `e`: full on that axis, a bevel further in on the others
        let corners = |s: [f64; 3], e: usize| -> Vec3 {
            let v: [f64; 3] = std::array::from_fn(|i| middle[i] + s[i] * (half[i] - if i == e { 0.0 } else { bevel }));
            to_world(v[0], v[1], v[2])
        };
        let mid = to_world(middle[0], middle[1], middle[2]);
        let mut face = |k: &[Vec3]| {
            let mut n = (k[1] - k[0]).cross(k[2] - k[0]).normalize();
            let flipped = n.dot(k[0] - mid) < 0.0;
            if flipped {
                n = -n;
            }
            for i in 1..k.len() - 1 {
                let (q, r) = if flipped { (k[i + 1], k[i]) } else { (k[i], k[i + 1]) };
                points.extend([k[0], q, r]);
                normal.extend([n; 3]);
            }
        };
        let s = [-1.0, 1.0];
        for e in 0..3 {
            let (u, v) = ((e + 1) % 3, (e + 2) % 3);
            let marks = |x: f64, y: f64, z: f64| {
                let mut r = [0.0; 3];
                (r[e], r[u], r[v]) = (x, y, z);
                r
            };
            for i in s {
                face(&[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(p, q)| corners(marks(i, p, q), e)));
                for j in s {
                    // bevel between face e and face u
                    face(&[corners(marks(i, j, -1.0), e), corners(marks(i, j, 1.0), e), corners(marks(i, j, 1.0), u), corners(marks(i, j, -1.0), u)]);
                }
            }
        }
        for (x, y, z) in s.into_iter().flat_map(|x| s.into_iter().flat_map(move |y| s.map(move |z| (x, y, z)))) {
            face(&[0, 1, 2].map(|e| corners([x, y, z], e)));
        }
        let number = points.len() as u32;
        self.add_to(paint, CpuMesh { positions: Positions::F32(points), normals: Some(normal), indices: Indices::U32((0..number).collect()), ..Default::default() });
    }

    /// A cylinder from `a` to `b` with closed ends. Conical if `r2` is given.
    pub fn tube(&mut self, paint: Paint, a: [f64; 3], b: [f64; 3], r1: f64, r2: f64) {
        const N: usize = 28;
        let (a, b) = (to_world(a[0], a[1], a[2]), to_world(b[0], b[1], b[2]));
        let (r1, r2) = ((r1 / 1000.0) as f32, (r2 / 1000.0) as f32);
        let dir = (b - a).normalize();
        let side = dir.cross(if dir.y.abs() > 0.9 { Vec3::unit_x() } else { Vec3::unit_y() }).normalize();
        let on = side.cross(dir);
        let (mut points, mut normal) = (Vec::new(), Vec::new());
        let surroundings = |i: usize| {
            let t = i as f32 / N as f32 * std::f32::consts::TAU;
            side * t.cos() + on * t.sin()
        };
        for i in 0..N {
            let (c, d) = (surroundings(i), surroundings(i + 1));
            for (p, n) in [
                (a + c * r1, c),
                (b + c * r2, c),
                (b + d * r2, d),
                (a + c * r1, c),
                (b + d * r2, d),
                (a + d * r1, d),
                (a, -dir),
                (a + c * r1, -dir),
                (a + d * r1, -dir),
                (b, dir),
                (b + d * r2, dir),
                (b + c * r2, dir),
            ] {
                points.push(p);
                normal.push(n);
            }
        }
        let number = points.len() as u32;
        self.add_to(paint, CpuMesh { positions: Positions::F32(points), normals: Some(normal), indices: Indices::U32((0..number).collect()), ..Default::default() });
    }

    fn with_duty(&mut self, g: Duty, add_to: impl FnOnce(&mut Self)) {
        self.duty = Some(g);
        add_to(self);
        self.duty = None;
    }

    pub fn upload_to(self, c: &Context) -> Vec<(Option<Duty>, Gm<Mesh, PhysicalMaterial>)> {
        self.mesh.into_iter().map(|(b, g, m)| (g, Gm::new(Mesh::new(c, &m), two_sided(b.material_of(c))))).collect()
    }
}

pub fn two_sided(m: PhysicalMaterial) -> PhysicalMaterial {
    PhysicalMaterial { render_states: RenderStates { cull: Cull::None, ..Default::default() }, ..m }
}

/// Stepper motor: body, flange, shaft. `dir`: direction of the shaft (0 = x, 1 = y, 2 = z), `s` its sign.
fn motor(g: &mut Group, m: [f64; 3], dir: usize, s: f64) {
    let k = |long0: f64, long1: f64, half: f64| {
        let (mut a, mut b) = (m.map(|v| v - half), m.map(|v| v + half));
        (a[dir], b[dir]) = (m[dir] + s * long0, m[dir] + s * long1);
        (a, b)
    };
    let (a, b) = k(-76.0, -8.0, 28.0);
    g.bbox(Paint::Black, a, b);
    for (p, q) in [(-84.0, -76.0), (-8.0, 0.0)] {
        let (a, b) = k(p, q, 28.5);
        g.bbox(Paint::Aluminium, a, b);
    }
    let (mut a, mut b) = (m, m);
    b[dir] += s * 24.0;
    a[dir] -= s * 2.0;
    g.tube(Paint::Steel, a, b, 4.0, 4.0);
}

pub fn ground(t: &Spec) -> Group {
    let (mut g, place) = (Group::default(), -t.chassis.table_z);
    g.bbox(Paint::Ground, [-2600.0, -2600.0, place - 40.0], [t.travel.x + 2600.0, t.travel.y + 2600.0, place]);
    g
}

/// Surroundings present in every model: the ground and the posts of the area sensor.
pub fn surroundings(t: &Spec) -> Group {
    let mut g = Group::default();
    let (cx, cy, place, p) = (t.travel.x, t.travel.y, -t.chassis.table_z, t.sensor.margin);
    for (x, y) in [(-p, -p), (cx + p, -p), (cx + p, cy + p), (-p, cy + p)] {
        g.tube(Paint::Yellow, [x, y, place], [x, y, place + 1150.0], 28.0, 28.0);
        g.tube(Paint::Black, [x, y, place], [x, y, place + 14.0], 90.0, 90.0);
        g.bbox(Paint::Black, [x - 34.0, y - 34.0, place + 300.0], [x + 34.0, y + 34.0, place + 1100.0]);
    }
    g
}

/// If the drawing has no legs: posts from the ground to the points `[x, y, top z]`.
pub fn legs(t: &Spec, leg: &[[f64; 3]]) -> Group {
    let mut g = Group::default();
    let place = -t.chassis.table_z;
    for [x, y, upper] in leg {
        g.bbox(Paint::Housing, [x - 40.0, y - 40.0, place + 10.0], [x + 40.0, y + 40.0, *upper]);
        g.tube(Paint::Black, [*x, *y, place], [*x, *y, place + 12.0], 62.0, 56.0);
    }
    g
}

/// Things that stay put: table, water tank, X rails, panel, plasma source.
pub fn fixed(t: &Spec) -> Group {
    let mut g = Group::default();
    let (cx, cy, place) = (t.travel.x, t.travel.y, -t.chassis.table_z);
    let (k, floor) = (t.sheet.thickness, t.sheet.thickness + t.chassis.tank);
    // Slats and their frame
    let half = Slats::WIDTH / 2.0;
    for x in t.chassis.slats.slats_at(cx + 20.0) {
        g.bbox(Paint::Slat, [x - half, -60.0, -k - t.chassis.slats.height], [x + half, cy + 60.0, -k]);
    }
    for y in [-68.0, cy + 60.0] {
        g.bbox(Paint::Housing, [-70.0, y, -floor - 2.0], [cx + 70.0, y + 8.0, -k - 6.0]);
    }
    for x in [-70.0, cx + 62.0] {
        g.bbox(Paint::Housing, [x, -68.0, -floor - 2.0], [x + 8.0, cy + 68.0, -k - 6.0]);
    }
    g.bbox(Paint::Steel, [-66.0, -64.0, -floor - 8.0], [cx + 66.0, cy + 64.0, -floor]);
    // Legs and braces
    for x in [-120.0, cx / 2.0, cx + 120.0] {
        for y in [-150.0, cy + 150.0] {
            g.bbox(Paint::Housing, [x - 40.0, y - 40.0, place + 30.0], [x + 40.0, y + 40.0, -60.0]);
            g.tube(Paint::Steel, [x, y, place + 8.0], [x, y, place + 34.0], 12.0, 12.0);
            g.tube(Paint::Black, [x, y, place], [x, y, place + 10.0], 42.0, 36.0);
        }
        g.bbox(Paint::Housing, [x - 30.0, -112.0, place + 190.0], [x + 30.0, cy + 112.0, place + 250.0]);
    }
    // X beams, linear rails, rack
    for (y, ic) in [(-150.0, 1.0), (cy + 150.0, -1.0)] {
        g.bbox(Paint::Housing, [-260.0, y - 40.0, -60.0], [cx + 260.0, y + 40.0, 20.0]);
        g.bbox(Paint::Steel, [-250.0, y - 11.0, 20.0], [cx + 250.0, y + 11.0, 38.0]);
        g.bbox(Paint::Aluminium, [-250.0, y + ic * 40.0, -10.0], [cx + 250.0, y + ic * 54.0, 6.0]);
        for x in [-256.0, cx + 244.0] {
            g.bbox(Paint::Red, [x, y - 24.0, 20.0], [x + 12.0, y + 24.0, 64.0]);
        }
    }
    // Control panel and its stand
    let (px, py) = (cx + 420.0, -330.0);
    g.bbox(Paint::Housing, [px - 30.0, py - 20.0, place], [px + 30.0, py + 40.0, 40.0]);
    g.bbox(Paint::Housing, [px - 200.0, py - 160.0, place], [px + 200.0, py + 180.0, place + 16.0]);
    g.bbox(Paint::Housing, [px - 210.0, py - 60.0, 20.0], [px + 210.0, py + 90.0, 330.0]);
    g.bbox(Paint::Black, [px - 180.0, py - 66.0, 130.0], [px + 70.0, py - 58.0, 305.0]);
    g.bbox(Paint::Yellow, [px + 92.0, py - 68.0, 55.0], [px + 192.0, py - 58.0, 155.0]);
    // Plasma source
    let (kx, ky) = (cx + 520.0, cy * 0.55);
    g.bbox(Paint::Orange, [kx - 160.0, ky - 260.0, place + 60.0], [kx + 160.0, ky + 260.0, place + 560.0]);
    g.bbox(Paint::Black, [kx - 164.0, ky - 200.0, place + 330.0], [kx - 156.0, ky + 200.0, place + 500.0]);
    for i in 0..6 {
        let z = place + 120.0 + 26.0 * i as f64;
        g.bbox(Paint::Black, [kx - 164.0, ky - 180.0, z], [kx - 157.0, ky + 180.0, z + 10.0]);
    }
    for y in [ky - 190.0, ky + 190.0] {
        g.tube(Paint::Black, [kx - 176.0, y, place + 60.0], [kx + 176.0, y, place + 60.0], 60.0, 60.0);
    }
    // Post of the warning lamp
    g.tube(Paint::Aluminium, [px - 160.0, py + 60.0, 330.0], [px - 160.0, py + 60.0, 430.0], 10.0, 10.0);
    // Emergency stop button
    g.with_duty(Duty::Estop, |g| {
        let (x, y) = (px + 142.0, py - 68.0);
        g.tube(Paint::Black, [x, y, 105.0], [x, y - 16.0, 105.0], 17.0, 17.0);
        g.tube(Paint::Red, [x, y - 14.0, 105.0], [x, y - 34.0, 105.0], 34.0, 30.0);
    });
    g
}

/// Gantry: moves in X. x = 0 is the axis of the torch.
pub fn gantry(t: &Spec) -> Group {
    let mut g = Group::default();
    let (cy, z) = (t.travel.y, t.chassis.gantry_z);
    g.bbox(Paint::Orange, [70.0, -200.0, z], [150.0, cy + 200.0, z + 130.0]);
    for zz in [z + 22.0, z + 96.0] {
        g.bbox(Paint::Steel, [54.0, -180.0, zz], [70.0, cy + 180.0, zz + 15.0]);
    }
    g.bbox(Paint::Aluminium, [58.0, -180.0, z + 58.0], [70.0, cy + 180.0, z + 74.0]);
    for (y, outside, m) in [(-150.0, -1.0, Duty::MotorX), (cy + 150.0, 1.0, Duty::MotorX2)] {
        g.bbox(Paint::Housing, [10.0, y - 14.0, 66.0], [210.0, y + 14.0, z + 60.0]);
        g.bbox(Paint::Housing, [10.0, y - 50.0, 52.0], [210.0, y + 50.0, 72.0]);
        for x in [30.0, 140.0] {
            g.bbox(Paint::Aluminium, [x, y - 30.0, 24.0], [x + 60.0, y + 30.0, 54.0]);
        }
        g.with_duty(m, |g| motor(g, [110.0, y + outside * 22.0, 110.0], 1, -outside));
    }
    // Cable duct
    g.bbox(Paint::Black, [90.0, -180.0, z + 130.0], [140.0, cy + 180.0, z + 136.0]);
    g
}

/// Carriage: moves in Y on the gantry. y = 0 is the axis of the torch.
pub fn carriage(t: &Spec) -> Group {
    let mut g = Group::default();
    let z = t.chassis.gantry_z;
    g.bbox(Paint::Housing, [30.0, -75.0, z - 6.0], [44.0, 75.0, z + 140.0]);
    for y in [-52.0, 22.0] {
        for zz in [z + 16.0, z + 90.0] {
            g.bbox(Paint::Aluminium, [40.0, y, zz], [60.0, y + 30.0, zz + 27.0]);
        }
    }
    g.with_duty(Duty::MotorY, |g| motor(g, [30.0, 42.0, z + 170.0], 0, 1.0));
    // Z axis: body, lead screw, motor on top
    g.bbox(Paint::Aluminium, [14.0, -42.0, z - 110.0], [30.0, 42.0, z + 190.0]);
    g.tube(Paint::Steel, [0.0, 0.0, z - 90.0], [0.0, 0.0, z + 176.0], 6.0, 6.0);
    g.bbox(Paint::Housing, [-28.0, -40.0, z + 176.0], [30.0, 40.0, z + 190.0]);
    g.with_duty(Duty::MotorZ, |g| motor(g, [0.0, 0.0, z + 198.0], 2, -1.0));
    // Cable chain
    for i in 0..9 {
        let a = i as f64 / 8.0 * std::f64::consts::PI;
        let (y, zz) = (-110.0 - 46.0 * a.sin(), z + 182.0 - 46.0 * a.cos());
        g.bbox(Paint::Black, [92.0, y - 11.0, zz - 9.0], [138.0, y + 11.0, zz + 9.0]);
    }
    g
}

/// Head: goes up and down in Z. z = 0 is the nozzle tip.
pub fn head(t: &Spec) -> Group {
    let mut g = Group::default();
    let upper = t.chassis.gantry_z - 60.0;
    g.bbox(Paint::Housing, [-14.0, -36.0, upper - 60.0], [14.0, 36.0, upper + 34.0]);
    g.bbox(Paint::Aluminium, [-34.0, -26.0, 96.0], [-14.0, 26.0, upper + 10.0]);
    g.bbox(Paint::Aluminium, [-30.0, -24.0, 104.0], [24.0, 24.0, 126.0]);
    // Torch: body, shield, nozzle
    g.tube(Paint::Black, [0.0, 0.0, 58.0], [0.0, 0.0, 178.0], 17.0, 17.0);
    g.tube(Paint::Orange, [0.0, 0.0, 132.0], [0.0, 0.0, 150.0], 18.5, 18.5);
    g.tube(Paint::Black, [0.0, 0.0, 26.0], [0.0, 0.0, 58.0], 14.0, 17.0);
    g.tube(Paint::Copper, [0.0, 0.0, 6.0], [0.0, 0.0, 26.0], 8.5, 13.0);
    g.tube(Paint::Copper, [0.0, 0.0, 0.0], [0.0, 0.0, 6.0], 4.0, 8.5);
    g
}

/// Torch hose: an arc from the head to the top of the gantry.
pub fn hose(t: &Spec, head_z: f64) -> Group {
    let mut g = Group::default();
    let z = t.chassis.gantry_z;
    let (a, b) = ([0.0, 0.0, 176.0 + head_z], [116.0, -90.0, z + 140.0]);
    let (k1, k2) = ([-70.0, -20.0, z + 330.0], [60.0, -80.0, z + 420.0]);
    let points = |s: f64| -> [f64; 3] {
        let u = 1.0 - s;
        std::array::from_fn(|i| u * u * u * a[i] + 3.0 * u * u * s * k1[i] + 3.0 * u * s * s * k2[i] + s * s * s * b[i])
    };
    for i in 0..16 {
        g.tube(Paint::Black, points(i as f64 / 16.0), points((i as f64 + 1.15) / 16.0), 9.0, 9.0);
    }
    g
}

/// One tier of the warning lamp: 0 green, 1 orange, 2 red.
pub fn lamp(t: &Spec, factor: usize) -> CpuMesh {
    let mut g = Group::default();
    let (x, y, z) = (t.travel.x + 260.0, -270.0, 430.0 + 46.0 * factor as f64);
    g.tube(Paint::Black, [x, y, z], [x, y, z + 42.0], 26.0, 26.0);
    g.mesh.remove(0).2
}

/// Someone who enters the area; the soles of the feet are at (0, 0, ground).
pub fn person(t: &Spec) -> Group {
    let mut g = Group::default();
    let y = -t.chassis.table_z;
    for s in [-1.0, 1.0] {
        g.tube(Paint::Housing, [s * 95.0, 0.0, y + 60.0], [s * 90.0, 0.0, y + 860.0], 62.0, 82.0);
        g.bbox(Paint::Black, [s * 95.0 - 48.0, -80.0, y], [s * 95.0 + 48.0, 170.0, y + 75.0]);
        g.tube(Paint::Person, [s * 235.0, 0.0, y + 1400.0], [s * 270.0, 60.0, y + 880.0], 52.0, 40.0);
    }
    g.tube(Paint::Person, [0.0, 0.0, y + 830.0], [0.0, 0.0, y + 1460.0], 165.0, 205.0);
    g.tube(Paint::Copper, [0.0, 0.0, y + 1455.0], [0.0, 0.0, y + 1540.0], 58.0, 58.0);
    g.tube(Paint::Copper, [0.0, 0.0, y + 1530.0], [0.0, 0.0, y + 1690.0], 88.0, 92.0);
    g.tube(Paint::Yellow, [0.0, 0.0, y + 1680.0], [0.0, 0.0, y + 1770.0], 118.0, 78.0);
    g
}
