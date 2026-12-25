//! 3D picture of the bench. Reads the [`World`] every frame and writes nothing back (it only marks the tiles it has drawn).

use crate::design::{Design, Geo};
use crate::fall::Fall;
use crate::shadow::Sun;
use crate::shape::{self, Group, Paint, to_world, two_sided};
use crate::sheet::{CELL, EMPTY_CELL, GROOVE, METAL, Part, TILE};
use crate::spec::{Duty, Motion, Sheet as SheetSpec, Spec};
use crate::world::{COOL_US, CutArc, World};
use std::collections::HashMap;
use three_d::*;

type Body = Gm<Mesh, PhysicalMaterial>;

/// Vertical angle the camera sees (degrees).
const FIELD: f32 = 38.0;

/// A part of the machine: how it moves and what it does.
struct Element {
    g: Body,
    motion: Motion,
    duty: Option<Duty>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Overview,
    Torch,
    Top,
}

/// A camera turned with the mouse: angle and distance around the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitCamera {
    pub view: View,
    target: Vec3,
    /// Horizontal and vertical angle (radians).
    angle: (f32, f32),
    /// Times the distance at which the view fits the window.
    zoom: f32,
    /// Half of the machine's size, from the floor up (m).
    half: Vec3,
}

impl OrbitCamera {
    pub fn new(b: View, t: &Spec) -> Self {
        // The rails, the panel and the legs reach this far outside the travel and the table
        const AROUND: f64 = 200.0;
        let [x0, y0, x1, y1] = t.table();
        let low = to_world(x0.min(0.0) - AROUND, y0.min(0.0) - AROUND, -t.chassis.table_z);
        let high = to_world(x1.max(t.travel.x) + AROUND, y1.max(t.travel.y) + AROUND, t.chassis.gantry_z);
        let (middle, half) = ((low + high) / 2.0, high - low);
        let half = vec3(half.x.abs(), half.y.abs(), half.z.abs()) / 2.0;
        let target = match b {
            View::Overview => middle,
            View::Torch => vec3(0.0, 0.03, 0.0), // added to the place of the torch
            View::Top => vec3(middle.x, 0.0, middle.z),
        };
        Self { view: b, target, angle: Self::first_angle(b), zoom: 1.0, half }
    }
    fn first_angle(b: View) -> (f32, f32) {
        match b {
            View::Overview => (0.62, 0.5),
            View::Torch => (-0.75, 0.5),
            View::Top => (0.0, 1.54),
        }
    }
    /// From the target to the eye.
    fn direction((side, up): (f32, f32)) -> Vec3 {
        let ((ys, yc), (ds, dc)) = (side.sin_cos(), up.sin_cos());
        vec3(ys * dc, ds, yc * dc)
    }
    /// Distance at which the whole machine is inside the window, seen from the first angle: turning the picture does not zoom it.
    fn fitting_distance(&self, aspect: f32) -> f32 {
        if self.view == View::Torch {
            return 0.42;
        }
        let back = Self::direction(Self::first_angle(self.view));
        let right = Vec3::unit_y().cross(back).normalize();
        let up = back.cross(right);
        let tall = (FIELD / 2.0).to_radians().tan();
        // Seen from above only the table matters, not the floor
        let half = if self.view == View::Top { vec3(self.half.x, 0.0, self.half.z) } else { self.half };
        let corners = (0..8).map(|i| vec3(half.x * sign(i & 1), half.y * sign(i & 2), half.z * sign(i & 4)));
        corners.map(|p| p.dot(back) + (p.dot(right).abs() / (tall * aspect)).max(p.dot(up).abs() / tall)).fold(0.0, f32::max)
    }
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.angle.0 -= dx * 0.006;
        self.angle.1 = (self.angle.1 + dy * 0.006).clamp(-0.1, 1.55);
    }
    /// `aspect`: width of the window over its height.
    pub fn pan(&mut self, dx: f32, dy: f32, aspect: f32) {
        let (s, c) = self.angle.0.sin_cos();
        let k = self.fitting_distance(aspect) * self.zoom * 0.0011;
        self.target += vec3(-c * dx - s * dy, 0.0, s * dx - c * dy) * k;
    }
    pub fn zoom(&mut self, d: f32) {
        self.zoom = (self.zoom * (-d * 0.0022).exp()).clamp(0.05, 2.5);
    }
    pub fn camera(&self, v: Viewport, torch: Vec3) -> Camera {
        let target = if self.view == View::Torch { torch + self.target } else { self.target };
        let corner = target + Self::direction(self.angle) * (self.fitting_distance(v.aspect()) * self.zoom).max(0.12);
        let (ys, yc) = self.angle.0.sin_cos();
        let up = if self.angle.1 > 1.5 { vec3(-ys, 0.0, -yc) } else { Vec3::unit_y() };
        Camera::new_perspective(v, corner, target, up, degrees(FIELD), 0.02, 40.0)
    }
}

fn sign(bit: i32) -> f32 {
    if bit == 0 { -1.0 } else { 1.0 }
}

/// A textured square of the sheet or of a fallen part.
struct Tile {
    upper: Gm<Mesh, Cutout>,
    bottom: Gm<Mesh, Cutout>,
}

/// A material whose empty texels (alpha 0) are not drawn at all. In a transparent material a hole would write depth too and hide the part behind it.
struct Cutout(PhysicalMaterial);

