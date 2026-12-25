//! Plain TCP connection (sim/pico/bridge.mjs, default port 23). The network card speaks its own messages on top of it:
//! [`crate::remote::Remote`].

use crate::controller::{Transport, write_all};
use crate::t;
use std::io::{self, Read};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Address the virtual bench listens on.
pub const BENCH: &str = "127.0.0.1:7716";

pub struct Tcp {
    stream: TcpStream,
    name: String,
}

impl Tcp {
    /// `addr`: "192.168.5.1" or "192.168.5.1:23" or "sts17.local".
    pub fn connect(addr: &str) -> io::Result<Self> {
        Self::open(addr, 23)
    }

    /// If the address has no port `port` is used.
    pub fn open(addr: &str, port: u16) -> io::Result<Self> {
        let addr = addr.trim();
        let full = if addr.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) { addr.to_string() } else { format!("{addr}:{port}") };
        let sock = full.to_socket_addrs().ok().and_then(|mut a| a.next()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, t!("address could not be resolved")))?;
        let stream = TcpStream::connect_timeout(&sock, Duration::from_secs(3))?;
        stream.set_nodelay(true)?;
        stream.set_nonblocking(true)?;
        Ok(Self { stream, name: t!("Network {}", full) })
    }

    /// A connection already made (the virtual bench's own wires).
    pub fn from_stream(stream: TcpStream, name: &str) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self { stream, name: name.into() })
    }

    /// Whether a virtual bench is open. Not checked by connecting: the bench has a single cable and the current connection would drop.
    pub fn bench_open() -> bool {
        matches!(TcpListener::bind(BENCH), Err(e) if e.kind() == io::ErrorKind::AddrInUse)
    }

    /// Virtual bench bundled with the app (`cargo sts package --bench`): the program and the firmware it runs are next to us.
    pub fn bundled_bench() -> Option<PathBuf> {
        let here = std::env::current_exe().ok()?;
        let find = |name: &str| Some(here.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX))).filter(|p| p.exists());
        find("sts17-native").and(find("sts-bench"))
    }

    /// Opens the bundled bench in a separate window.
    pub fn launch_bench() -> io::Result<()> {
        let exe = Self::bundled_bench().ok_or(io::ErrorKind::NotFound)?;
        let mut c = Command::new(exe);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW: no black window
        c.spawn().map(drop)
    }

    /// The virtual bench open on this computer (`sts-bench`). Counts as its USB cable: no network card in between.
    pub fn bench() -> io::Result<Self> {
        let mut t = Self::connect(BENCH)?;
        t.name = t!("Virtual bench").into();
        Ok(t)
    }
}

/// Why the machine could not be reached, and what to look at.
pub fn open_error(addr: &str, e: &io::Error) -> String {
    use io::ErrorKind as E;
    match e.kind() {
        E::NotFound | E::TimedOut | E::HostUnreachable | E::NetworkUnreachable | E::ConnectionRefused => {
            t!("No machine at {}. Check that it is switched on, the address is right and this device is on the same network.", addr)
        }
        _ => t!("Could not connect to {}: {}", addr, e),
    }
}

impl Transport for Tcp {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        write_all(&mut self.stream, data)
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.stream.read(buf) {
            Ok(0) => Err(io::Error::new(io::ErrorKind::ConnectionAborted, t!("connection closed"))),
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(e),
        }
    }
    fn name(&self) -> String {
        self.name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Controller;
    use std::io::Write;
    use std::time::Instant;

    #[test]
    fn talks_to_a_telnet_grbl() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let srv = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.write_all(b"GrblHAL 1.1f ['$' or '$HELP' for help]\r\n").unwrap();
            let mut got = Vec::new();
            let mut b = [0u8; 256];
            s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
            let end = Instant::now() + Duration::from_secs(2);
            while Instant::now() < end {
                if let Ok(n) = s.read(&mut b) {
                    got.extend_from_slice(&b[..n]);
                    if got.contains(&b'?') {
                        s.write_all(b"<Idle|MPos:1.000,2.000,0.000|Bf:100,1023|F:0>\r\n").unwrap();
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        });
        let mut c = Controller::new(Box::new(Tcp::connect(&addr).unwrap()));
        let t0 = Instant::now();
        while c.status.is_none() && t0.elapsed() < Duration::from_secs(3) {
            c.poll(t0.elapsed().as_secs_f64());
            std::thread::sleep(Duration::from_millis(10));
        }
        let s = c.status.as_ref().expect("no status came");
        assert_eq!(s.mpos[0], 1.0);
        assert!(c.transport_name().starts_with("Network 127.0.0.1:"));
        srv.join().unwrap();
        // The server closed: a connection error should show
        for _ in 0..50 {
            c.poll(t0.elapsed().as_secs_f64());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(c.link_error.is_some());
    }
}
