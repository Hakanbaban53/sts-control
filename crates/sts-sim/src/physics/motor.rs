//! The real firmware: starts the program built by `sim/native/build.sh` and holds its serial line and wires.

use crate::head::{HeadCard, Wires};
use crate::world::Sample;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Motor {
    process: Child,
    pub serial: TcpStream,
    cable: TcpStream,
    /// Line to the network card; taken once if it was started with the network card fitted.
    pub net: Option<TcpStream>,
    partial: Vec<u8>,
    /// Last state of the wires from the head card.
    wires: Option<Wires>,
}

/// What comes from the wires.
pub enum Incoming<'a> {
    Sample(Sample),
    /// A serial line from the main board to the head card.
    HeadCard(&'a str),
}

/// Reads without waiting. `Ok(0)`: nothing for now; an error if the other side has closed.
pub fn read_from(s: &mut TcpStream, buffer: &mut [u8]) -> io::Result<usize> {
    match s.read(buffer) {
        Ok(0) => Err(io::ErrorKind::ConnectionAborted.into()),
        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(0),
        r => r,
    }
}

impl Motor {
    /// `estop`: whether the emergency stop is pressed (read at start-up). `nvram`: the board's permanent memory (`$` settings). `sd`: folder that stands in for the SD card; without it no card is in. `net`: starts with the network card fitted and the USB cable unplugged.
    pub fn start_process(exe: &Path, nvram: &Path, sd: Option<&Path>, estop: bool, net: bool) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let mut k = Command::new(exe);
        k.args(["-n", "-e"]).arg(nvram).env("STS_BENCH", port.to_string()).env("STS_ESTOP", (estop as u8).to_string());
        if let Some(d) = sd {
            k.env("STS_SD", d);
        }
        if net {
            k.env("STS_NET", "1");
        }
        k.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut process = k.spawn().map_err(|e| format!("The firmware could not be started ({}): {e}. Run sim/native/build.sh first.", exe.display()))?;
        let accept_links = || -> io::Result<[Option<TcpStream>; 3]> {
            listener.set_nonblocking(true)?;
            let (mut line, last) = ([None, None, None], Instant::now() + Duration::from_secs(5));
            while line[..if net { 3 } else { 2 }].iter().any(Option::is_none) {
                match listener.accept() {
                    Ok((mut s, _)) => {
                        s.set_nonblocking(false)?;
                        s.set_read_timeout(Some(Duration::from_secs(2)))?;
                        let mut b = [0];
                        s.read_exact(&mut b)?;
                        s.set_nodelay(true)?;
                        s.set_nonblocking(true)?;
                        line[match b[0] {
                            b'U' => 0,
                            b'K' => 1,
                            _ => 2,
                        }] = Some(s);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < last => std::thread::sleep(Duration::from_millis(5)),
                    Err(e) => return Err(e),
                }
            }
            Ok(line)
        };
        match accept_links() {
            Ok([Some(serial), Some(cable), net]) => Ok(Self { process, serial, cable, net, partial: Vec::new(), wires: None }),
            r => {
                let _ = process.kill();
                let _ = process.wait();
                Err(format!("The firmware opened but did not connect: {}", r.err().map_or_else(String::new, |e| e.to_string())))
            }
        }
    }

    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// Inputs of the firmware: estop, hold, start, xlim, ylim, ready, healthy (`true` = pin high), usb (`true` = plugged in).
    pub fn pin(&mut self, name: &str, high: bool) {
        self.cmd(&format!("i {name} {}\n", high as u8));
    }

    /// 1 = real time, 0 = as fast as possible.
    pub fn speed(&mut self, factor: f32) {
        self.cmd(&format!("h {factor}\n"));
    }

    /// Wires and lines of the head card; it has run up to `us`.
    pub fn head(&mut self, k: &mut HeadCard) {
        if self.wires != Some(k.wires) {
            self.wires = Some(k.wires);
            self.pin("ready", k.wires.ready);
            self.pin("healthy", k.wires.healthy);
        }
        while let Some(s) = k.line() {
            self.cmd(&format!("k {s}"));
        }
        self.cmd(&format!("t {}\n", k.us));
    }

    fn cmd(&mut self, s: &str) {
        let _ = self.cable.write_all(s.as_bytes()); // if the process has died, the next read says so
    }

    /// Samples from the wires. Error: the firmware has closed.
    pub fn read_from(&mut self, mut on_event: impl FnMut(Incoming)) -> io::Result<bool> {
        let mut b = [0u8; 16384];
        let n = read_from(&mut self.cable, &mut b)?;
        self.partial.extend_from_slice(&b[..n]);
        let last = self.partial.iter().rposition(|&c| c == b'\n').map_or(0, |i| i + 1);
        for l in String::from_utf8_lossy(&self.partial[..last]).lines() {
            if let Some(s) = l.strip_prefix("k ") {
                on_event(Incoming::HeadCard(s));
            } else if let Some(o) = parse_line(l) {
                on_event(Incoming::Sample(o));
            }
        }
        self.partial.drain(..last);
        Ok(n > 0)
    }
}

impl Drop for Motor {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn parse_line(l: &str) -> Option<Sample> {
    let mut k = l.strip_prefix("s ")?.split(' ');
    let us = k.next()?.parse().ok()?;
    let mut n = || k.next()?.parse::<i64>().ok();
    Some(Sample { us, x: n()?, x2: n()?, y: n()?, z: n()?, torch: n()? != 0 })
}

/// Where the built firmware is: `STS_FIRMWARE`, then next to the program, then inside the repository.
pub fn find_firmware() -> PathBuf {
    let name = if cfg!(target_os = "android") { "libsts17-native.so".into() } else { format!("sts17-native{}", std::env::consts::EXE_SUFFIX) };
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim/native/out").join(&name);
    std::env::var_os("STS_FIRMWARE").map(PathBuf::from).or(beside().map(|d| d.join(&name)).filter(|p| p.exists())).unwrap_or(repo)
}

/// Folder of the program. An Android app is a library loaded by the system, and only programs in its folder may be started.
fn beside() -> Option<PathBuf> {
    if !cfg!(target_os = "android") {
        return Some(std::env::current_exe().ok()?.parent()?.into());
    }
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    let us = maps.lines().filter_map(|l| l.split_whitespace().last()).find(|p| p.ends_with("/libsts_android.so"))?;
    Some(Path::new(us).parent()?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_line() {
        assert_eq!(parse_line("s 1500 -3 -3 7 0 1"), Some(Sample { us: 1500, x: -3, x2: -3, y: 7, z: 0, torch: true }));
        assert_eq!(parse_line("s 1500 -3"), None);
    }
}