impl Material for Cutout {
    fn fragment_shader_source(&self, lights: &[&dyn Light]) -> String {
        format!("#define ALPHACUT\nconst float acut = 0.5;\n{}", self.0.fragment_shader_source(lights))
    }
    fn id(&self) -> EffectMaterialId {
        EffectMaterialId(1)
    }
    fn use_uniforms(&self, program: &Program, viewer: &dyn Viewer, lights: &[&dyn Light]) {
        self.0.use_uniforms(program, viewer, lights);
    }
    fn render_states(&self) -> RenderStates {
        self.0.render_states()
    }
    fn material_type(&self) -> MaterialType {
        MaterialType::Opaque
    }
}

struct Falling {
    g: Tile,
    /// Cut side faces: the part looks solid through the thickness of the sheet.
    side: Body,
    us: u64,
    fall: Fall,
    /// Weight (kg) until it has landed.
    flying: Option<f32>,
    /// Middle of the underside: it turns here.
    middle: Vec3,
    /// Where it was when it came loose: the falling part stays put even if the sheet is moved later.
    place: [Mat4; 2],
}

#[derive(Clone, Copy)]
struct Spark {
    p: Vec3,
    v: Vec3,
    life: f32,
}

/// Everything that changes the picture (except cuts, falling parts and fire: those are in `live`).
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    place: (f64, f64, f64),
    offset: f64,
    losing: [bool; 3],
    /// Emergency stop, torch, person in the area.
    lights_on: [bool; 3],
    sheet: SheetSpec,
}

pub struct Scene {
    c: Context,
    t: Spec,
    machine: Vec<Element>,
    /// Where a machine from a drawing is drawn relative to zero (mm).
    origin: [f64; 3],
    ground: Vec<Body>,
    /// Legs of a machine from a drawing, and the posts of the area sensor.
    surroundings: Vec<Body>,
    person: Vec<Body>,
    /// Parts picked for marking.
    selected: Vec<(Motion, Gm<Mesh, ColorMaterial>)>,
    lamp: Vec<Body>,
    shown_sheet: SheetSpec,
    tiles: Vec<Tile>,
    edges: Vec<Body>,
    parts: Vec<Falling>,
    /// Weights of the parts that have landed since the last look.
    landed: Vec<f32>,
    /// Inner faces of the holes that dropped parts left in the sheet.
    hole_walls: Vec<Body>,
    embers: Gm<InstancedMesh, ColorMaterial>,
    beam: Gm<InstancedMesh, ColorMaterial>,
    curtain: Gm<Mesh, ColorMaterial>,
    sparks: Vec<Spark>,
    sun: Sun,
    fill_light: DirectionalLight,
    ambient: AmbientLight,
    arc: PointLight,
    shadow_stale: bool,
    /// What was drawn last: if nothing changed the frame is not drawn again.
    status: Pose,
    last: Option<(OrbitCamera, u32, u32)>,
    image: Option<Texture2D>,
    /// Something is moving: the screen should refresh often.
    live: bool,
    /// Edges are smoothed here: the window itself does not offer it on every driver.
    canvas: Option<RenderTargetMultisample<[u8; 4], f32>>,
    last_us: u64,
    seed: u32,
}

impl Scene {
    /// `drawing`: a machine drawn elsewhere; the built-in parts if there is none.
    /// `drawing`: the machine drawn elsewhere and what [`merge`] made of it.
    pub fn new(c: &Context, d: &World, drawing: Option<(&Design, &[Merged])>) -> Self {
        let t = d.t.clone();
        let plain = |g: Group| -> Vec<Body> { g.upload_to(c).into_iter().map(|(_, g)| g).collect() };
        let machine = drawing.map_or_else(|| built_in_machine(c, &t, d.z), |(_, parts)| drawn_machine(c, parts));
        let glowing =
            |blend| ColorMaterial { color: Srgba::WHITE, render_states: RenderStates { blend, write_mask: WriteMask::COLOR, ..Default::default() }, is_transparent: true, ..Default::default() };
        let cube_mesh = CpuMesh::cube();
        let p = t.sensor.margin;
        let mut band = CpuMesh::default();
        let (mut points, mut order) = (Vec::new(), Vec::new());
        let k = [(-p, -p), (t.travel.x + p, -p), (t.travel.x + p, t.travel.y + p), (-p, t.travel.y + p)];
        for i in 0..4 {
            let (a, b) = (k[i], k[(i + 1) % 4]);
            for z in [350.0, 700.0, 1050.0] {
                let n = points.len() as u32;
                for (q, dz) in [(a, 0.0), (b, 0.0), (b, 7.0), (a, 7.0)] {
                    points.push(to_world(q.0, q.1, z - t.chassis.table_z + dz));
                }
                order.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
            }
        }
        band.positions = Positions::F32(points);
        band.indices = Indices::U32(order);
        let ground = plain(shape::ground(&t));
        let surroundings: Vec<_> = plain(shape::surroundings(&t)).into_iter().chain(t.design.iter().flat_map(|c| plain(shape::legs(&t, &c.leg)))).collect();
        let origin = drawing.map_or([0.0; 3], |(z, _)| z.origin);
        let mut bbox = AxisAlignedBoundingBox::EMPTY;
        surroundings.iter().for_each(|g| bbox.expand_with_aabb(g.aabb()));
        for (e, tip_at) in machine.iter().flat_map(|e| [(0.0, 0.0, 100.0), (t.travel.x, t.travel.y, 0.0)].map(|tip_at| (e, tip_at))) {
            bbox.expand_with_aabb(e.g.aabb().transformed(Mat4::from_translation(move_to(e.motion, tip_at, origin))));
        }
        let mut s = Self {
            machine,
            origin,
            ground,
            surroundings,
            person: plain(shape::person(&t)),
            selected: Vec::new(),
            // The warning lamp stands on the panel of the built-in machine; with another drawing it would float
            lamp: (0..if drawing.is_some() { 0 } else { 3 }).map(|i| Gm::new(Mesh::new(c, &shape::lamp(&t, i)), Paint::Black.material_of(c))).collect(),
            shown_sheet: t.sheet,
            tiles: Vec::new(),
            edges: Vec::new(),
            parts: Vec::new(),
            landed: Vec::new(),
            hole_walls: Vec::new(),
            embers: Gm::new(InstancedMesh::new(c, &Instances::default(), &cube_mesh), glowing(Blend::TRANSPARENCY)),
            beam: Gm::new(InstancedMesh::new(c, &Instances::default(), &cube_mesh), glowing(Blend::ADD)),
            curtain: Gm::new(
                Mesh::new(c, &band),
                ColorMaterial {
                    render_states: RenderStates { cull: Cull::None, blend: Blend::TRANSPARENCY, write_mask: WriteMask::COLOR, ..Default::default() },
                    is_transparent: true,
                    ..Default::default()
                },
            ),
            sparks: Vec::new(),
            sun: Sun::new(c, 3.1, Srgba::new_opaque(255, 246, 232), vec3(-0.45, -1.0, -0.55), bbox),
            fill_light: DirectionalLight::new(c, 0.9, Srgba::new_opaque(170, 196, 255), vec3(0.7, -0.5, 0.35)),
            ambient: AmbientLight::new(c, 0.55, Srgba::new_opaque(214, 224, 240)),
            arc: PointLight::new(c, 0.0, Srgba::new_opaque(150, 196, 255), Vec3::zero(), Attenuation { constant: 0.15, linear: 1.0, quadratic: 26.0 }),
            shadow_stale: true,
            status: Pose { place: (f64::NAN, 0.0, 0.0), offset: 0.0, losing: [false; 3], lights_on: [false; 3], sheet: t.sheet },
            last: None,
            image: None,
            live: true,
            canvas: None,
            last_us: d.us,
            seed: 7,
            c: c.clone(),
            t,
        };
        s.setup_sheet();
        s
    }

