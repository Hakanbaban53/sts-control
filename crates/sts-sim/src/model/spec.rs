//! Machine model (`sim/machines/*.toml`): dimensions, plasma behaviour, and a 3D drawing file if there is one.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub name: String,
    pub travel: Travel,
    pub motor: Motor,
    pub sheet: Sheet,
    pub torch: Torch,
    pub head: HeadCard,
    pub sensor: Sensor,
    pub chassis: Chassis,
    /// Drawing file; without one the program draws the machine (`shape`).
    pub design: Option<DrawingSpec>,
    /// Folder of the model file: the drawing path is relative to it.
    #[serde(skip)]
    pub folder: PathBuf,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Travel {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motor {
    pub x_steps_mm: f64,
    pub y_steps_mm: f64,
    pub z_steps_mm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    pub x: f64,
    pub y: f64,
    pub thickness: f64,
    pub corner: [f64; 2],
    #[serde(default)]
    pub angle: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Torch {
    pub kerf: f64,
    pub pilot_ms: f64,
    pub transfer_height: f64,
    pub pierce_s_mm: f64,
    pub break_ms: f64,
    pub power_factor: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadCard {
    pub manual_z: f64,
    pub top_z: f64,
    pub touch_z: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sensor {
    pub margin: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chassis {
    pub table_z: f64,
    pub slats: Slats,
    pub tank: f64,
    /// Where the sheet has to fit: left, front, right, back (machine coordinates). The travel area if omitted.
    pub table: Option<[f64; 4]>,
    pub gantry_z: f64,
}

/// Slats under the sheet (mm): position of the first, spacing and height.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slats {
    pub first: f64,
    pub gap: f64,
    pub height: f64,
}

impl Slats {
    /// Width of a slat.
    pub const WIDTH: f64 = 4.0;

    /// Centres of the slats, up to `last`.
    pub fn slats_at(&self, last: f64) -> impl Iterator<Item = f64> {
        let (first, gap) = (self.first, self.gap);
        (0..).map(move |i| first + gap * i as f64).take_while(move |x| *x <= last)
    }
}

/// A machine drawn elsewhere (.sldasm, .glb, .gltf). Directions are axes of the drawing: "+x", "-z"…
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawingSpec {
    pub file: String,
    /// How many mm one unit of the drawing is; if omitted it is guessed from the size (metres or mm).
    pub unit_mm: Option<f64>,
    /// Direction the gantry travels in (the machine's +x).
    #[serde(default = "plus_x")]
    pub to_right: Dir,
    #[serde(default = "plus_y")]
    pub up: Dir,
    /// Where the nozzle tip is on the machine in the pose of the drawing (mm; z from the top of the sheet).
    #[serde(default)]
    pub torch_at: [f64; 3],
    /// If the drawing has no legs, so that the machine does not float: [x, y, top z] (mm).
    #[serde(default)]
    pub leg: Vec<[f64; 3]>,
    /// Rules of this model alone; they come before `template.toml`.
    #[serde(default)]
    pub rule: Vec<Rule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Dir(pub [f64; 3]);

fn plus_x() -> Dir {
    Dir([1.0, 0.0, 0.0])
}
fn plus_y() -> Dir {
    Dir([0.0, 1.0, 0.0])
}

impl TryFrom<String> for Dir {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        let error = || format!("a direction is written like \"+x\" or \"-z\": {s}");
        let (marks, axis) = s.strip_prefix('-').map_or((1.0, s.strip_prefix('+').unwrap_or(&s)), |e| (-1.0, e));
        let i = ["x", "y", "z"].iter().position(|e| *e == axis).ok_or_else(error)?;
        Ok(Dir(std::array::from_fn(|k| if k == i { marks } else { 0.0 })))
    }
}

/// What a part whose name matches one of `name` is. The single form of every mark: template, rules of the model, marks made on screen.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duty: Option<Duty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default)]
    pub rule: Vec<Rule>,
}

impl Rules {
    pub fn template() -> Self {
        toml::from_str(TEMPLATE).expect("sim/machines/template.toml")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Motion {
    #[default]
    Fixed,
    Gantry,
    Carriage,
    Head,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Duty {
    MotorX,
    MotorX2,
    MotorY,
    MotorZ,
    Torch,
    Estop,
    /// Takes away a duty the template gave by mistake.
    Nothing,
}

impl Duty {
    pub fn motion(self) -> Option<Motion> {
        match self {
            Duty::MotorX | Duty::MotorX2 => Some(Motion::Gantry),
            Duty::MotorY | Duty::MotorZ => Some(Motion::Carriage),
            Duty::Torch => Some(Motion::Head),
            Duty::Estop => Some(Motion::Fixed),
            Duty::Nothing => None,
        }
    }
}

/// Built in: the program starts even when the folder is missing.
const CLDMSTR1: &str = include_str!("../../../../sim/machines/cldmstr-1.toml");
const TEMPLATE: &str = include_str!("../../../../sim/machines/template.toml");

impl Spec {
    pub fn table(&self) -> [f64; 4] {
        self.chassis.table.unwrap_or([0.0, 0.0, self.travel.x, self.travel.y])
    }

    pub fn table_size(&self) -> [f64; 2] {
        let [x0, y0, x1, y1] = self.table();
        [x1 - x0, y1 - y0]
    }

    /// Makes the sheet fit the table: shrinks it if too large, moves it in if it hangs over.
    pub fn fit_sheet(&self, mut s: Sheet) -> Sheet {
        let [bx, by] = self.table_size();
        let t = self.table();
        (s.x, s.y) = (s.x.min(bx), s.y.min(by));
        let (sine, cs) = s.angle.to_radians().sin_cos();
        // Box covered by a tilted sheet
        let bbox = |s: &Sheet| (s.x * cs + s.y * sine.abs(), s.x * sine.abs() + s.y * cs);
        let (w, h) = bbox(&s);
        let k = (bx / w).min(by / h).min(1.0);
        (s.x, s.y) = (s.x * k, s.y * k);
        let (w, h) = bbox(&s);
        // Where the corner is inside that box
        let (left, bottom) = ((s.y * sine).max(0.0), (-s.x * sine).max(0.0));
        // When the sheet fills the table exactly the two limits are equal; rounding can put the upper one below the lower, and clamp would panic
        let clamp_in = |v: f64, lowest: f64, highest: f64| v.clamp(lowest, highest.max(lowest));
        s.corner[0] = clamp_in(s.corner[0], t[0] + left, t[2] - w + left);
        s.corner[1] = clamp_in(s.corner[1], t[1] + bottom, t[3] - h + bottom);
        s
    }

    /// The largest angle (up to 30 degrees) at which a sheet of this size still fits the table.
    pub fn largest_angle(&self, s: Sheet) -> f64 {
        let fits = |angle: &f64| {
            let f = self.fit_sheet(Sheet { angle: *angle, ..s });
            (f.x, f.y) == (s.x, s.y)
        };
        (1..=60).map(|i| f64::from(i) * 0.5).take_while(fits).last().unwrap_or(0.0)
    }

    pub fn cldmstr1() -> Self {
        toml::from_str(CLDMSTR1).expect("sim/machines/cldmstr-1.toml")
    }

    pub fn read_from(path: &Path) -> Result<Self, String> {
        let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let mut t: Self = load_table(path, 0)?.try_into().map_err(|e| error(&e))?;
        t.folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let ok = |v: f64| v.is_finite() && v > 0.0;
        let [bx, by] = t.table_size();
        if ![bx, by, t.travel.x, t.travel.y, t.motor.x_steps_mm, t.motor.y_steps_mm, t.motor.z_steps_mm, t.sheet.x, t.sheet.y, t.sheet.thickness, t.torch.kerf, t.torch.power_factor]
            .into_iter()
            .all(ok)
        {
            return Err(error(&"dimensions must be greater than zero"));
        }
        if let Some(c) = &t.design
            && c.to_right.0.iter().zip(c.up.0).any(|(a, b)| *a != 0.0 && b != 0.0)
        {
            return Err(error(&"to_right and up cannot be the same axis"));
        }
        Ok(t)
    }

    /// The model to start with. A package carries its own models: the real machine if it is among them. In the repository: CLDMSTR-1.
    pub fn preferred() -> Self {
        if packaged().is_none() {
            return Self::cldmstr1();
        }
        let all = Self::all();
        let choice = all.iter().find(|(_, p)| p.file_stem().is_some_and(|n| n == "sts17")).or_else(|| all.first());
        choice.and_then(|(_, p)| Self::read_from(p).ok()).unwrap_or_else(Self::cldmstr1)
    }

    /// Models in the `machines` folder: (name, file). Empty if there is no folder.
    pub fn all() -> Vec<(String, PathBuf)> {
        let folder = packaged().unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim/machines"));
        // A package made for some of the models also holds the files those build on: they are not offered
        let chosen: Option<Vec<String>> = std::fs::read_to_string(folder.join(CHOSEN)).ok().map(|s| s.lines().map(str::to_string).collect());
        let mut v: Vec<_> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|d| d.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml") && p.file_name().is_some_and(|n| n != "template.toml") && !p.to_string_lossy().ends_with(MARKS_SUFFIX))
            .filter(|p| chosen.as_ref().is_none_or(|c| p.file_stem().is_some_and(|n| c.iter().any(|x| n == x.as_str()))))
            .filter_map(|p| match Spec::read_from(&p) {
                Ok(t) => Some((t.name, p)),
                Err(e) => {
                    eprintln!("Model left out of the list: {e}");
                    None
                }
            })
            .collect();
        v.sort();
        v
    }
}

/// In a package: the file that names the models to offer (written by `cargo sts`).
const CHOSEN: &str = "chosen.txt";

/// Where an Android app unpacked its models; see `unpack`.
static UNPACKED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The models that came with the program: unpacked from the app, or in `machines` next to the program.
fn packaged() -> Option<PathBuf> {
    let beside = || std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("machines"))).filter(|p| p.is_dir());
    UNPACKED.get().cloned().or_else(beside)
}

/// Writes the models built into the app to `folder`, so that they are read like any other. Parts marked on this device are kept.
pub fn unpack(folder: &Path, files: &[(&str, &[u8])]) -> Result<(), String> {
    let _ = std::fs::remove_file(folder.join(CHOSEN)); // left by an earlier version of the app
    for (name, content) in files {
        let path = folder.join(name);
        if name.ends_with(MARKS_SUFFIX) && path.exists() {
            continue;
        }
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, content));
        written.map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let _ = UNPACKED.set(folder.to_path_buf());
    Ok(())
}

/// File name ending of the marks made on screen.
pub const MARKS_SUFFIX: &str = ".marks.toml";

/// Reads the file; if it names a `base`, adds to that one: everything not written here comes from there.
fn load_table(path: &Path, depth: u8) -> Result<toml::Table, String> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut t: toml::Table = std::fs::read_to_string(path).map_err(|e| error(&e))?.parse().map_err(|e| error(&e))?;
    let Some(base) = t.remove("base") else { return Ok(t) };
    let base = base.as_str().ok_or_else(|| error(&"base must be a file name"))?;
    if depth > 4 {
        return Err(error(&"the chain of base files loops back to itself"));
    }
    let mut bottom = load_table(&path.with_file_name(base), depth + 1)?;
    merge(&mut bottom, t);
    Ok(bottom)
}

fn merge(bottom: &mut toml::Table, upper: toml::Table) {
    for (k, v) in upper {
        match (bottom.get_mut(&k), v) {
            (Some(toml::Value::Table(a)), toml::Value::Table(u)) => merge(a, u),
            (_, v) => drop(bottom.insert(k, v)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_lists_only_its_differences() {
        let k = std::env::temp_dir().join(format!("sts-spec-{}", std::process::id()));
        std::fs::create_dir_all(&k).unwrap();
        std::fs::write(k.join("cldmstr-1.toml"), CLDMSTR1).unwrap();
        std::fs::write(k.join("b.toml"), "base = \"cldmstr-1.toml\"\nname = \"B\"\n[travel]\nx = 3000.0\n[design]\nfile = \"b.glb\"\nup = \"+z\"\n").unwrap();
        let (u, b) = (Spec::cldmstr1(), Spec::read_from(&k.join("b.toml")).unwrap());
        assert_eq!((b.name.as_str(), b.travel.x, b.travel.y, b.motor.x_steps_mm), ("B", 3000.0, u.travel.y, u.motor.x_steps_mm));
        assert_eq!(b.design.unwrap().up, Dir([0.0, 0.0, 1.0]));
        std::fs::write(k.join("c.toml"), "base = \"c.toml\"").unwrap();
        std::fs::write(k.join("d.toml"), "base = \"cldmstr-1.toml\"\n[travel]\nwidth = 1.0\n").unwrap();
        assert!(Spec::read_from(&k.join("c.toml")).is_err() && Spec::read_from(&k.join("d.toml")).is_err());
        std::fs::remove_dir_all(k).unwrap();
        assert!(!Rules::template().rule.is_empty() && Spec::all().iter().any(|(a, _)| a == "CLDMSTR-1"));
    }

    /// On a sheet that fits exactly, rounding swaps the two limits (193.18112446065040 > …018); no angle or size may panic.
    #[test]
    fn fits_at_every_angle_and_size() {
        for t in Spec::all().iter().map(|(_, y)| Spec::read_from(y).unwrap()) {
            for angle in (-60..=60).map(|a| f64::from(a) * 0.5) {
                for (x, y) in [(2000.0, 1000.0), (3000.0, 1500.0), (6000.0, 2000.0), (1000.0, 2000.0), (333.3, 777.7)] {
                    for corner in [[-9e9, 9e9], [9e9, -9e9], t.sheet.corner] {
                        let s = t.fit_sheet(Sheet { x, y, angle, corner, ..t.sheet });
                        assert!(s.x > 0.0 && s.corner.iter().all(|k| k.is_finite()));
                    }
                }
            }
        }
    }

    #[test]
    fn sheet_fits_the_table() {
        for t in Spec::all().iter().map(|(_, y)| Spec::read_from(y).unwrap()) {
            let [x0, y0, x1, y1] = t.table();
            for (x, y, angle) in [(9000.0, 9000.0, 0.0), (9000.0, 200.0, 30.0), (1200.0, 1200.0, -12.0), (300.0, 200.0, 0.0)] {
                let s = t.fit_sheet(Sheet { x, y, angle, ..t.sheet });
                let (sine, cs) = s.angle.to_radians().sin_cos();
                for (a, b) in [(0.0, 0.0), (s.x, 0.0), (0.0, s.y), (s.x, s.y)] {
                    let (px, py) = (s.corner[0] + a * cs - b * sine, s.corner[1] + a * sine + b * cs);
                    assert!(px > x0 - 1e-6 && px < x1 + 1e-6 && py > y0 - 1e-6 && py < y1 + 1e-6, "{}: {s:?} {px} {py}", t.name);
                }
            }
            assert_eq!(t.fit_sheet(t.sheet), t.sheet, "the model's own sheet does not change");
            let most = t.largest_angle(t.sheet);
            let turned = |angle| t.fit_sheet(Sheet { angle, ..t.sheet });
            assert!(most > 0.0 && turned(most).x == t.sheet.x && turned(most + 0.5).x < t.sheet.x, "{most}");
        }
    }
}
