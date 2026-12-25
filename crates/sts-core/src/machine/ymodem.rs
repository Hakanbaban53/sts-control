//! YMODEM sender: for writing a cutting file to grblHAL's SD card (`SDCARD_ENABLE 2`).
//!
//! The grblHAL receiver (sdcard/ymodem.c) catches the first SOH/STX byte that arrives while idle. The flow:
//! header packet (0: "name\0size\0") → ACK + 'C'; data packets (1, 2, ...) → ACK for each;
//! EOT → ACK + 'C'; empty header packet (end of the batch) → ACK. NAK for a faulty packet, CAN CAN to cancel.
//! CRC16-CCITT (XMODEM: polynomial 0x1021, initial value 0), big endian.

pub const SOH: u8 = 0x01;
pub const STX: u8 = 0x02;
pub const EOT: u8 = 0x04;
pub const ACK: u8 = 0x06;
pub const NAK: u8 = 0x15;
pub const CAN: u8 = 0x18;
pub const PAD: u8 = 0x1A;

pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

fn packet(num: u8, payload: &[u8], size: usize, fill: u8) -> Vec<u8> {
    let mut data = payload.to_vec();
    data.resize(size, fill);
    let mut p = Vec::with_capacity(size + 5);
    p.push(if size == 128 { SOH } else { STX });
    p.push(num);
    p.push(!num);
    let crc = crc16(&data);
    p.extend_from_slice(&data);
    p.extend_from_slice(&crc.to_be_bytes());
    p
}

/// Packets to send, in order: header, data packets. EOT and the closing packet are sent separately.
pub fn packets(name: &str, data: &[u8]) -> Vec<Vec<u8>> {
    let mut head = Vec::new();
    head.extend_from_slice(name.as_bytes());
    head.push(0);
    head.extend_from_slice(data.len().to_string().as_bytes());
    head.push(0);
    let mut out = vec![packet(0, &head, if head.len() > 128 { 1024 } else { 128 }, 0)];
    for (i, chunk) in data.chunks(1024).enumerate() {
        let size = if chunk.len() <= 128 { 128 } else { 1024 };
        out.push(packet((i + 1).to_le_bytes()[0], chunk, size, PAD));
    }
    out
}

/// The empty header packet that ends the batch transfer.
pub fn closing_packet() -> Vec<u8> {
    packet(0, &[], 128, 0)
}

/// Temporary file on the card for a job started from the app: overwritten by every cut and not shown in the file list.
pub const JOB_FILE: &str = "CUT.NC";

/// Short and safe file name on the SD card (8.3, upper case).
pub fn sd_name(name: &str) -> String {
    let stem: String = name.split('.').next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_ascii_uppercase();
    format!("{}.NC", if stem.is_empty() { "STS17".into() } else { stem })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_xmodem_check_value() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
    }

    #[test]
    fn packets_layout() {
        let data = vec![b'G'; 1500];
        let p = packets("A.NC", &data);
        assert_eq!(p.len(), 3);
        assert_eq!(&p[0][..3], &[SOH, 0, 0xFF]);
        assert_eq!(&p[0][3..13], b"A.NC\x001500\x00");
        assert_eq!(p[0].len(), 128 + 5);
        assert_eq!(&p[1][..3], &[STX, 1, 0xFE]);
        assert_eq!(p[1].len(), 1024 + 5);
        // The last piece is 476 bytes: padded to a 1024 packet
        assert_eq!(p[2][0], STX);
        assert_eq!(p[2][3 + 476], PAD);
        let crc = u16::from_be_bytes([p[2][1027], p[2][1028]]);
        assert_eq!(crc, crc16(&p[2][3..1027]));
        assert_eq!(sd_name("flange-plate (2).mpg"), "FLANGEPL.NC");
        assert_eq!(closing_packet()[3], 0);
    }
}