    fn setup_sheet(&mut self) {
        let (o, c) = (self.shown_sheet, self.c.clone());
        let (nx, ny) = ((o.x / CELL).ceil() as usize, (o.y / CELL).ceil() as usize);
        self.parts.clear();
        self.hole_walls.clear();
        self.tiles =
            (0..ny.div_ceil(TILE)).flat_map(|j| (0..nx.div_ceil(TILE)).map(move |i| (i, j))).map(|(i, j)| tile(&c, (i * TILE, j * TILE), (TILE.min(nx - i * TILE), TILE.min(ny - j * TILE)))).collect();

        let mut g = Group::default();
        // Edge faces: thin boxes that end just under the top surface
        let (w, h, k) = (nx as f64 * CELL, ny as f64 * CELL, o.thickness);
        for (a, b) in [((0.0, 0.0), (w, 0.4)), ((0.0, h - 0.4), (w, h)), ((0.0, 0.0), (0.4, h)), ((w - 0.4, 0.0), (w, h))] {
            g.bbox(Paint::Steel, [a.0, a.1, -k], [b.0, b.1, -0.05]);
        }
        self.edges = g.upload_to(&c).into_iter().map(|(_, g)| g).collect();
        self.place_sheet();
    }

    fn place_sheet(&mut self) {
        let [upper, bottom] = [0.0, -self.shown_sheet.thickness].map(|z| self.sheet_transform(z));
        for k in &mut self.tiles {
            k.upper.set_transformation(upper);
            k.bottom.set_transformation(bottom);
        }
        self.edges.iter_mut().chain(&mut self.hole_walls).for_each(|k| k.set_transformation(upper));
    }

    /// Zero of the drawing is the top of the model's own sheet. A sheet of another thickness rests on the slats: its top (and the torch) rises by this much (mm).
    pub fn sheet_lift(&self) -> f64 {
        self.shown_sheet.thickness - self.t.sheet.thickness
    }

    /// Where the sheet is on the machine; `z` from the top surface (mm).
    fn sheet_transform(&self, z: f64) -> Mat4 {
        let o = &self.shown_sheet;
        Mat4::from_translation(to_world(o.corner[0], o.corner[1], z + self.sheet_lift())) * Mat4::from_angle_y(degrees(o.angle as f32))
    }

