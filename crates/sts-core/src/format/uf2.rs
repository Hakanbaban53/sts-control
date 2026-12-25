//! Checks a UF2 firmware file, so that no wrong file is copied to the Pico.

use crate::t;
const MAGIC0: u32 = 0x0A32_4655;
const MAGIC1: u32 = 0x9E5D_5157;
const MAGIC_END: u32 = 0x0AB1_6F30;
const FLAG_FAMILY: u32 = 0x2000;
const FLAG_EXTENSION: u32 = 0x8000;

pub const FAMILY_RP2040: u32 = 0xE48B_FF56;
pub const FAMILY_ABSOLUTE: u32 = 0xE48B_FF57;
pub const FAMILY_RP2350_ARM_S: u32 = 0xE48B_FF59;
pub const FAMILY_RP2350_RISCV: u32 = 0xE48B_FF5A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Rp2040,
    Rp2350,
}

impl Chip {
    pub fn label(self) -> &'static str {
        match self {
            Chip::Rp2040 => "RP2040 (Pico / Pico W)",
            Chip::Rp2350 => "RP2350 (Pico 2 / Pico 2 W)",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Uf2Info {
    pub chip: Chip,
    pub blocks: usize,
    /// Space the firmware takes in flash (bytes).
    pub payload: usize,
    /// grblHAL board name (if it is in the file), e.g. "Steel's Plazma ST-S (STS17)".
    pub board: Option<String>,
}

fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

pub fn inspect(bytes: &[u8]) -> Result<Uf2Info, String> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(512) {
        return Err(t!("Not a UF2 file (size is not a multiple of 512)").into());
    }
    let mut chip = None;
    let mut payload = 0usize;
    for (i, block) in bytes.as_chunks::<512>().0.iter().enumerate() {
        if u32le(block, 0) != MAGIC0 || u32le(block, 4) != MAGIC1 || u32le(block, 508) != MAGIC_END {
            return Err(t!("Not a UF2 file (block {} is damaged)", i + 1));
        }
        let flags = u32le(block, 8);
        if flags & FLAG_EXTENSION != 0 && flags & FLAG_FAMILY == 0 {
            continue;
        }
        payload += u32le(block, 16) as usize;
        if flags & FLAG_FAMILY != 0 {
            match u32le(block, 28) {
                FAMILY_RP2040 => chip = Some(Chip::Rp2040),
                FAMILY_RP2350_ARM_S | FAMILY_RP2350_RISCV => chip = Some(Chip::Rp2350),
                FAMILY_ABSOLUTE => {}
                other => return Err(t!("This file is for another processor (family {})", format!("0x{other:08X}"))),
            }
        }
    }
    let chip = chip.ok_or(t!("The UF2 file has no processor information"))?;
    let needle = b"Steel's Plazma";
    // The name can be split over two blocks: blocks are joined before searching. The manufacturer name starts the same way, so the longest is taken
    let image: Vec<u8> = bytes.as_chunks::<512>().0.iter().flat_map(|b| &b[32..32 + (u32le(b, 16) as usize).min(476)]).copied().collect();
    let names = image.windows(needle.len()).enumerate().filter(|(_, w)| *w == needle).map(|(at, _)| {
        let rest = &image[at..image.len().min(at + 60)];
        String::from_utf8_lossy(rest.split(|&b| b == 0 || b == b'"').next().unwrap_or_default()).into_owned()
    });
    let board = names.max_by_key(String::len);
    Ok(Uf2Info { chip, blocks: bytes.len() / 512, payload, board })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(family: u32, flags: u32) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        b[0..4].copy_from_slice(&MAGIC0.to_le_bytes());
        b[4..8].copy_from_slice(&MAGIC1.to_le_bytes());
        b[8..12].copy_from_slice(&flags.to_le_bytes());
        b[16..20].copy_from_slice(&256u32.to_le_bytes());
        b[28..32].copy_from_slice(&family.to_le_bytes());
        b[508..512].copy_from_slice(&MAGIC_END.to_le_bytes());
        b
    }

    #[test]
    fn detects_chip_and_rejects_garbage() {
        let mut f = block(FAMILY_ABSOLUTE, FLAG_FAMILY | 0x8000);
        f.extend(block(FAMILY_RP2350_ARM_S, FLAG_FAMILY));
        let info = inspect(&f).unwrap();
        assert_eq!(info.chip, Chip::Rp2350);
        assert_eq!(info.blocks, 2);
        assert_eq!(inspect(&block(FAMILY_RP2040, FLAG_FAMILY)).unwrap().chip, Chip::Rp2040);
        // The board name may be split over two blocks
        let (mut a, mut b) = (block(FAMILY_RP2350_ARM_S, FLAG_FAMILY), block(FAMILY_RP2350_ARM_S, FLAG_FAMILY));
        a[32..47].copy_from_slice(b"Steel's Plazma\0");
        a[280..288].copy_from_slice(b"Steel's ");
        b[32..42].copy_from_slice(b"Plazma ST-");
        a.extend(b);
        assert_eq!(inspect(&a).unwrap().board.as_deref(), Some("Steel's Plazma ST-"));
        assert!(inspect(b"G0 X1\n").is_err());
        assert!(inspect(&block(0x1234_5678, FLAG_FAMILY)).is_err());
    }
}

#[cfg(test)]
mod real_file {
    /// If output of firmware/pico/build.sh is present, tries the real file too.
    #[test]
    fn built_firmware_if_present() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/out/sts17-pico2.uf2");
        let Ok(b) = std::fs::read(p) else { return };
        let i = super::inspect(&b).unwrap();
        assert_eq!(i.chip, super::Chip::Rp2350);
        assert_eq!(i.board.as_deref(), Some("Steel's Plazma ST-S (STS17)"));
    }
}
