//! Reads the display picture of a SolidWorks assembly (.SLDASM): names, positions, triangles and colours of the parts.
//!
//! The format is undocumented and was worked out from files (tried with SolidWorks 2024+). The file consists of compressed
//! streams; `Contents/DisplayLists` holds the triangles SolidWorks draws on screen. The order inside: a component record (name, place,
//! configuration, model, file path), then the faces of that model; when the same model comes again only the record is written.
//! The first appearance record after a face is its colour. The solid model (Parasolid) is not read.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::rc::Rc;
use three_d::*;

/// Faces of the same colour; in the part's own coordinates, metres.
#[derive(Default)]
pub struct Faces {
    pub color: [u8; 3],
    pub points: Vec<Vec3>,
    pub normal: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

pub struct Component {
    /// From sub-assembly to part: "plazma brenner-1", "triska-1".
    pub names: Vec<String>,
    pub place: Mat4,
    pub faces: Rc<Vec<Faces>>,
}

/// The bluish grey SolidWorks gives to a part without a colour; shown as steel grey.
const COLORLESS: [u8; 3] = [202, 209, 238];
const STEEL: [u8; 3] = [172, 176, 182];
const TEXT_MARK: &[u8] = &[0xff, 0xfe, 0xff];

/// Components, and the names of those whose faces were not found (suppressed or hidden ones).
pub fn read_from(file: &[u8]) -> Result<(Vec<Component>, Vec<String>), String> {
    let d = stream(file, "Contents/DisplayLists").ok_or("Not an assembly file of SolidWorks 2015 or later, or its display picture was not saved")?;
    let records = records(&d);
    let mut models: HashMap<[String; 3], Rc<Vec<Faces>>> = HashMap::new();
    let (mut v, mut missing) = (Vec::new(), Vec::new());
    for (i, k) in records.iter().enumerate() {
        let last = records.get(i + 1).map_or(d.len(), |k| k.start);
        let faces = faces(&d[k.start..last]);
        if !faces.is_empty() {
            models.insert(k.model.clone(), Rc::new(faces));
        }
        let names: Vec<String> = k.name.split('/').map(|a| plain_label(a).to_string()).collect();
        match models.get(&k.model) {
            Some(y) => v.push(Component { names, place: k.place, faces: y.clone() }),
            // A sub-assembly has no faces of its own, its parts follow it
            None if records.get(i + 1).is_some_and(|s| s.name.starts_with(&format!("{}/", k.name))) => {}
            None => missing.extend(names.last().cloned()),
        }
    }
    if v.is_empty() { Err("There is no part to draw in the assembly".into()) } else { Ok((v, missing)) }
}

/// "Parça7^ST'S 17-1@ST'S 17" → "Parça7-1"
fn plain_label(a: &str) -> std::borrow::Cow<'_, str> {
    let a = a.split('@').next().unwrap_or(a);
    match (a.split_once('^'), a.rsplit_once('-')) {
        (Some((name, _)), Some((_, no))) => format!("{name}-{no}").into(),
        _ => a.into(),
    }
}

/// Opens the named stream in the file.
fn stream(b: &[u8], name: &str) -> Option<Vec<u8>> {
    const SIGNATURE: &[u8] = &[0x14, 0, 6, 0, 8, 0];
    let name: Vec<u8> = name.bytes().map(|c| c.rotate_left(4)).collect();
    // signature, ?, digest, compressed size, plain size, name length, name, data
    gap(b, SIGNATURE, 0).find_map(|i| {
        let (jammed, opened, n) = (u32le(b, i + 14)?, u32le(b, i + 18)?, u32le(b, i + 22)?);
        let start = i + 26;
        if b.get(start..start.checked_add(n)?)? != name {
            return None;
        }
        let mut v = Vec::new();
        flate2::read::DeflateDecoder::new(b.get(start + n..(start + n).checked_add(jammed)?)?).take(opened as u64 + 1).read_to_end(&mut v).ok()?;
        (v.len() == opened).then_some(v)
    })
}

struct Recorded {
    start: usize,
    name: String,
    place: Mat4,
    /// Configuration, model name, file path: those that share all three have the same faces.
    model: [String; 3],
}

fn records(d: &[u8]) -> Vec<Recorded> {
    const PATTERN_END: &str = "_COMPPATEND";
    let names: Vec<(usize, usize, String)> = gap(d, TEXT_MARK, 0).filter_map(|i| write_text(d, i).filter(|(s, _)| s.contains('@')).map(|(s, last)| (i, last, s))).collect();
    // The start and end of a pattern look like records too but are not parts
    let pattern_marks: HashSet<String> = names.iter().filter_map(|(.., s)| s.strip_suffix(PATTERN_END)).map(String::from).collect();
    names
        .into_iter()
        .filter(|(.., s)| !s.ends_with(PATTERN_END) && !pattern_marks.contains(s))
        .filter_map(|(start, last, name)| {
            let place = corner(d, last)?;
            let mut i = last;
            let mut next_text = || {
                i = gap(d, TEXT_MARK, i).next()?;
                let (s, j) = write_text(d, i)?;
                i = j;
                Some(s)
            };
            Some(Recorded { start, name, place, model: [next_text()?, next_text()?, next_text()?] })
        })
        .collect()
}

