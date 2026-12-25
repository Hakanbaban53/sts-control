//! A machine drawn elsewhere: a small assembly in millimetres with Z up is written, read and marked.
#![cfg(feature = "window")]

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use sts_sim::design::{Design, Traits};
use sts_sim::shape::to_world;
use sts_sim::spec::{Duty, Motion, Rule, Spec};

/// Boxes with corners `a` and `b`, in the drawing's own unit. (name, parent node, box)
type NodeSpec = (&'static str, Option<usize>, Option<([f32; 3], [f32; 3])>);

fn gltf(nodes_in: &[NodeSpec]) -> Value {
    let (mut data, mut views, mut accessors, mut mesh, mut nodes) = (Vec::<u8>::new(), vec![], vec![], vec![], vec![]);
    for (i, (name, _, bbox)) in nodes_in.iter().enumerate() {
        let child: Vec<usize> = (0..nodes_in.len()).filter(|&k| nodes_in[k].1 == Some(i)).collect();
        let mut n = json!({ "name": name });
        if !child.is_empty() {
            n["children"] = json!(child);
        }
        if let Some((a, b)) = bbox {
            let corners = |i: usize| std::array::from_fn::<f32, 3, _>(|e| if i >> e & 1 == 1 { b[e] } else { a[e] });
            let start = data.len();
            (0..8).flat_map(corners).for_each(|v| data.extend(v.to_le_bytes()));
            let face = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
            face.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]).for_each(|v: u16| data.extend(v.to_le_bytes()));
            views.extend([json!({"buffer": 0, "byteOffset": start, "byteLength": 96}), json!({"buffer": 0, "byteOffset": start + 96, "byteLength": 72})]);
            let v = views.len() - 2;
            accessors.extend([
                json!({"bufferView": v, "componentType": 5126, "count": 8, "type": "VEC3", "min": a, "max": b}),
                json!({"bufferView": v + 1, "componentType": 5123, "count": 36, "type": "SCALAR"}),
            ]);
            mesh.push(json!({"primitives": [{"attributes": {"POSITION": v}, "indices": v + 1}]}));
            n["mesh"] = json!(mesh.len() - 1);
        }
        nodes.push(n);
    }
    let hex_bytes: String = data.iter().map(|b| format!("%{b:02X}")).collect();
    json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": nodes, "meshes": mesh, "accessors": accessors, "bufferViews": views,
        "buffers": [{"byteLength": data.len(), "uri": format!("data:application/octet-stream,{hex_bytes}")}],
    })
}

