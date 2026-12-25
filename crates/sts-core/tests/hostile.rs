//! Input from outside (a cutting file, a line from the board) must never crash the app, however broken it is.
//! The "random" input comes from a fixed seed, so a failure repeats.

use sts_core::{essi, gcode, grbl, load, record::Recording, uf2};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n.max(1) as u64).unwrap_or(0)
    }
}

/// Pieces that readers trip over: huge and odd numbers, unfinished constructs, characters longer than one byte.
const BITS: &[&str] = &[
    "+",
    "-",
    ".",
    "*",
    "(",
    ")",
    "[",
    "]",
    "<",
    ">",
    "|",
    ":",
    ",",
    "=",
    "$",
    ";",
    "%",
    "\n",
    "\r",
    " ",
    "0",
    "9",
    "99999999999999999999",
    "1e308",
    "-1e308",
    "nan",
    "inf",
    "G",
    "M",
    "X",
    "Y",
    "I",
    "J",
    "R",
    "F",
    "ğ",
    "€",
    "\u{0}",
    "G02",
    "G03",
    "G91",
    "G20",
    "M07",
    "5",
    "6",
    "7",
    "8",
    "50",
    "+100+0+50+",
    "Bf:",
    "MPos:",
    "WCO:",
    "ok",
    "error:",
    "ALARM:",
];

fn mutate(rng: &mut Rng, seed: &str) -> String {
    let mut s: Vec<char> = seed.chars().collect();
    // Mostly a few small changes, so that the reader gets deep into the input; a cut-off end only sometimes
    for _ in 0..=rng.below(6) {
        let at = rng.below(s.len() + 1);
        match rng.below(12) {
            0..3 => drop(s.drain(at..(at + rng.below(20)).min(s.len()))),
            3 => s.truncate(at),
            _ => drop(s.splice(at..at, BITS[rng.below(BITS.len())].chars())),
        }
    }
    s.into_iter().collect()
}

#[test]
fn broken_cutting_files_are_read_without_a_crash() {
    let seeds = [include_str!("fixtures/standard-reference.mpg"), include_str!("fixtures/feed-bevel.mpg"), "G21 G90\nG0 X1 Y1\nM3 S1000\nG4 P0.5\nG2 X5 Y5 I2 J2 F1000\nM5\n", ""];
    let mut rng = Rng(0x5157_1700);
    for _ in 0..6000 {
        let seed = seeds[rng.below(seeds.len())];
        let text = mutate(&mut rng, seed);
        let which = rng.below(4);
        let read = std::panic::catch_unwind(|| {
            let mut p = match which {
                0 => essi::parse("t", &text),
                1 => gcode::parse("t", &text, gcode::Dialect::Generic),
                2 => gcode::parse("t", &text, gcode::Dialect::Ajan),
                _ => load("t.mpg", text.as_bytes()),
            };
            p.repair_arcs();
            let _ = (p.stats(), p.bounds());
        });
        assert!(read.is_ok(), "reader {which} crashed on {text:?}");
    }
}

#[test]
fn broken_lines_from_the_board_are_read_without_a_crash() {
    let seeds = [
        "<Idle|MPos:1.000,2.000,0.000|FS:0,0|Bf:35,1023|WCO:0,0,0|Ov:100,100,100|Pn:XYZ|SD:12.5,a.nc>",
        "ok",
        "error:9",
        "ALARM:1",
        "[MSG:x]",
        "$100=80.000",
        "[PIN:GPIO10,STOP]",
        "[STS17:HEAD,NET]",
        "[FILE:/a.nc|SIZE:12]",
    ];
    let mut rng = Rng(0x5157_1701);
    for _ in 0..20_000 {
        let seed = seeds[rng.below(seeds.len())];
        let line = mutate(&mut rng, seed);
        let read = std::panic::catch_unwind(|| {
            let _ = (grbl::parse_line(&line), grbl::parse_status(&line), grbl::pin_job(&line), grbl::pin_at_gnd(&line, &line));
        });
        assert!(read.is_ok(), "crashed on {line:?}");
    }
}

#[test]
fn broken_recordings_and_firmware_files_are_rejected_without_a_crash() {
    let mut rng = Rng(0x5157_1702);
    for _ in 0..5000 {
        let text = mutate(&mut rng, "# sts17\n0 0 0 0 0\n120 1.5 2 0 1\n200 estop\n");
        let mut bytes: Vec<u8> = (0..rng.below(3) * 512).map(|_| rng.below(256).to_le_bytes()[0]).collect();
        // The magic numbers of a UF2 block, so that the reader goes further than the first test
        for block in bytes.chunks_mut(512) {
            for (at, word) in [(0, 0x0A32_4655_u32), (4, 0x9E5D_5157), (508, 0x0AB1_6F30)] {
                if let Some(to) = block.get_mut(at..at + 4) {
                    to.copy_from_slice(&word.to_le_bytes());
                }
            }
        }
        let read = std::panic::catch_unwind(|| {
            let _ = (Recording::parse(&text), uf2::inspect(&bytes), uf2::inspect(text.as_bytes()));
        });
        assert!(read.is_ok(), "crashed on {text:?} / {} bytes", bytes.len());
    }
}

/// A board (or a disturbed cable) that answers with anything, in any order.
struct Noise(Rng);

impl sts_core::controller::Transport for Noise {
    fn write(&mut self, _: &[u8]) -> std::io::Result<()> {
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let rng = &mut self.0;
        let line = match rng.below(8) {
            0..3 => return Ok(0),
            3 => "ok\r\n".to_string(),
            // YMODEM answers and raw bytes
            4 => ["\u{6}", "\u{15}", "\u{18}", "C"][rng.below(4)].to_string(),
            _ => {
                let seeds = [
                    "<Idle|MPos:1,2,0|Bf:35,1023|WCO:0,0,0|SD:50,a.nc>\r\n",
                    "<Run|MPos:1,2,0|Bf:0,0>\r\n",
                    "<Hold:0|MPos:1,2,0>\r\n",
                    "error:9\r\n",
                    "ALARM:1\r\n",
                    "GrblHAL 1.1f ['$' for help]\r\n",
                    "$100=80\r\n",
                    "[FILE:/a.nc|SIZE:12]\r\n",
                    "[STS17:HEAD,NET]\r\n",
                ];
                let seed = seeds[rng.below(seeds.len())];
                mutate(rng, seed)
            }
        };
        let n = line.len().min(buf.len());
        buf[..n].copy_from_slice(&line.as_bytes()[..n]);
        Ok(n)
    }
    fn name(&self) -> String {
        "noise".into()
    }
}

#[test]
fn a_board_that_talks_nonsense_does_not_crash_the_app() {
    for seed in 1..200 {
        let run = std::panic::catch_unwind(|| {
            let mut c = sts_core::Controller::new(Box::new(Noise(Rng(seed))));
            let mut rng = Rng(seed + 1_000_000);
            for step in 0..2000 {
                c.poll(f64::from(step) * 0.02);
                match rng.below(200) {
                    0 => drop(c.cut("t", vec!["G0 X1".into(), "M2".into()], 1.0, rng.below(2) == 0)),
                    1 => c.hold(),
                    2 => c.resume(),
                    3 => c.stop(),
                    4 => c.unlock(),
                    5 => c.jog(1.0, 0.0, 1000.0),
                    6 => c.read_pins(),
                    7 => drop(c.sd_read("/a.nc")),
                    8 => drop(c.sd_run("a.nc")),
                    _ => {}
                }
            }
        });
        assert!(run.is_ok(), "seed {seed} crashed");
    }
}
