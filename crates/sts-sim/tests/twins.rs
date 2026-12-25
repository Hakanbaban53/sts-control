//! Numbers that two boards must agree on are written twice, once in C and once in Rust: neither can include the other.
//! This reads both sources and fails when one of them is changed alone.

use std::path::Path;

fn source(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Value of `#define NAME 1000u` or `const NAME: u32 = 1_000;` in a source file; products such as `2044 * 1024` too.
fn value(file: &str, name: &str) -> f64 {
    let text = source(file);
    let line = text.lines().find_map(|l| {
        let l = l.trim().trim_start_matches("pub ");
        l.strip_prefix("#define ")
            .and_then(|r| r.trim_start().strip_prefix(name))
            .filter(|r| r.starts_with(' '))
            .or_else(|| l.strip_prefix("const ")?.strip_prefix(name)?.strip_prefix(':')?.split_once('=').map(|(_, v)| v))
    });
    let line = line.unwrap_or_else(|| panic!("{name} is missing in {file}"));
    let expression = line.split("//").next().unwrap_or_default();
    expression
        .split('*')
        .map(|v| {
            let v = v.trim_matches([' ', '(', ')', ';', 'u']).replace('_', "");
            v.strip_prefix("0x").map_or_else(|| v.parse().ok(), |h| u32::from_str_radix(h, 16).ok().map(f64::from)).unwrap_or_else(|| panic!("{name} in {file}: {line}"))
        })
        .product()
}

const NET_C: &str = "firmware/pico/grblhal/sts17_net.c";
const HEAD_C: &str = "firmware/pico/grblhal/sts17_head.c";
const UPDATE_C: &str = "firmware/pico/grblhal/sts17_update.c";
const SLOTS_C: &str = "firmware/pico/grblhal/sts17_slots.c";
const SERIAL: &str = "crates/sts-gate/src/serial.rs";
const GATE: &str = "crates/sts-gate/src/gate.rs";

#[test]
fn main_pico_and_network_card() {
    for name in ["START", "DATA_MAX"] {
        assert_eq!(value(NET_C, name), value(SERIAL, name), "{name}");
    }
    assert!(source(NET_C).contains(&format!("stream_open_instance(0, {},", value(SERIAL, "BAUD"))));
    assert_eq!(value(NET_C, "ORPHAN_MS"), value(GATE, "ORPHAN_S") * 1000.0);
    assert!(value(NET_C, "LINK_MS") >= 3.0 * value(SERIAL, "BEAT_S") * 1000.0, "a single lost frame must not look like a silent card");
    assert!(value("firmware/pico/grblhal/my_plugin.c", "STS17_DOG_MS") < value(GATE, "FROZEN_S") * 1000.0, "the board's own watchdog comes before the restart by the network card");
}

#[test]
fn main_pico_and_head_card() {
    assert_eq!(value(HEAD_C, "LINE_MS"), value("crates/sts-head/src/link.rs", "LINE_MS"));
    assert_eq!(value(HEAD_C, "LINK_MS"), value("crates/sts-head/src/lib.rs", "LINK_MS"));
    assert!(source(HEAD_C).contains("stream_open_instance(1, 115200,") && source("firmware/head-card/src/main.rs").contains("UartConfig::new(115_200.Hz()"));
}

#[test]
fn updates() {
    assert_eq!(value(UPDATE_C, "HEAD_MAX"), sts_package::HEAD_MAX as f64);
    let chunk = value("crates/sts-package/src/board.rs", "CHUNK");
    assert!(source(UPDATE_C).contains(&format!("data[{chunk}]")), "the piece that is sent and the room for it on the board");
    for name in ["SLOT_A", "SLOT_B", "SLOT_SIZE", "NOTE_AT", "NOTE"] {
        assert_eq!(value(SLOTS_C, name), value("firmware/head-card/src/slot.rs", name), "{name}: the slots are the same on both Picos");
    }
    let table: serde_json::Value = serde_json::from_str(&source("firmware/pico/grblhal/partitions.json")).expect("partitions.json");
    for (i, name) in ["SLOT_A", "SLOT_B"].into_iter().enumerate() {
        let part = &table["partitions"][i];
        assert_eq!(part["start"], format!("{}K", value(SLOTS_C, name) / 1024.0), "{name}");
        assert_eq!(part["size"], format!("{}K", value(SLOTS_C, "SLOT_SIZE") / 1024.0), "{name}");
    }
}