/// The torch tip is at (500, 300, 104); the top of the sheet at 100.
const MACHINE: &[NodeSpec] = &[
    ("STS-17 CNC PLASMA", None, None),
    ("Masa", Some(0), Some(([0.0, 0.0, 0.0], [1500.0, 1500.0, 90.0]))),
    ("KÖPRÜ ASM-1", Some(0), None),
    ("Kiriş", Some(2), Some(([560.0, -100.0, 300.0], [640.0, 1600.0, 400.0]))),
    ("Motor_X-1", Some(2), Some(([560.0, -180.0, 200.0], [620.0, -110.0, 260.0]))),
    ("M8x20 Civata-14", Some(2), Some(([570.0, 0.0, 400.0], [578.0, 8.0, 420.0]))),
    ("Vidalı mil", Some(2), Some(([700.0, 0.0, 400.0], [708.0, 8.0, 900.0]))),
    ("TORÇ-1", Some(0), None),
    ("Meme", Some(7), Some(([495.0, 295.0, 104.0], [505.0, 305.0, 120.0]))),
    ("Gövde", Some(7), Some(([485.0, 285.0, 120.0], [515.0, 315.0, 250.0]))),
    ("Parça 7", Some(0), Some(([900.0, 900.0, 100.0], [950.0, 950.0, 150.0]))),
];

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let k = std::env::temp_dir().join(format!("sts-design-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&k).unwrap();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim/machines/cldmstr-1.toml");
        std::fs::copy(repo, k.join("cldmstr-1.toml")).unwrap();
        std::fs::write(k.join("m.gltf"), gltf(MACHINE).to_string()).unwrap();
        std::fs::write(k.join("m.toml"), "base = \"cldmstr-1.toml\"\nname = \"Test\"\n[design]\nfile = \"m.gltf\"\nup = \"+z\"\ntorch_at = [500.0, 300.0, 4.0]\n").unwrap();
        Self(k)
    }
    fn read_from(&self) -> Design {
        Design::read_from(&Spec::read_from(&self.0.join("m.toml")).unwrap()).unwrap().unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn traits(z: &Design, name: &str) -> Traits {
    let mut v = z.members(name).map(|i| z.traits[i]);
    let r = v.next().unwrap_or_else(|| panic!("no {name}"));
    assert!(v.all(|q| q == r), "{name}");
    r
}

#[test]
fn template_knows_parts_by_name_and_the_torch_lands_in_place() {
    let k = Folder::new("template");
    let z = k.read_from();
    assert!(z.warnings.is_empty(), "{:?}", z.warnings);
    let r = |h, g| Traits { motion: h, duty: g, hidden: false };
    assert_eq!(traits(&z, "Masa"), r(Motion::Fixed, None));
    assert_eq!(traits(&z, "Kiriş"), r(Motion::Gantry, None));
    assert_eq!(traits(&z, "Motor_X-1"), r(Motion::Gantry, Some(Duty::MotorX)));
    assert_eq!(traits(&z, "TORÇ-1"), r(Motion::Head, Some(Duty::Torch)));
    assert!(traits(&z, "M8x20 Civata-14").hidden && !traits(&z, "Vidalı mil").hidden);
    // Millimetres are recognised, and the table top (90) lands 10 mm under the top of the sheet
    let table_top = &z.geo[z.members("Masa").next().unwrap()];
    let upper = table_top.points.iter().map(|p| *p + z.offset).fold(f32::MIN, |a, p| a.max(p.y));
    assert!((upper - to_world(0.0, 0.0, -10.0).y).abs() < 1e-4, "{upper}");
}

#[test]
fn marks_from_the_screen_are_kept_and_win_over_the_template() {
    let k = Folder::new("marks");
    let mut z = k.read_from();
    z.set_mark(Rule { name: vec!["Parça 7".into()], duty: Some(Duty::MotorY), ..Default::default() }).unwrap();
    z.set_mark(Rule { name: vec!["Motor_X-1".into()], duty: Some(Duty::MotorX2), ..Default::default() }).unwrap();
    z.set_mark(Rule { name: vec!["Masa".into()], motion: Some(Motion::Head), ..Default::default() }).unwrap();
    z.set_mark(Rule { name: vec!["Masa".into()], ..Default::default() }).unwrap(); // taken back
    // The drawing was updated: same names, another layout
    std::fs::write(k.0.join("m.gltf"), gltf(MACHINE).to_string()).unwrap();
    let z = k.read_from();
    assert_eq!((traits(&z, "Parça 7").duty, traits(&z, "Parça 7").motion), (Some(Duty::MotorY), Motion::Carriage));
    assert_eq!(traits(&z, "Motor_X-1").duty, Some(Duty::MotorX2));
    assert_eq!(traits(&z, "Masa").motion, Motion::Fixed);
}

#[test]
fn the_clicked_part_is_found() {
    let k = Folder::new("click");
    let z = k.read_from();
    let from_above = |x, y| z.pick_part(to_world(x, y, 2000.0), to_world(0.0, 0.0, -1.0) * 1000.0, |_| to_world(0.0, 0.0, 0.0)).map(|i| z.geo[i].name().to_string());
    assert_eq!(from_above(920.0, 920.0).as_deref(), Some("Parça 7"));
    assert_eq!(from_above(574.0, 4.0).as_deref(), Some("Kiriş")); // the bolt on top of it is hidden
    assert_eq!(from_above(3000.0, 0.0), None);
}

/// A real drawing: the SolidWorks file is read directly and every moving part is recognised.
#[test]
#[ignore = "needs sim/machines/sts17.local.toml and its drawing, which are not in the repository"]
fn the_sts17_drawing_is_read() {
    let route = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim/machines/sts17.local.toml");
    let z = Design::read_from(&Spec::read_from(&route).unwrap()).unwrap().unwrap();
    for g in [Duty::MotorX, Duty::MotorX2, Duty::MotorY, Duty::MotorZ, Duty::Torch] {
        assert!(z.traits.iter().any(|r| r.duty == Some(g)), "no {g:?}");
    }
    // No triangle sticks out of the drawing: names and places were matched correctly
    let limit = to_world(2500.0, -1300.0, 600.0);
    assert!(z.geo.iter().flat_map(|g| &g.points).map(|p| *p + z.offset).all(|p| p.x > -0.1 && p.x < limit.x && p.z.abs() < limit.z && p.y.abs() < limit.y));
    assert!(z.geo.iter().flat_map(|g| g.triangles.iter().flatten().map(|i| (*i as usize) < g.points.len())).all(|v| v));
}
