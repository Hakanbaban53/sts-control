//! A machine drawn elsewhere: finds out what each part in the drawing file is by its name (`sim/machines/template.toml`).
//! When the drawing is updated only the file changes; marks are tied to names, so they stay.

use crate::shape::to_world;
use crate::spec::{Duty, MARKS_SUFFIX, Motion, Rule, Rules, Spec};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sts_core::t;
use three_d::*;

/// Geometry of a part; in world coordinates (metres, Y up), as posed in the drawing.
pub struct Geo {
    /// Assembly names from the root down to the part.
    pub names: Vec<Arc<str>>,
    pub points: Vec<Vec3>,
    pub normal: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    pub color: Srgba,
    pub metal: f32,
    pub rough: f32,
    bbox: AxisAlignedBoundingBox,
}

impl Geo {
    pub fn name(&self) -> &Arc<str> {
        self.names.last().expect("a part without a name is not read")
    }
    fn belongs(&self, name: &str) -> bool {
        self.names.iter().any(|y| **y == *name)
    }
}

/// What a part is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Traits {
    pub motion: Motion,
    pub duty: Option<Duty>,
    pub hidden: bool,
}

#[derive(Clone)]
pub struct Design {
    pub geo: Arc<Vec<Geo>>,
    pub traits: Vec<Traits>,
    /// Pose in the drawing: moving parts are brought to zero from here (mm).
    pub origin: [f64; 3],
    pub warnings: Vec<String>,
    /// Offset that places a point of the drawing (unit and direction already corrected) on the machine.
    pub offset: Vec3,
    marks: Rules,
    marks_path: PathBuf,
    rule: Vec<Pattern>,
}

impl Design {
    pub fn read_from(t: &Spec) -> Option<Result<Self, String>> {
        t.design.as_ref().map(|c| {
            let path = t.folder.join(&c.file);
            let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
            let marks_path = path.with_extension(&MARKS_SUFFIX[1..]);
            let marks = match std::fs::read_to_string(&marks_path) {
                Ok(s) => toml::from_str(&s).map_err(|e| format!("{}: {e}", marks_path.display()))?,
                Err(_) => Rules::default(),
            };
            let (to_right, up) = (Vec3::from(c.to_right.0.map(|v| v as f32)), Vec3::from(c.up.0.map(|v| v as f32)));
            let forward = up.cross(to_right);
            let rotation = Matrix3::from_cols(to_right, up, -forward).transpose();
            let mut warnings = Vec::new();
            let mut geo = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sldasm")) { solidworks(&path, rotation.into(), &mut warnings) } else { gltf(&path, rotation.into()) }
                .map_err(|e| error(&e))?;
            if geo.is_empty() {
                return Err(error(&"there is no part in it"));
            }
            let rebox = |geo: &mut [Geo]| geo.iter_mut().for_each(|g| g.bbox = AxisAlignedBoundingBox::new_with_positions(&g.points));
            rebox(&mut geo);
            let length = bounds_of(&geo).size().magnitude();
            let unit_scale = c.unit_mm.map_or(if length > 60.0 { 0.001 } else { 1.0 }, |b| (b / 1000.0) as f32);
            if !(0.3..60.0).contains(&(length * unit_scale)) {
                warnings.push(t!("The drawing came out {:.2} m long: unit_mm may be wrong", length * unit_scale));
            }
            geo.iter_mut().flat_map(|g| &mut g.points).for_each(|p| *p *= unit_scale);
            rebox(&mut geo);
            let rule = c.rule.iter().chain(&Rules::template().rule).map(Pattern::new).collect();
            let mut s = Self { geo: Arc::new(geo), traits: Vec::new(), origin: c.torch_at, warnings, offset: Vec3::zero(), marks, marks_path, rule };
            s.resolve();
            if !s.traits.iter().any(|r| r.duty == Some(Duty::Torch)) {
                s.warnings.push(t!("No torch is marked in the drawing: the machine will not line up with the cut").into());
            }
            Ok(s)
        })
    }

    /// Works out the traits of each part from marks and rules, and sets the machine in place by the tip of the torch.
    fn resolve(&mut self) {
        let marks: Vec<Pattern> = self.marks.rule.iter().map(Pattern::new).collect();
        self.traits = self.geo.iter().map(|g| traits(&g.names, &marks, &self.rule)).collect();
        let torch: Vec<Vec3> = self.geo.iter().zip(&self.traits).filter(|(_, r)| r.duty == Some(Duty::Torch)).flat_map(|(g, _)| g.points.iter().copied()).collect();
        if let Some(bottom) = torch.iter().map(|p| p.y).min_by(f32::total_cmp) {
            // Tip of the nozzle: the middle of the lowest ring of the torch
            let tip_at = AxisAlignedBoundingBox::new_with_positions(&torch.into_iter().filter(|p| p.y < bottom + 0.0005).collect::<Vec<_>>());
            let [x, y, z] = self.origin;
            self.offset = to_world(x, y, z) - tip_at.center();
        }
    }