    /// Sends what changed to the graphics card. Called while `d` is locked, so it is short.
    pub fn update_bench(&mut self, d: &mut World, estop: bool) {
        let status = Pose { place: (d.x, d.y, d.z), offset: d.offset, losing: d.losing(), lights_on: [estop, d.torch, d.person], sheet: d.sheet.sheet_spec };
        // One extra frame so that the last frame of a dying fire is drawn too
        let mut changed = std::mem::take(&mut self.live);
        let mut moved = status != self.status;
        self.status = status;
        let same_parts = |a: &SheetSpec, b: &SheetSpec| (a.x, a.y, a.thickness) == (b.x, b.y, b.thickness);
        if !same_parts(&d.sheet.sheet_spec, &self.shown_sheet) || d.sheet.parts.len() < self.parts.len() {
            self.shown_sheet = d.sheet.sheet_spec;
            self.setup_sheet();
            d.sheet.dirty.fill(true);
        } else if d.sheet.sheet_spec != self.shown_sheet {
            self.shown_sheet = d.sheet.sheet_spec;
            self.place_sheet();
        }
        let width = d.sheet.nx.div_ceil(TILE);
        for i in 0..self.tiles.len() {
            if std::mem::take(&mut d.sheet.dirty[i]) {
                moved = true;
                let (x0, y0) = (i % width * TILE, i / width * TILE);
                let cells = |x: i64, y: i64| if x < 0 || y < 0 || x as usize >= d.sheet.nx || y as usize >= d.sheet.ny { METAL } else { d.sheet.cells[y as usize * d.sheet.nx + x as usize] };
                fill_texture(&self.tiles[i], (x0, y0), TILE.min(d.sheet.nx - x0), TILE.min(d.sheet.ny - y0), cells);
            }
        }
        for p in &d.sheet.parts[self.parts.len()..] {
            self.parts.push(falling(&self.c, &self.shown_sheet, [0.0, -self.shown_sheet.thickness].map(|z| self.sheet_transform(z)), p, d.us, &self.t));
            // Also takes a kerf width outside; what lies outside the examined area counts as filled
            const MARGIN: usize = 8;
            let (x0, y0) = (p.x0.saturating_sub(MARGIN), p.y0.saturating_sub(MARGIN));
            let (x1, y1) = ((p.x0 + p.nx + MARGIN).min(d.sheet.nx), (p.y0 + p.ny + MARGIN).min(d.sheet.ny));
            let sheet = &d.sheet;
            let mut g = side_faces(&self.c, &self.shown_sheet, (x0, y0), (x1 - x0, y1 - y0), true, |x, y| sheet.cells[(y0 + y) * sheet.nx + x0 + x] != EMPTY_CELL);
            g.set_transformation(self.sheet_transform(0.0));
            self.hole_walls.push(g);
        }

        let (place3, origin) = ((d.x, d.y, d.z + self.sheet_lift()), self.origin);
        // If the two X motors disagree the gantry is skewed
        let skew = Mat4::from_angle_y(radians((d.offset / self.t.travel.y) as f32));
        let [x, x2, y] = status.losing;
        for e in &mut self.machine {
            let m = Mat4::from_translation(move_to(e.motion, place3, origin));
            e.g.set_transformation(if e.motion == Motion::Gantry { m * skew } else { m });
            let warnings = match e.duty {
                Some(Duty::MotorX) => x,
                Some(Duty::MotorX2) => x2,
                Some(Duty::MotorY) => y,
                Some(Duty::Estop) => estop,
                _ => false,
            };
            e.g.material.emissive = if warnings { Srgba::new_opaque(255, 30, 20) } else { Srgba::BLACK };
        }
        for (h, g) in &mut self.selected {
            g.set_transformation(Mat4::from_translation(move_to(*h, place3, origin)));
        }
        self.person.iter_mut().for_each(|g| g.set_transformation(Mat4::from_translation(to_world(self.t.travel.x * 0.45, self.t.travel.y + self.t.sensor.margin * 0.6, 0.0))));

        for p in &mut self.parts {
            let s = d.us.saturating_sub(p.us) as f64 / 1e6;
            if p.fall.lands_after().is_some_and(|last| s >= last) {
                self.landed.extend(p.flying.take());
            }
            let d = p.fall.rest_at(s);
            let m = Mat4::from_translation(p.middle + to_world(d.x, 0.0, d.z))
                * Mat4::from_angle_z(radians(-d.tilt as f32))
                * Mat4::from_axis_angle(vec3(0.8, 0.0, 0.6).normalize(), radians(d.wobble as f32))
                * Mat4::from_translation(-p.middle);
            moved |= p.g.upper.transformation() != m * p.place[0];
            p.g.upper.set_transformation(m * p.place[0]);
            p.g.bottom.set_transformation(m * p.place[1]);
            p.side.set_transformation(m * p.place[0]);
        }

        let lights_on = |opened: bool, r: u8, g: u8, b: u8| if opened { Srgba::new_opaque(r, g, b) } else { Srgba::new_opaque(r / 9, g / 9, b / 9) };
        for (l, (opened, r, g, b)) in self.lamp.iter_mut().zip([(!d.torch && !estop, 20, 230, 90), (d.torch, 255, 150, 10), (estop, 255, 30, 20)]) {
            l.material.emissive = lights_on(opened, r, g, b);
            l.material.albedo = lights_on(false, r, g, b);
        }
        self.curtain.material.color = if d.person { Srgba::new(255, 40, 30, 190) } else { Srgba::new(255, 60, 40, 46) };
        self.lights_and_sparks(d);
        self.live = moved || d.arc != CutArc::Off || !self.sparks.is_empty() || self.embers.geometry.instance_count() > 0;
        changed |= self.live;
        self.shadow_stale |= moved;
        if changed {
            self.last = None;
        }
    }

