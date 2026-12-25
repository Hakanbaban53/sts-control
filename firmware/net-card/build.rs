//! Puts the browser interface (`packaging/web/dist/*.gz`) into the firmware. If it has not been built, only the app can connect to the card.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

fn main() {
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/web/dist");
    println!("cargo::rerun-if-changed={}", dist.display());
    let mut list = String::new();
    let mut files: Vec<_> = std::fs::read_dir(&dist).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    for p in files {
        let Some(name) = p.file_name().and_then(|n| n.to_str()?.strip_suffix(".gz")) else { continue };
        let mut h = DefaultHasher::new();
        std::fs::read(&p).unwrap().hash(&mut h);
        list += &format!("File {{ path: \"/{name}\", mime: File::mime(\"{name}\"), tag: \"{:016x}\", body: include_bytes!({:?}) }},", h.finish(), p.canonicalize().unwrap());
    }
    if list.is_empty() {
        println!("cargo::warning=no browser interface: run `cargo sts web` first");
    }
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("files.rs"), format!("vec![{list}]")).unwrap();
}
