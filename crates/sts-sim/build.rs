//! A phone has no folder of machine models next to the program: on Android they are built into it.
//! `STS_MACHINES_DIR` is the folder `cargo sts` prepared with the models that were chosen; without it all of `sim/machines` goes in.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=STS_MACHINES_DIR");
    let mut list = Vec::new();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let dir = std::env::var_os("STS_MACHINES_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim/machines"), PathBuf::from);
        println!("cargo::rerun-if-changed={}", dir.display());
        walk(&dir, &dir, &mut list);
        list.sort();
    }
    let files: String = list.iter().map(|(name, path)| format!("({name:?}, include_bytes!({path:?}) as &[u8]),")).collect();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by cargo"));
    std::fs::write(out.join("machines.rs"), format!("&[{files}]")).expect("writing into OUT_DIR");
}

/// (path below the folder, full path) of every file the bench may read.
fn walk(root: &Path, dir: &Path, list: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).expect("folder of the machine models").flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, list);
        } else if !path.extension().is_some_and(|e| e == "md" || e == "example") {
            let name = path.strip_prefix(root).expect("below the folder").to_string_lossy().replace('\\', "/");
            list.push((name, path.canonicalize().expect("the file that was just listed")));
        }
    }
}