    /// Weights (kg) of the parts that hit the bottom since the last call.
    pub fn take_landed(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.landed)
    }

    /// Whether something is moving: the screen refreshes often or rarely depending on this.
    pub fn live(&self) -> bool {
        self.live
    }

    /// Arc, sparks and the cooling kerf.
    fn lights_and_sparks(&mut self, d: &World) {
        let dt = (d.us.saturating_sub(self.last_us) as f32 / 1e6).min(0.05);
        self.last_us = d.us;
        let sheet_z = self.sheet_lift();
        let tip_at = to_world(d.x, d.y, d.z + sheet_z);
        let upper = to_world(d.x, d.y, sheet_z);
        let mut beam = Instances { colors: Some(Vec::new()), ..Default::default() };
        let mut add_to = |a: Vec3, b: Vec3, r: f32, color: Srgba| {
            beam.transformations.push(rod(a, b, r));
            beam.colors.as_mut().unwrap().push(color);
        };
        let shake = 0.75 + 0.25 * self.random_unit();
        self.arc.intensity = 0.0;
        match d.arc {
            CutArc::Off => {}
            CutArc::Pilot { .. } => {
                let last = tip_at - vec3(0.0, 0.009, 0.0);
                add_to(tip_at, last, 0.0016, Srgba::new_opaque(120, 170, 255));
                self.arc.intensity = 0.5 * shake;
                self.arc.position = tip_at;
            }
            CutArc::OnSheet { pierced, .. } => {
                let bottom = upper - vec3(0.0, (self.shown_sheet.thickness / 1000.0) as f32 + if pierced { 0.03 } else { 0.0 }, 0.0);
                add_to(tip_at, upper, 0.0011, Srgba::new_opaque(235, 245, 255));
                add_to(tip_at, upper, 0.0034, Srgba::new_opaque(60, 110, 230));
                add_to(upper, bottom, 0.0010, Srgba::new_opaque(255, 226, 170));
                self.arc.intensity = 5.5 * shake;
                self.arc.position = tip_at + vec3(0.0, 0.004, 0.0);
                for _ in 0..(dt * 700.0) as usize {
                    let (a, h) = (self.random_unit() * std::f32::consts::TAU, self.random_unit());
                    // Sparks fly out below once pierced, above before that
                    let v = if pierced { vec3(a.cos() * 0.5 * h, -1.6 - h, a.sin() * 0.5 * h) } else { vec3(a.cos() * (0.4 + h), 0.9 + h, a.sin() * (0.4 + h)) };
                    let life = 0.25 + 0.35 * self.random_unit();
                    self.sparks.push(Spark { p: if pierced { bottom } else { upper }, v, life });
                }
            }
        }
        for k in &mut self.sparks {
            k.life -= dt;
            k.v.y -= 9.8 * dt;
            k.p += k.v * dt;
            let s = (k.life * 3.0).clamp(0.0, 1.0);
            add_to(k.p, k.p - k.v * 0.012, 0.0006, Srgba::new_opaque((255.0 * s) as u8, (170.0 * s) as u8, (60.0 * s * s) as u8));
        }
        self.sparks.retain(|k| k.life > 0.0);
        self.beam.geometry.set_instances(&beam);

        let mut embers = Instances { colors: Some(Vec::new()), ..Default::default() };
        let r = (self.t.torch.kerf / 2000.0) as f32;
        for s in d.embers() {
            let y = 1.0 - d.us.saturating_sub(s.us) as f32 / COOL_US as f32;
            let factor = |e: f32| (255.0 * y.powf(e)).clamp(0.0, 255.0) as u8;
            embers.transformations.push(rod(to_world(s.a.0, s.a.1, sheet_z - 0.6), to_world(s.b.0, s.b.1, sheet_z - 0.6), r));
            embers.colors.as_mut().unwrap().push(Srgba::new(255, factor(1.6), factor(5.0), factor(0.8)));
        }
        self.embers.geometry.set_instances(&embers);
    }

    fn random_unit(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1 << 24) as f32
    }

    /// Shows the part or assembly `name` in orange.
    pub fn sec(&mut self, z: Option<(&Design, &str)>) {
        let mut group: HashMap<Motion, CpuMesh> = HashMap::new();
        for (z, i) in z.iter().flat_map(|(z, name)| z.members(name).map(move |i| (z, i))) {
            add_to(group.entry(z.traits[i].motion).or_insert_with(empty_mesh), &z.geo[i], &plain_name(&z.geo[i]), z.offset);
        }
        // Drawn over everything so that a part inside shows too
        let paint = ColorMaterial {
            color: Srgba::new(255, 120, 20, 150),
            render_states: RenderStates { depth_test: DepthTest::Always, cull: Cull::Back, blend: Blend::TRANSPARENCY, write_mask: WriteMask::COLOR },
            is_transparent: true,
            ..Default::default()
        };
        self.last = None;
        self.selected = group.into_iter().map(|(h, o)| (h, Gm::new(Mesh::new(&self.c, &o), paint.clone()))).collect();
    }

    pub fn context(&self) -> &Context {
        &self.c
    }

    /// Draws into the `v` corner of `window`. If nothing changed since the last frame it reuses the picture at hand.
    pub fn draw(&mut self, window: &RenderTarget, v: Viewport, clip_box: ScissorBox, eye: &OrbitCamera) {
        let frame = Some((*eye, v.width.max(1), v.height.max(1)));
        if self.last != frame {
            self.last = frame;
            self.image = Some(self.draw_scene(eye, v.width.max(1), v.height.max(1)));
        }
        let full = Camera::new_orthographic(v, Vec3::zero(), -Vec3::unit_z(), Vec3::unit_y(), 1.0, 0.0, 1.0);
        window.apply_screen_effect_partially(clip_box, &CopyEffect::default(), &full, &[], self.image.as_ref().map(ColorTexture::Single), None);
    }

    fn draw_scene(&mut self, eye: &OrbitCamera, width: u32, length: u32) -> Texture2D {
        let (x, y, z) = self.status.place;
        let camera = eye.camera(Viewport::new_at_origo(width, length), to_world(x, y, z + self.sheet_lift()));
        // Not drawn when the sensor sees nobody
        let person = if self.status.lights_on[2] { &self.person[..] } else { &[] };
        let solids =
            || self.machine.iter().map(|e| &e.g).chain(&self.surroundings).chain(&self.lamp).chain(&self.edges).chain(&self.hole_walls).chain(self.parts.iter().map(|p| &p.side)).chain(person);
        let plates = || self.tiles.iter().chain(self.parts.iter().map(|p| &p.g));
        if std::mem::take(&mut self.shadow_stale) {
            let casters = solids().map(|g| (g as &dyn Geometry, None)).chain(plates().map(|k| (&k.upper as &dyn Geometry, k.upper.material.0.albedo_texture.clone())));
            self.sun.shade(&self.c, casters);
        }
        if self.canvas.as_ref().is_none_or(|t| (t.width(), t.height()) != (width, length)) {
            self.canvas = Some(RenderTargetMultisample::new(&self.c, width, length, 4));
        }
        let h = self.canvas.as_ref().expect("the canvas was just made");
        h.clear(ClearState::color_and_depth(0.045, 0.052, 0.064, 1.0, 1.0));
        let lights: [&dyn Light; 4] = [&self.sun, &self.fill_light, &self.ambient, &self.arc];
        h.render(&camera, solids().chain(&self.ground).map(|g| g as &dyn Object).chain(plates().flat_map(|k| [&k.bottom as &dyn Object, &k.upper])), &lights);
        // Glowing things last
        for g in [&self.embers as &dyn Object, &self.beam, &self.curtain] {
            h.render(&camera, [g], &[]);
        }
        h.render(&camera, self.selected.iter().map(|(_, g)| g), &[]);
        h.resolve_color()
    }
}