    /// The mark given on screen to `name` (a part or an assembly).
    pub fn mark_of(&self, name: &str) -> Rule {
        self.marks.rule.iter().find(|k| k.name == [name]).cloned().unwrap_or_else(|| Rule { name: vec![name.into()], ..Default::default() })
    }

    /// Changes a mark and writes it to the file. An empty mark deletes the entry: the part follows the template again.
    pub fn set_mark(&mut self, k: Rule) -> Result<(), String> {
        self.marks.rule.retain(|e| e.name != k.name);
        if (k.duty, k.motion, k.hide) != (None, None, None) {
            self.marks.rule.push(k);
        }
        self.resolve();
        let label = toml::to_string(&self.marks).map_err(|e| e.to_string())?;
        std::fs::write(&self.marks_path, format!("# Marks made on screen in the virtual bench (see sim/machines/template.toml).\n{label}")).map_err(|e| format!("{}: {e}", self.marks_path.display()))
    }

    /// The parts that belong to the part or assembly `name`.
    pub fn members<'a>(&'a self, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        (0..self.geo.len()).filter(move |&i| self.geo[i].belongs(name))
    }

    /// The first part a ray hits. `move_to`: current offset of the moving parts.
    pub fn pick_part(&self, start: Vec3, dir: Vec3, move_to: impl Fn(Motion) -> Vec3) -> Option<usize> {
        let mut width = (f32::MAX, None);
        for (i, (g, r)) in self.geo.iter().zip(&self.traits).enumerate().filter(|(_, (_, r))| !r.hidden) {
            let b = start - self.offset - move_to(r.motion);
            if !hits_box(&g.bbox, b, dir) {
                continue;
            }
            for u in &g.triangles {
                if let Some(m) = hits_triangle(b, dir, u.map(|k| g.points[k as usize]))
                    && m < width.0
                {
                    width = (m, Some(i));
                }
            }
        }
        width.1
    }

    /// Names of parts and assemblies: (name, number of parts inside), in the order of the drawing.
    pub fn names(&self) -> Vec<(Arc<str>, usize)> {
        let mut order: Vec<(Arc<str>, usize)> = Vec::new();
        let mut place: BTreeMap<Arc<str>, usize> = BTreeMap::new();
        for g in parts(&self.geo) {
            for a in &g.names {
                let i = *place.entry(a.clone()).or_insert_with(|| {
                    order.push((a.clone(), 0));
                    order.len() - 1
                });
                order[i].1 += 1;
            }
        }
        order
    }

    /// `--parts`: a short list; unmarked ones first, from large to small.
    pub fn report_text(&self) -> String {
        // Copies that do the same job ("screw-1", "screw-2") share one line
        let mut same_parts: BTreeMap<(String, Traits), (usize, AxisAlignedBoundingBox)> = BTreeMap::new();
        for (g, r) in self.geo.iter().zip(&self.traits) {
            let name = g.name();
            let name = name.rsplit_once('-').filter(|(_, no)| no.parse::<u32>().is_ok()).map_or(name.to_string(), |(a, _)| format!("{a}-*"));
            let e = same_parts.entry((name, *r)).or_insert((0, AxisAlignedBoundingBox::EMPTY));
            e.0 += 1;
            e.1.expand_with_aabb(g.bbox);
        }
        let mut v: Vec<_> = same_parts.into_iter().map(|((name, r), (number, k))| (name, (number, k, r))).collect();
        v.sort_by(|(_, a), (_, b)| (a.2 != Traits::default()).cmp(&(b.2 != Traits::default())).then(b.1.size().magnitude().total_cmp(&a.1.size().magnitude())));
        let length = bounds_of(&self.geo).size() * 1000.0;
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{} parts, {} kinds, {} triangles, {:.0} x {:.0} x {:.0} mm",
            parts(&self.geo).count(),
            v.len(),
            self.geo.iter().map(|g| g.triangles.len()).sum::<usize>(),
            length.x,
            length.z,
            length.y
        );
        for u in &self.warnings {
            let _ = writeln!(s, "warning: {u}");
        }
        // The first line to look at in a new drawing: which rule is missing
        let has = |g: Duty| self.traits.iter().any(|r| r.duty == Some(g));
        let moves = |h: Motion| self.traits.iter().any(|r| r.motion == h);
        let missing: Vec<_> = [("torch", has(Duty::Torch)), ("motor-x", has(Duty::MotorX)), ("motor-y", has(Duty::MotorY)), ("motor-z", has(Duty::MotorZ))]
            .into_iter()
            .chain([("gantry", moves(Motion::Gantry)), ("carriage", moves(Motion::Carriage)), ("head", moves(Motion::Head))])
            .filter(|(_, found)| !found)
            .map(|(name, _)| name)
            .collect();
        let _ = if missing.is_empty() {
            writeln!(s, "All recognised: torch, motors, gantry, carriage, head")
        } else {
            writeln!(s, "MISSING: {}. Find the part below and add a rule to the model's file", missing.join(", "))
        };
        let _ = writeln!(s, "Position: x, y, z range in machine coordinates (mm), as posed in the drawing");
        for (name, (number, k, r)) in v {
            let (a, b) = ((k.min() + self.offset) * 1000.0, (k.max() + self.offset) * 1000.0);
            let duty = r.duty.map(|g| format!(" {g:?}")).unwrap_or_default();
            let _ = writeln!(s, "{:?}{duty}{}  {number}x  {name}  x {:.0}..{:.0}  y {:.0}..{:.0}  z {:.0}..{:.0}", r.motion, if r.hidden { " hidden" } else { "" }, a.x, b.x, -b.z, -a.z, a.y, b.y);
        }
        s
    }
}

