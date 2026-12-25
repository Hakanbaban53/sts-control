//! Bytes from the network or from the other board must never crash the network card. A fixed seed: a failure repeats.

use sts_gate::{Decoder, auth, keep, lan, serial, web};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n.max(1) as u64).unwrap_or(0)
    }

    /// Random bytes mixed with pieces the readers look for.
    fn bytes(&mut self) -> Vec<u8> {
        const BITS: &[&[u8]] = &[
            b"GET / HTTP/1.1\r\n",
            b"Upgrade: websocket\r\n",
            b"Sec-WebSocket-Key: x\r\n",
            b"\r\n\r\n",
            b"\x05sts17\x05local\x00\x00\x01\x00\x01",
            b"\x81\xfe\xff\xff",
            b"\x82\xff\xff\xff\xff\xff\xff\xff\xff\xff",
            b"\x00\x00\x00\x01\x00\x00",
            b"\x01\x00\x00",
            b"\x0d\x04\x00",
        ];
        let mut out = Vec::new();
        for _ in 0..self.below(40) {
            if self.below(3) == 0 {
                out.extend_from_slice(BITS[self.below(BITS.len())]);
            } else {
                let n = self.below(64);
                out.extend((0..n).map(|_| self.below(256).to_le_bytes()[0]));
            }
        }
        out
    }
}

struct Memory(Vec<u8>);

impl keep::Flash for Memory {
    fn read(&mut self, at: usize, buf: &mut [u8]) -> bool {
        self.0.get(at..at + buf.len()).map(|from| buf.copy_from_slice(from)).is_some()
    }
    fn erase(&mut self, _: usize) -> bool {
        true
    }
    fn write(&mut self, _: usize, _: &[u8]) -> bool {
        true
    }
}

#[test]
fn garbage_is_refused_without_a_crash() {
    let mut rng = Rng(0x5157_1703);
    for round in 0..4000 {
        let b = rng.bytes();
        let read = std::panic::catch_unwind(|| {
            let mut d = Decoder::default();
            d.push(&b);
            while let Ok(Some(_)) = d.to_gate() {}
            let mut d = Decoder::default();
            d.push(&b);
            while let Ok(Some(_)) = d.from_gate() {}
            let _ = lan::mdns(&b, [10, 0, 0, 1]);
            let _ = web::Conn::default().push(&b, &[]);
            serial::Rx::default().push(&b, &mut Vec::new());
            let _ = auth::unpack(&b);
            let _ = keep::Keep::open(&mut Memory(b.clone()));
        });
        assert!(read.is_ok(), "round {round} crashed on {b:?}");
    }
}