/// Offset of a part from where it is drawn when the torch is at `place`. `origin`: where the torch is in the drawing.
pub fn move_to(h: Motion, place: (f64, f64, f64), origin: [f64; 3]) -> Vec3 {
    let (x, y, z) = (place.0 - origin[0], place.1 - origin[1], place.2 - origin[2]);
    match h {
        Motion::Fixed => Vec3::zero(),
        Motion::Gantry => to_world(x, 0.0, 0.0),
        Motion::Carriage => to_world(x, y, 0.0),
        Motion::Head => to_world(x, y, z),
    }
}

/// "CLDMSTR-1": the machine the program draws.
fn built_in_machine(c: &Context, t: &Spec, z: f64) -> Vec<Element> {
    let groups = [(Motion::Fixed, shape::fixed(t)), (Motion::Gantry, shape::gantry(t)), (Motion::Carriage, shape::carriage(t)), (Motion::Carriage, shape::hose(t, z)), (Motion::Head, shape::head(t))];
    groups.into_iter().flat_map(|(motion, g)| g.upload_to(c).into_iter().map(move |(duty, g)| Element { g, motion, duty })).collect()
}

/// Parts of a drawing that move together and look the same, as one mesh; ready to go to the graphics card.
pub struct Merged {
    motion: Motion,
    duty: Option<Duty>,
    mesh: CpuMesh,
    material: CpuMaterial,
}

/// A drawing can have thousands of parts: those that move together and look the same are merged into one mesh. Takes seconds on a phone.
pub fn merge(z: &Design) -> Vec<Merged> {
    let shown: Vec<_> = z.geo.iter().zip(&z.traits).filter(|(_, r)| !r.hidden).collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let triangles: Vec<Vec<u32>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|i| {
                s.spawn({
                    let g = &shown;
                    move || g.iter().skip(i).step_by(threads).map(|(g, _)| plain_name(g)).collect::<Vec<_>>()
                })
            })
            .collect();
        let mut workers: Vec<_> = workers.into_iter().map(|k| k.join().expect("the simplifier stopped").into_iter()).collect();
        (0..shown.len()).filter_map(|i| workers[i % threads].next()).collect()
    });
    let mut group: HashMap<_, (CpuMesh, CpuMaterial)> = HashMap::new();
    for ((g, r), triangles) in shown.into_iter().zip(&triangles) {
        let material_of = CpuMaterial { albedo: Srgba { a: 255, ..g.color }, metallic: g.metal, roughness: g.rough, ..Default::default() };
        let key = (r.motion, r.duty, <[u8; 4]>::from(g.color), [g.metal, g.rough].map(|v| (v * 50.0) as u8));
        let (o, _) = group.entry(key).or_insert_with(|| (empty_mesh(), material_of));
        add_to(o, g, triangles, z.offset);
    }
    group.into_iter().map(|((motion, duty, ..), (mesh, material))| Merged { motion, duty, mesh, material }).collect()
}

fn drawn_machine(c: &Context, parts: &[Merged]) -> Vec<Element> {
    parts.iter().map(|p| Element { g: Gm::new(Mesh::new(c, &p.mesh), two_sided(PhysicalMaterial::new_opaque(c, &p.material))), motion: p.motion, duty: p.duty }).collect()
}

fn empty_mesh() -> CpuMesh {
    CpuMesh { positions: Positions::F32(Vec::new()), normals: Some(Vec::new()), indices: Indices::U32(Vec::new()), ..Default::default() }
}

/// Reduces the triangles of a part while moving its surface by at most `DEVIATION`: meshes from a drawing are finer than the screen can show.
fn plain_name(g: &Geo) -> Vec<u32> {
    const DEVIATION: f32 = 0.0001; // m
    let points: Vec<[f32; 3]> = g.points.iter().map(|p| [p.x, p.y, p.z]).collect();
    let normal: Vec<f32> = g.normal.iter().flat_map(|n| [n.x, n.y, n.z]).collect();
    let options = meshopt::SimplifyOptions::ErrorAbsolute | meshopt::SimplifyOptions::Permissive;
    let mut triangles = meshopt::simplify_with_attributes_and_locks_decoder(g.triangles.as_flattened(), &points, &normal, &[0.001; 3], 12, &vec![false; points.len()], 0, DEVIATION, options, None);
    // At a sharp edge the same point has a separate normal for each face; reduction mixes them up. Each corner takes the one closest to its own face.
    let mut same_parts: HashMap<[u32; 3], Vec<u32>> = HashMap::new();
    for (i, p) in points.iter().enumerate() {
        same_parts.entry(p.map(f32::to_bits)).or_default().push(i as u32);
    }
    for u in triangles.as_chunks_mut::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|i| g.points[u[i] as usize]);
        let face = (b - a).cross(c - a);
        for k in u {
            let es = &same_parts[&points[*k as usize].map(f32::to_bits)];
            *k = es.iter().copied().max_by(|a, b| face.dot(g.normal[*a as usize]).total_cmp(&face.dot(g.normal[*b as usize]))).unwrap_or(*k);
        }
    }
    triangles
}

