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

fn packet(num: u8, payload: &[u8]) -> Vec<u8> {
    let size = if payload.len() <= 128 { 128 } else { 1024 };
    let mut data = payload.to_vec();
    data.resize(size, 0);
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
/// The file is filled up with empty lines to whole packets. Otherwise the board waits for EOT (4) alone after the last packet: if that one
/// goes out twice and is number 4, the board takes its number for the end and runs the rest of it as commands.
pub fn packets(name: &str, data: &[u8]) -> Vec<Vec<u8>> {
    let mut data = data.to_vec();
    data.resize(data.len().next_multiple_of(1024), b'\n');
    let mut out = vec![packet(0, format!("{name}\0{}\0", data.len()).as_bytes())];
    out.extend(data.chunks(1024).enumerate().map(|(i, chunk)| packet((i + 1).to_le_bytes()[0], chunk)));
    out
}

/// The empty header packet that ends the batch transfer.
pub fn closing_packet() -> Vec<u8> {
    packet(0, &[])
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
        assert_eq!(&p[0][3..13], b"A.NC\x002048\x00");
        assert_eq!(p[0].len(), 128 + 5);
        assert_eq!(&p[1][..3], &[STX, 1, 0xFE]);
        assert_eq!(p[1].len(), 1024 + 5);
        // The last piece is 476 bytes: filled up with empty lines
        assert_eq!(p[2][0], STX);
        assert_eq!(p[2][3 + 476], b'\n');
        let crc = u16::from_be_bytes([p[2][1027], p[2][1028]]);
        assert_eq!(crc, crc16(&p[2][3..1027]));
        assert_eq!(sd_name("flange-plate (2).mpg"), "FLANGEPL.NC");
        assert_eq!(closing_packet()[3], 0);
    }
}