/// A part with several colours is a few `Geo`s in a row: the first of each part.
fn parts(geo: &[Geo]) -> impl Iterator<Item = &Geo> {
    geo.iter().enumerate().filter(|(i, g)| *i == 0 || geo[i - 1].names != g.names).map(|(_, g)| g)
}

/// A rule ready for use: names simplified, split at each `*`.
#[derive(Clone)]
struct Pattern(Vec<Vec<String>>, Rule);

impl Pattern {
    fn new(k: &Rule) -> Self {
        Self(k.name.iter().map(|a| plain_name(a).split('*').map(String::from).collect()).collect(), k.clone())
    }

    fn matches_name(&self, name: &str) -> bool {
        self.0.iter().any(|d| {
            let [start, middle @ .., last] = &d[..] else { return d[0] == name };
            let Some(mut rest) = name.strip_prefix(start.as_str()).and_then(|k| k.strip_suffix(last.as_str())) else { return false };
            middle.iter().all(|p| rest.find(p.as_str()).map(|i| rest = &rest[i + p.len()..]).is_some())
        })
    }
}

/// For comparing: lower case, Turkish letters made plain, separators turned into spaces.
fn plain_name(s: &str) -> String {
    let letter = |c: char| match c {
        'I' | 'İ' | 'ı' => 'i',
        'Ş' | 'ş' => 's',
        'Ç' | 'ç' => 'c',
        'Ğ' | 'ğ' => 'g',
        'Ü' | 'ü' => 'u',
        'Ö' | 'ö' => 'o',
        '_' | '-' | '.' | ':' => ' ',
        c => c.to_ascii_lowercase(),
    };
    s.trim().chars().map(letter).collect()
}

/// Marks from the screen first, then the rules; within each, the first to answer from the part up to the assembly wins.
fn traits(names: &[Arc<str>], marks: &[Pattern], rule: &[Pattern]) -> Traits {
    let names: Vec<String> = names.iter().rev().map(|a| plain_name(a)).collect();
    fn lookup<T>(names: &[String], layers: [&[Pattern]; 2], on_event: impl Fn(&Rule) -> Option<T>) -> Option<T> {
        layers.into_iter().find_map(|k| names.iter().find_map(|a| k.iter().filter(|d| d.matches_name(a)).find_map(|d| on_event(&d.1))))
    }
    let layers = [marks, rule];
    Traits {
        motion: lookup(&names, layers, |k| k.motion.or_else(|| k.duty?.motion())).unwrap_or_default(),
        duty: lookup(&names, layers, |k| k.duty).filter(|g| *g != Duty::Nothing),
        hidden: lookup(&names, layers, |k| k.hide).unwrap_or(false),
    }
}

fn gltf(path: &Path, rotation: Mat4) -> Result<Vec<Geo>, String> {
    let scene: three_d_asset::Scene = three_d_asset::io::load(&[path]).and_then(|mut d| d.deserialize(path)).map_err(|e| e.to_string())?;
    let mut geo = Vec::new();
    for n in scene.children {
        walk(n, &mut Vec::new(), rotation, &scene.materials, &mut geo);
    }
    Ok(geo)
}