/// Adds the points used by `triangles` to the mesh.
fn add_to(o: &mut CpuMesh, g: &Geo, triangles: &[u32], offset: Vec3) {
    let (Positions::F32(p), Some(n), Indices::U32(i)) = (&mut o.positions, &mut o.normals, &mut o.indices) else { return };
    let mut new = vec![u32::MAX; g.points.len()];
    for &k in triangles {
        let k = k as usize;
        if new[k] == u32::MAX {
            new[k] = p.len() as u32;
            p.push(g.points[k] + offset);
            n.push(g.normal[k]);
        }
        i.push(new[k]);
    }
}

fn rod(a: Vec3, b: Vec3, r: f32) -> Mat4 {
    let d = b - a;
    let length = d.magnitude().max(1e-6);
    let dir = d / length;
    let side = dir.cross(if dir.y.abs() > 0.9 { Vec3::unit_x() } else { Vec3::unit_y() }).normalize();
    let on = side.cross(dir);
    // the three-d cube spans -1..1
    Mat4::from_cols((dir * length / 2.0).extend(0.0), (on * r).extend(0.0), (side * r).extend(0.0), ((a + b) / 2.0).extend(1.0))
}

fn tile(c: &Context, (x0, y0): (usize, usize), (nx, ny): (usize, usize)) -> Tile {
    let (a, b) = ((x0 as f64 * CELL, y0 as f64 * CELL), ((x0 + nx) as f64 * CELL, (y0 + ny) as f64 * CELL));
    let mesh = CpuMesh {
        positions: Positions::F32(vec![to_world(a.0, a.1, 0.0), to_world(b.0, a.1, 0.0), to_world(b.0, b.1, 0.0), to_world(a.0, b.1, 0.0)]),
        normals: Some(vec![Vec3::unit_y(); 4]),
        uvs: Some(vec![vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)]),
        indices: Indices::U8(vec![0, 1, 2, 0, 2, 3]),
        ..Default::default()
    };
    let texture = Texture2D::new_empty::<[u8; 4]>(
        c,
        nx as u32,
        ny as u32,
        Interpolation::Linear,
        Interpolation::Linear,
        Some(Mipmap { max_ratio: 8, ..Default::default() }),
        Wrapping::ClampToEdge,
        Wrapping::ClampToEdge,
    );
    texture.fill(&vec![[0u8, 0, 0, 0]; nx * ny]);
    let texture = Texture2DRef::from_texture(texture);
    let face = |color: u8| {
        let mut m = PhysicalMaterial::new_opaque(c, &CpuMaterial { albedo: Srgba::new_opaque(color, color, color), metallic: 0.55, roughness: 0.5, ..Default::default() });
        m.albedo_texture = Some(texture.clone());
        Gm::new(Mesh::new(c, &mesh), Cutout(two_sided(m)))
    };
    Tile { upper: face(255), bottom: face(90) }
}

fn fill_texture(k: &Tile, (x0, y0): (usize, usize), nx: usize, ny: usize, cells: impl Fn(i64, i64) -> u8) {
    // Most cells have no cut nearby: one look at 8x8 blocks saves 24 looks per cell
    const BLOCK: i64 = 8;
    let (kx, ky) = (nx / BLOCK as usize + 3, ny / BLOCK as usize + 3);
    let mut has_cut = vec![false; kx * ky];
    for (i, k) in has_cut.iter_mut().enumerate() {
        let (a, b) = (x0 as i64 + ((i % kx) as i64 - 1) * BLOCK, y0 as i64 + ((i / kx) as i64 - 1) * BLOCK);
        *k = (b..b + BLOCK).any(|y| (a..a + BLOCK).any(|x| cells(x, y) == EMPTY_CELL));
    }
    let near_hole = |x: usize, y: usize| {
        let (i, j) = ((x - x0) / BLOCK as usize, (y - y0) / BLOCK as usize);
        (j..j + 3).any(|j| has_cut[j * kx + i..j * kx + i + 3].contains(&true))
    };
    let mut v = Vec::with_capacity(nx * ny);
    for y in y0..y0 + ny {
        for x in x0..x0 + nx {
            let (xi, yi) = (x as i64, y as i64);
            let near_cut = near_hole(x, y);
            // Rolling marks: long thin lines along x and faint stains
            let grain = |a: usize, b: usize| (a.wrapping_mul(374_761_393) ^ b.wrapping_mul(668_265_263)).wrapping_mul(1_274_126_177) >> 13 & 15;
            let shade_of = 118 + grain(y, x / 90) as i32 + grain(x / 24, y / 24) as i32 / 3;
            let near = |r: i64| near_cut && [(r, 0), (-r, 0), (0, r), (0, -r), (r, r), (-r, r), (r, -r), (-r, -r)].iter().any(|&(a, b)| cells(xi + a, yi + b) == EMPTY_CELL);
            v.push(match cells(xi, yi) {
                EMPTY_CELL => [12, 10, 9, 0],
                GROOVE => [46, 38, 34, 255],
                _ if near(1) => [40, 34, 32, 255],
                _ if near(3) => [(shade_of - 38) as u8, (shade_of - 52) as u8, (shade_of - 34) as u8, 255], // heat-affected edge
                _ if near(6) => [(shade_of - 6) as u8, (shade_of - 16) as u8, (shade_of - 26) as u8, 255],
                _ => [shade_of as u8, (shade_of + 3) as u8, (shade_of + 8) as u8, 255],
            });
        }
    }
    if let Some(t) = &k.upper.material.0.albedo_texture {
        t.fill(&v);
    }
}

