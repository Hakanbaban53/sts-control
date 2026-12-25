//! The memory layout depends on the board.
use std::{env, fs, path::PathBuf};

const VERSION_FILE: &str = "../../packaging/update/version.txt";

const PICO2: &str = "MEMORY {
    FLASH : ORIGIN = 0x10000000, LENGTH = 4096K
    RAM : ORIGIN = 0x20000000, LENGTH = 512K
}
SECTIONS {
    .start_block : ALIGN(4) { __start_block_addr = .; KEEP(*(.start_block)); } > FLASH
} INSERT AFTER .vector_table;
_stext = ALIGN(ADDR(.start_block) + SIZEOF(.start_block), 8);
";

const PICO: &str = "MEMORY {
    BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
    FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100
    RAM : ORIGIN = 0x20000000, LENGTH = 256K
}
SECTIONS {
    .boot2 ORIGIN(BOOT2) : { KEEP(*(.boot2)); } > BOOT2
} INSERT BEFORE .text;
";

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("memory.x"), if env::var_os("CARGO_FEATURE_RP2040").is_some() { PICO } else { PICO2 }).unwrap();
    let text = fs::read_to_string(VERSION_FILE).unwrap();
    println!("cargo:rustc-env=STS_VERSION={}", text.lines().find_map(|l| l.strip_prefix("version ")).unwrap().trim());
    println!("cargo:rerun-if-changed={VERSION_FILE}");
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rustc-link-arg-bins=--nmagic");
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rerun-if-changed=build.rs");
}
