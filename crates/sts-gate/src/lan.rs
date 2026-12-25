//! Small network services of the network card: being found by name (mDNS) and handing out addresses when the machine opens
//! its own Wi-Fi (DHCP). Only reads and writes packets; the board-specific layer carries the UDP.

use alloc::vec::Vec;

pub type Ip = [u8; 4];

/// Name of the machine on the local network: `sts17.local`.
pub const HOST: &str = "sts17";
pub const MDNS_PORT: u16 = 5353;
pub const MDNS_GROUP: Ip = [224, 0, 0, 251];
/// Address of the machine on its own Wi-Fi.
pub const AP_IP: Ip = [192, 168, 4, 1];

/// Answer to "who is sts17.local?". None if nobody asked for us.
pub fn mdns(query: &[u8], ip: Ip) -> Option<Vec<u8>> {
    let name = |b: &[u8], at: usize| -> bool {
        let want = [&[crate::frame::len8(HOST.len())], HOST.as_bytes(), b"\x05local\x00"].concat();
        b.get(at..at + want.len()).is_some_and(|n| n.eq_ignore_ascii_case(&want))
    };
    // Answers (QR=1), and all but the first question of a packet, are skipped; everyone asks with a single question
    if query.len() < 12 || query[2] & 0x80 != 0 || !name(query, 12) {
        return None;
    }
    let end = 12 + HOST.len() + 8;
    let kind = u16::from_be_bytes(*query.get(end..end + 2)?.first_chunk()?);
    if kind != 1 && kind != 255 {
        return None;
    }
    let mut out = Vec::from([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
    out.extend_from_slice(&query[12..end]);
    out.extend_from_slice(&[0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4]); // A, IN, 120 sn
    out.extend_from_slice(&ip);
    Some(out)
}

/// Hands out addresses on our own Wi-Fi. The same device gets the same address.
#[derive(Default)]
pub struct Dhcp {
    leases: Vec<[u8; 6]>,
}

const LEASES_MAX: usize = 32;
const COOKIE: [u8; 4] = [99, 130, 83, 99];

impl Dhcp {
    /// The client's packet; what is returned goes to 255.255.255.255:68.
    pub fn reply(&mut self, req: &[u8]) -> Option<Vec<u8>> {
        if req.len() < 240 || req[0] != 1 || req[236..240] != COOKIE {
            return None;
        }
        let option = |want: u8| {
            let mut o = &req[240..];
            while let [code, rest @ ..] = o {
                match code {
                    0 => o = rest,
                    255 => return None,
                    _ => {
                        let (n, rest) = rest.split_first()?;
                        let (v, rest) = rest.split_at_checked(usize::from(*n))?;
                        if *code == want {
                            return Some(v);
                        }
                        o = rest;
                    }
                }
            }
            None
        };
        let mac: [u8; 6] = *req[28..].first_chunk()?;
        let slot = self.leases.iter().position(|l| *l == mac).unwrap_or_else(|| {
            if self.leases.len() >= LEASES_MAX {
                self.leases.remove(0);
            }
            self.leases.push(mac);
            self.leases.len() - 1
        });
        let ip = [AP_IP[0], AP_IP[1], AP_IP[2], 10 + crate::frame::len8(slot)];
        let kind = match option(53)? {
            [1] => 2, // discover: offer
            [3] => {
                let asked = option(50).or(Some(&req[12..16]))?;
                if asked == ip { 5 } else { 6 } // acknowledge, or "not this address, start over"
            }
            _ => return None,
        };
        let mut out = Vec::from(&req[..240]);
        out[0] = 2;
        out[8..12].fill(0);
        out[12..16].fill(0);
        out[44..236].fill(0);
        out[16..20].copy_from_slice(if kind == 6 { &[0; 4] } else { &ip });
        out[20..24].copy_from_slice(&AP_IP);
        out.extend_from_slice(&[53, 1, kind, 54, 4]);
        out.extend_from_slice(&AP_IP);
        if kind != 6 {
            // 1 day, mask. No gateway and no DNS: the phone should keep using its own line for the internet
            out.extend_from_slice(&[51, 4, 0, 1, 0x51, 0x80, 1, 4, 255, 255, 255, 0]);
        }
        out.push(255);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_only_to_its_own_name() {
        let ask = |name: &[u8], kind: u8| [&[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0], name, &[0, kind, 0, 1]].concat();
        let a = mdns(&ask(b"\x05STS17\x05local\x00", 1), [10, 0, 0, 7]).unwrap();
        assert_eq!(a[..12], [0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
        assert!(a.ends_with(&[0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 10, 0, 0, 7]));
        assert_eq!(mdns(&ask(b"\x05STS17\x05local\x00", 28), [1; 4]), None, "we have no IPv6 address");
        assert_eq!(mdns(&ask(b"\x05STS18\x05local\x00", 1), [1; 4]), None);
        assert_eq!(mdns(&a, [1; 4]), None, "does not answer its own answer");
        for n in 0..a.len() {
            mdns(&a[..n], [1; 4]);
        }
    }

    #[test]
    fn hands_out_a_steady_address() {
        let mut d = Dhcp::default();
        let mut ask = |mac: u8, kind: u8, ip: Option<Ip>| {
            let mut b = Vec::from([0; 240]);
            b[..4].copy_from_slice(&[1, 1, 6, 0]);
            b[4..8].copy_from_slice(&[9; 4]);
            b[28..34].fill(mac);
            b[236..].copy_from_slice(&COOKIE);
            b.extend_from_slice(&[53, 1, kind]);
            if let Some(ip) = ip {
                b.extend_from_slice(&[50, 4]);
                b.extend_from_slice(&ip);
            }
            b.push(255);
            let r = d.reply(&b)?;
            assert!(r[0] == 2 && r[4..8] == [9; 4] && r[28..34] == [mac; 6]);
            Some((r[242], *r[16..].first_chunk::<4>().unwrap()))
        };
        assert_eq!(ask(1, 1, None), Some((2, [192, 168, 4, 10])));
        assert_eq!(ask(2, 1, None), Some((2, [192, 168, 4, 11])));
        assert_eq!(ask(1, 3, Some([192, 168, 4, 10])), Some((5, [192, 168, 4, 10])));
        assert_eq!(ask(1, 3, Some([192, 168, 1, 50])), Some((6, [0; 4])), "an address left over from another network");
        assert_eq!(ask(1, 7, None), None);
        assert_eq!(d.reply(b"kisa"), None);
    }
}