/// Cut face: vertical faces, as tall as the sheet, on the edges of `filled` cells that face a void. `outside`: whether the outside of the area is filled.
fn side_faces(c: &Context, o: &SheetSpec, (x0, y0): (usize, usize), (nx, ny): (usize, usize), outside: bool, filled: impl Fn(usize, usize) -> bool) -> Body {
    let filled = |x: i64, y: i64| if x < 0 || y < 0 || x as usize >= nx || y as usize >= ny { outside } else { filled(x as usize, y as usize) };
    let (mut points, mut normal, mut order) = (Vec::new(), Vec::new(), Vec::new());
    for (x, y) in (0..ny as i64).flat_map(|y| (0..nx as i64).map(move |x| (x, y))).filter(|&(x, y)| filled(x, y)) {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if filled(x + dx, y + dy) {
                continue;
            }
            // Cells are stepped; taking the light from the average direction of the nearby void makes curves look smooth
            let (mut ex, mut ey) = (0i64, 0i64);
            for (i, j) in (-3..=3).flat_map(|j| (-3..=3).map(move |i| (i, j))).filter(|&(i, j)| !filled(x + i, y + j)) {
                (ex, ey) = (ex + i, ey + j);
            }
            let n = vec3(ex as f32 + dx as f32, 0.0, -(ey as f32 + dy as f32)).normalize();
            // The two ends of the edge
            let (a, b) = match (dx, dy) {
                (1, _) => ((x + 1, y), (x + 1, y + 1)),
                (-1, _) => ((x, y), (x, y + 1)),
                (_, 1) => ((x, y + 1), (x + 1, y + 1)),
                _ => ((x, y), (x + 1, y)),
            };
            let k = points.len() as u32;
            for (p, z) in [(a, 0.0), (b, 0.0), (b, -o.thickness), (a, -o.thickness)] {
                points.push(to_world((x0 as i64 + p.0) as f64 * CELL, (y0 as i64 + p.1) as f64 * CELL, z));
                normal.push(n);
            }
            order.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
        }
    }
    let mesh = CpuMesh { positions: Positions::F32(points), normals: Some(normal), indices: Indices::U32(order), ..Default::default() };
    let paint = PhysicalMaterial::new_opaque(c, &CpuMaterial { albedo: Srgba::new_opaque(112, 106, 102), metallic: 0.5, roughness: 0.6, ..Default::default() });
    Gm::new(Mesh::new(c, &mesh), shape::two_sided(paint))
}

fn falling(c: &Context, o: &SheetSpec, place: [Mat4; 2], p: &Part, us: u64, t: &Spec) -> Falling {
    let g = tile(c, (p.x0, p.y0), (p.nx, p.ny));
    fill_texture(&g, (0, 0), p.nx, p.ny, |x, y| if x < 0 || y < 0 || x as usize >= p.nx || y as usize >= p.ny { EMPTY_CELL } else { p.cells[y as usize * p.nx + x as usize] });
    let side = side_faces(c, o, (p.x0, p.y0), (p.nx, p.ny), false, |x, y| p.cells[y * p.nx + x] != EMPTY_CELL);
    // The sheet may lie at an angle: the slats are lined up with the machine's x
    let corners = |x: usize, y: usize| place[1].transform_point(Point3::from_vec(to_world((p.x0 + x) as f64 * CELL, (p.y0 + y) as f64 * CELL, 0.0)));
    let filled = (0..p.cells.len()).filter(|&i| p.cells[i] != EMPTY_CELL).map(|i| corners(i % p.nx, i / p.nx).x);
    let (left, right) = filled.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let middle = vec3((left + right) / 2.0, corners(0, 0).y, corners(p.nx / 2, p.ny / 2).z);
    // Steel: 7.85 g/cm³
    let flying = Some((p.area_mm2 * o.thickness * 7.85e-6) as f32);
    Falling { g, side, us, flying, fall: Fall::new(left as f64 * 1000.0, right as f64 * 1000.0, o.thickness, t), middle, place }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_table_is_in_view_in_every_window() {
        let mut sts17 = Spec::cldmstr1();
        (sts17.travel.x, sts17.travel.y, sts17.chassis.table) = (2170.0, 970.0, Some([60.0, -10.0, 2385.0, 980.0]));
        for t in [Spec::cldmstr1(), sts17] {
            for (view, (w, h)) in [View::Overview, View::Top].into_iter().flat_map(|v| [(412, 490), (950, 860), (1052, 700), (2200, 900)].map(|s| (v, s))) {
                let camera = OrbitCamera::new(view, &t).camera(Viewport::new_at_origo(w, h), Vec3::zero());
                let [x0, y0, x1, y1] = t.table();
                for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                    let p = camera.uv_coordinates_at_position(to_world(x, y, 0.0));
                    assert!((0.02..0.98).contains(&p.u) && (0.02..0.98).contains(&p.v), "{view:?} {w}x{h}: {p:?}");
                }
            }
        }
    }
}