/// 1: rotation (rows are the axes of the part) and translation, 0: translation only; then the scale.
fn corner(d: &[u8], i: usize) -> Option<Mat4> {
    let n = if *d.get(i)? == 1 { 9 } else { 0 };
    let f = |k: usize| Some(f64::from_le_bytes(d.get(i + 1 + 8 * k..i + 9 + 8 * k)?.try_into().ok()?) as f32);
    let v = |k: usize| Some(vec3(f(k)?, f(k + 1)?, f(k + 2)?));
    let (t, unit_scale) = (v(n)?, f(n + 3)?);
    let [x, y, z] = if n == 9 { [v(0)?, v(3)?, v(6)?] } else { [Vec3::unit_x(), Vec3::unit_y(), Vec3::unit_z()] };
    let m = Mat4::from_cols((x * unit_scale).extend(0.0), (y * unit_scale).extend(0.0), (z * unit_scale).extend(0.0), t.extend(1.0));
    m.is_finite().then_some(m)
}

fn faces(d: &[u8]) -> Vec<Faces> {
    // Array header: element size, type, 2; then the number of elements
    let header = |length: u32, kind: u32| -> Vec<u8> { [length, kind, 2].iter().flat_map(|v| v.to_le_bytes()).collect() };
    let (band, vector) = (header(4, 8), header(12, 100));
    let mut colors_of = appearances(d).into_iter().peekable();
    let mut v: Vec<Faces> = Vec::new();
    let mut i = 0;
    while let Some(k) = gap(d, &band, i).next() {
        i = k + 1;
        let Some(face) = (|| {
            let n = u32le(d, k + 12)?;
            let lengths: Vec<usize> = (0..n.min(d.len())).map(|j| u32le(d, k + 16 + 4 * j)).collect::<Option<_>>()?;
            let p = k + 16 + 4 * n;
            let number = u32le(d, p + 12)?;
            let q = p + 16 + 12 * number;
            let valid = number >= 3 && lengths.iter().sum::<usize>() == number && d.get(p..p + 12)? == vector && d.get(q..q + 12)? == vector && u32le(d, q + 12)? == number;
            valid.then_some(())?;
            Some((lengths, vectors(d, p + 16, number)?, vectors(d, q + 16, number)?, q + 16 + 12 * number))
        })() else {
            continue;
        };
        let (lengths, points, normal, last) = face;
        i = last;
        while colors_of.peek().is_some_and(|r| r.0 < last) {
            colors_of.next();
        }
        let color = colors_of.peek().map(|r| r.1).filter(|r| *r != COLORLESS).unwrap_or(STEEL);
        let y = match v.iter_mut().position(|y| y.color == color) {
            Some(k) => &mut v[k],
            None => {
                v.push(Faces { color, ..Default::default() });
                v.last_mut().unwrap()
            }
        };
        let mut start = y.points.len() as u32;
        for b in lengths {
            let b = b as u32;
            y.triangles.extend((2..b).map(|j| if j % 2 == 0 { [start + j - 2, start + j - 1, start + j] } else { [start + j - 1, start + j - 2, start + j] }));
            start += b;
        }
        y.points.extend(points);
        y.normal.extend(normal);
    }
    v
}

/// Appearance records: (position, colour). Colour, 5 zeros, second colour, 0, two texts, ambient light factor (always 1.0).
fn appearances(d: &[u8]) -> Vec<(usize, [u8; 3])> {
    gap(d, TEXT_MARK, 12)
        .filter_map(|i| {
            let b = d.get(i - 12..i)?;
            if b[3..8] != [0; 5] || b[11] != 0 {
                return None;
            }
            let j = write_text(d, write_text(d, i)?.1)?.1;
            (d.get(j..j + 8)? == 1f64.to_le_bytes()).then_some((i, [b[0], b[1], b[2]]))
        })
        .collect()
}

fn vectors(d: &[u8], i: usize, n: usize) -> Option<Vec<Vec3>> {
    let b = d.get(i..i + 12 * n)?;
    let v: Vec<Vec3> = b.as_chunks::<12>().0.iter().map(|c| vec3(f32le(c, 0), f32le(c, 4), f32le(c, 8))).collect();
    v.iter().all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite()).then_some(v)
}

/// MFC text: FF FE FF, length (if 255, 2 more bytes follow), UTF-16.
fn write_text(d: &[u8], i: usize) -> Option<(String, usize)> {
    if d.get(i..i + 3)? != TEXT_MARK {
        return None;
    }
    let (n, j) = match *d.get(i + 3)? {
        255 => (u16::from_le_bytes([*d.get(i + 4)?, *d.get(i + 5)?]) as usize, i + 6),
        n => (n as usize, i + 4),
    };
    let b: Vec<u16> = d.get(j..j + 2 * n)?.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    Some((String::from_utf16_lossy(&b), j + 2 * n))
}

fn u32le(d: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize)
}

fn f32le(d: &[u8], i: usize) -> f32 {
    f32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]])
}

fn gap<'a>(d: &'a [u8], what: &'a [u8], start: usize) -> impl Iterator<Item = usize> + 'a {
    let first = what[0];
    let mut i = start;
    std::iter::from_fn(move || {
        while let Some(k) = d.get(i..)?.iter().position(|b| *b == first) {
            i += k + 1;
            if d[i - 1..].starts_with(what) {
                return Some(i - 1);
            }
        }
        None
    })
}