fn solidworks(path: &Path, rotation: Mat4, warnings: &mut Vec<String>) -> Result<Vec<Geo>, String> {
    let (components, missing) = crate::solidworks::read_from(&std::fs::read(path).map_err(|e| e.to_string())?)?;
    if !missing.is_empty() {
        warnings.push(t!("Hidden or suppressed in the drawing, not shown: {}", missing.join(", ")));
    }
    let mut geo = Vec::new();
    for b in &components {
        let (name, m) = (b.names.iter().map(|a| a.as_str().into()).collect::<Vec<Arc<str>>>(), rotation * b.place);
        for y in b.faces.iter() {
            let [r, g, k] = y.color;
            geo.push(Geo {
                names: name.clone(),
                bbox: AxisAlignedBoundingBox::EMPTY, // `read_from` computes it once the unit is known
                points: y.points.iter().map(|p| m.transform_point(Point3::from_vec(*p)).to_vec()).collect(),
                normal: y.normal.iter().map(|n| plain(m.transform_vector(*n))).collect(),
                triangles: y.triangles.clone(),
                color: Srgba::new_opaque(r, g, k),
                metal: METAL,
                rough: ROUGHNESS,
            });
        }
    }
    Ok(geo)
}

/// If the drawing does not say: painted metal.
const METAL: f32 = 0.35;
const ROUGHNESS: f32 = 0.5;

fn plain(n: Vec3) -> Vec3 {
    if n.magnitude2() > 1e-20 { n.normalize() } else { Vec3::unit_y() }
}

fn walk(n: three_d_asset::Node, names: &mut Vec<Arc<str>>, upper: Mat4, material_of: &[CpuMaterial], geo: &mut Vec<Geo>) {
    let m = upper * n.transformation;
    if let Some(three_d_asset::Geometry::Triangles(o)) = &n.geometry {
        geo.extend(part(o, names, m, n.material_index.and_then(|i| material_of.get(i))));
    }
    // The mesh's own node is not a part, and its name says nothing
    let named = n.geometry.is_none();
    if named {
        names.push(n.name.into());
    }
    for c in n.children {
        walk(c, names, m, material_of, geo);
    }
    if named {
        names.pop();
    }
}

fn part(o: &CpuMesh, names: &[Arc<str>], m: Mat4, material_of: Option<&CpuMaterial>) -> Option<Geo> {
    let points: Vec<Vec3> = o.positions.to_f32().into_iter().map(|p| m.transform_point(Point3::from_vec(p)).to_vec()).collect();
    let order = o.indices.to_u32().unwrap_or_else(|| (0..points.len() as u32).collect());
    let triangles: Vec<[u32; 3]> = order.as_chunks().0.to_vec();
    if triangles.is_empty() || names.is_empty() {
        return None;
    }
    let normal = match &o.normals {
        Some(n) => {
            let k = Matrix3::from_cols(m.x.truncate(), m.y.truncate(), m.z.truncate()).invert()?.transpose();
            n.iter().map(|n| plain(k * *n)).collect()
        }
        None => {
            let mut n = vec![Vec3::zero(); points.len()];
            for u in &triangles {
                let [a, b, c] = u.map(|i| points[i as usize]);
                u.iter().for_each(|&i| n[i as usize] += (b - a).cross(c - a));
            }
            n.into_iter().map(plain).collect()
        }
    };
    let (color, metal, rough) = material_of.map_or((Srgba::new_opaque(168, 172, 178), METAL, ROUGHNESS), |m| (from_linear(m.albedo), m.metallic.min(0.85), m.roughness.max(0.3)));
    Some(Geo { names: names.to_vec(), bbox: AxisAlignedBoundingBox::EMPTY, points, normal, triangles, color, metal, rough })
}

/// glTF gives colours in linear light and the loader leaves them so; on the screen they would come out too dark.
fn from_linear(c: Srgba) -> Srgba {
    let screen = |v: u8| ((f32::from(v) / 255.0).powf(1.0 / 2.2) * 255.0).round() as u8;
    Srgba::new(screen(c.r), screen(c.g), screen(c.b), c.a)
}

fn bounds_of(g: &[Geo]) -> AxisAlignedBoundingBox {
    let mut k = AxisAlignedBoundingBox::EMPTY;
    g.iter().for_each(|g| k.expand_with_aabb(g.bbox));
    k
}

fn hits_box(k: &AxisAlignedBoundingBox, b: Vec3, y: Vec3) -> bool {
    let (mut near, mut distance) = (0.0f32, f32::MAX);
    for i in 0..3 {
        let (p, q) = ((k.min()[i] - b[i]) / y[i], (k.max()[i] - b[i]) / y[i]);
        (near, distance) = (near.max(p.min(q)), distance.min(p.max(q)));
    }
    near <= distance
}

/// Distance in metres at which a ray crosses a triangle (Möller–Trumbore).
fn hits_triangle(b: Vec3, y: Vec3, [p, q, r]: [Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (q - p, r - p);
    let h = y.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-12 {
        return None;
    }
    let s = b - p;
    let u = s.dot(h) / a;
    let k = s.cross(e1);
    let v = y.dot(k) / a;
    let t = e2.dot(k) / a;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-5).then_some(t)
}
