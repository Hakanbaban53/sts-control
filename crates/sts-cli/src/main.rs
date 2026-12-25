//! sts: Steel's Plazma ST-S commands for files, update packages and the network card's twin. Without a command it prints the help.
//!
//!   sts info part.mpg                   summary of the file
//!   sts convert part.mpg -o part.nc     grblHAL G-code
//!   sts ports                           serial ports that are plugged in
//!   sts plate 100,50 900,92             angle of a tilted plate (2 points or 4 corners)
//!   sts convert part.mpg --point 100,50 --point 900,92   turns the path to match a tilted plate
//!   sts net-card --demo --web DIR       the browser interface on this computer
//!
//! Help and output are in the language of the screen (`--lang`). The commands also answer to their old Turkish names (`sts bilgi`).

mod devices;
mod package;

use clap::{Parser, Subcommand};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use sts_core::estimate::{Limits, estimate, human};
use sts_core::help::Help;
use sts_core::host::Host;
use sts_core::job::{self, Approach, Level, MachineInfo, Plate};
use sts_core::sts_package::Keys;
use sts_core::{ExportOptions, Lang, MarkMode, P, Program, export, t};

fn parse_lang(s: &str) -> Result<Lang, String> {
    Lang::from_code(s).ok_or_else(|| t!("write tr, en or de").into())
}

/// Takes `--lang` out of the line: the help texts are written in that language too, so it must be known before clap. A wrong code is reported by clap.
fn take_lang(args: &mut Vec<std::ffi::OsString>) -> Option<Lang> {
    let i = args.iter().position(|a| a.to_str().is_some_and(|a| a.split('=').next() == Some("--lang")))?;
    let (n, code) = match args[i].to_str()?.split_once('=') {
        Some((_, c)) => (1, c.to_string()),
        None => (2, args.get(i + 1)?.to_str()?.to_string()),
    };
    let l = Lang::from_code(&code)?;
    args.drain(i..i + n);
    Some(l)
}

#[derive(Parser)]
#[command(name = "sts", version, about = t!("Steel's Plazma ST-S: commands for cutting files, update packages and the network card"), arg_required_else_help = true)]
struct Cli {
    #[arg(long, global = true, value_parser = parse_lang, help = t!("Language: tr, en, de; the system language if omitted"))]
    lang: Option<Lang>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(clap::Args, Clone)]
struct Opts {
    #[arg(long, default_value_t = 0.5, value_parser = positive, help = t!("Pierce delay, seconds"))]
    pierce: f64,
    #[arg(long, default_value_t = 1000.0, value_parser = positive, help = t!("Cutting speed if the file gives none, mm/min"))]
    feed: f64,
    #[arg(long, help = t!("Cut marking paths with the torch too (skipped if omitted)"))]
    mark: bool,
    #[arg(long = "point", value_parser = parse_point, allow_hyphen_values = true,
          help = t!("Corner \"x,y\" of a tilted plate; give at least two: lower left, lower right, optionally upper right and upper left. The path is rotated by this angle"))]
    points: Vec<P>,
    #[arg(long, help = Help::DryRun.text())]
    dry: bool,
    #[arg(long, value_parser = positive, help = t!("Resume the cut from this distance (mm along the cutting path)"))]
    resume: Option<f64>,
    #[arg(long, help = t!("Return to X0 Y0 when done"))]
    home: bool,
}

/// Zero or a larger number.
fn positive(s: &str) -> Result<f64, String> {
    s.trim().parse().ok().filter(|v: &f64| v.is_finite() && *v >= 0.0).ok_or_else(|| t!("give a number that is not below zero").into())
}

fn parse_point(s: &str) -> Result<P, String> {
    let (x, y) = s.split_once([',', ';']).ok_or(t!("write the point as \"x,y\""))?;
    let f = |v: &str| v.trim().parse::<f64>().map_err(|_| t!("not a number: {}", v));
    Ok(P::new(f(x)?, f(y)?))
}

impl Opts {
    fn plate(&self) -> Result<Option<Plate>, String> {
        if self.points.is_empty() { Ok(None) } else { Plate::from_points(&self.points).map(Some) }
    }

    /// The program with plate alignment and resume applied.
    fn prepare(&self, p: Program) -> Result<Program, String> {
        let mut p = match self.plate()? {
            Some(pl) => p.transformed(&pl.transform()),
            None => p,
        };
        if let Some(d) = self.resume {
            p = job::resume(&p, d, Approach::AlongPath, self.mark).ok_or_else(|| t!("{} mm is at or past the end of the cut", d))?;
        }
        Ok(p)
    }

    fn export(&self) -> ExportOptions {
        ExportOptions { pierce_s: self.pierce, default_feed: self.feed, mark: if self.mark { MarkMode::Cut } else { MarkMode::Skip }, return_home: self.home, dry_run: self.dry }
    }
}

#[derive(Subcommand)]
enum Cmd {
    #[command(alias = "bilgi", about = t!("File format, size, cut length, number of pierces and estimated time"))]
    Info {
        file: PathBuf,
        #[command(flatten)]
        opts: Opts,
    },
    #[command(alias = "donustur", about = t!("Writes the G-code to send to grblHAL (to the screen if no output is given)"))]
    Convert {
        file: PathBuf,
        #[arg(short, long, help = t!("File to write"))]
        output: Option<PathBuf>,
        #[command(flatten)]
        opts: Opts,
    },
    #[command(alias = "plaka", about = t!("Works out the angle and size of a tilted plate from points taken with the torch"))]
    Plate {
        #[arg(value_parser = parse_point, num_args = 2..=4, required = true, allow_hyphen_values = true, help = t!("\"x,y\" points: lower left, lower right, optionally upper right and upper left"))]
        points: Vec<P>,
    },
    #[command(alias = "portlar", about = t!("Lists the connected serial ports"))]
    Ports,
    #[command(alias = "ag-karti", about = t!("The network card on this computer: connects to the board over USB and shares it over the network (for testing)"))]
    NetCard {
        #[arg(short, long, conflicts_with_all = ["demo", "tcp"], help = t!("Serial port (e.g. /dev/ttyACM0, COM3); the connected Pico if omitted"))]
        port: Option<String>,
        #[arg(long, help = t!("Virtual machine instead of a board"))]
        demo: bool,
        #[arg(long, conflicts_with = "demo", help = t!("Plain TCP instead of a serial port (e.g. 127.0.0.1:2323)"))]
        tcp: Option<String>,
        #[arg(long, default_value = "127.0.0.1:7717", help = t!("Address to listen on. Use 0.0.0.0:7717 for other devices on the network"))]
        listen: String,
        #[arg(long, help = t!("Folder of the browser interface to serve (packaging/web/dist)"))]
        web: Option<PathBuf>,
        #[arg(long, help = t!("Keys that check the update signature; the built-in ones if omitted"))]
        keys: Option<PathBuf>,
    },
    #[command(alias = "paket", about = t!("Build, sign and inspect an update package"))]
    Package {
        #[command(subcommand)]
        work: package::Work,
    },
}

fn read(path: &Path) -> Result<Program, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(sts_core::load(&name, &bytes))
}

fn line(label: &str, value: impl std::fmt::Display) -> String {
    format!("{label:<12}: {value}")
}

fn row(label: &str, value: impl std::fmt::Display) {
    println!("{}", line(label, value));
}

/// Checks the file and prints what was found. Scripts should learn about a file that cannot be cut from the exit code.
fn check(p: &Program, opts: &Opts, print: fn(String)) -> Result<(), String> {
    let issues = job::check(p, opts.plate()?.as_ref(), &opts.export(), &MachineInfo::default());
    for w in &p.warnings {
        print(line(t!("Warning"), w));
    }
    for i in &issues {
        let tag = match i.level {
            Level::Error => t!("ERROR"),
            Level::Warn => t!("Caution"),
            Level::Info => t!("Note"),
        };
        print(line(tag, &i.text));
    }
    if issues.iter().any(|i| i.level == Level::Error) {
        std::process::exit(1);
    }
    Ok(())
}

fn main() {
    let mut args: Vec<_> = std::env::args_os().collect();
    sts_core::lang::set(take_lang(&mut args).unwrap_or_else(Lang::system));
    let cli = Cli::parse_from(args);
    let result = match cli.cmd {
        Cmd::Info { file, opts } => read(&file).and_then(|p| {
            print_info(&p, &opts.export());
            check(&p, &opts, |l| println!("{l}"))
        }),
        Cmd::Plate { points } => Plate::from_points(&points).map(|pl| {
            row(t!("Angle"), format!("{:.3}°", pl.angle_deg));
            row(t!("Corner"), format!("X {:.2}  Y {:.2}", pl.origin.x, pl.origin.y));
            if let Some(s) = pl.size {
                row(t!("Plate"), format!("{:.1} x {:.1} mm", s.x, s.y));
            }
            if let Some(d) = pl.diagonal_diff {
                row(t!("Diagonal gap"), format!("{d:.1} mm{}", if d > 3.0 { t!(" (too much: take the corners again)") } else { "" }));
            }
        }),
        Cmd::Convert { file, output, opts } => read(&file).and_then(|p| {
            // The G-code may go to the screen: what was found goes beside it
            check(&p, &opts, |l| eprintln!("{l}"))?;
            let p = opts.prepare(p)?;
            let text = export::to_grbl(&p, &opts.export()).join("\n") + "\n";
            match output {
                Some(o) => std::fs::write(&o, text).map_err(|e| format!("{}: {e}", o.display())),
                None => {
                    print!("{text}");
                    Ok(())
                }
            }
        }),
        Cmd::Ports => {
            let ports = sts_core::serial::ports();
            if ports.is_empty() {
                println!("{}", t!("No serial port found. Is the Pico plugged in? On Linux the user must be in the dialout/uucp group."));
            }
            for p in ports {
                println!("{}  {}", p.path, p.label());
            }
            Ok(())
        }
        Cmd::NetCard { port, demo, tcp, listen, web, keys } => net_card(port, demo, tcp, &listen, web, keys),
        Cmd::Package { work } => package::run(work),
    };
    if let Err(e) = result {
        eprintln!("{}: {e}", t!("error"));
        std::process::exit(1);
    }
}

/// The given port, or the first Pico that is plugged in.
fn open_board(port: Option<String>) -> Result<Box<dyn sts_core::controller::Transport + Send>, String> {
    use sts_core::serial::{PortKind, Serial, open_error, ports};
    let pico = || ports().into_iter().find(|p| p.kind == PortKind::Pico).map(|p| p.path);
    let port = port.or_else(pico).ok_or(t!("No board found on USB; give --port or try --demo"))?;
    Ok(Box::new(Serial::open(&port).map_err(|e| open_error(&port, &e))?))
}

fn net_card(port: Option<String>, demo: bool, tcp: Option<String>, listen: &str, web: Option<PathBuf>, keys: Option<PathBuf>) -> Result<(), String> {
    let keys = keys.map(|k| std::fs::read_to_string(&k).map(|t| Keys::parse(&t)).map_err(|e| format!("{}: {e}", k.display()))).transpose()?;
    let board: Box<dyn sts_core::controller::Transport + Send> = match tcp {
        None if demo => {
            let mut d = sts_core::demo::Demo::new();
            if let Some(k) = &keys {
                d.slots.keys = k.clone();
            }
            Box::new(d)
        }
        Some(a) => Box::new(sts_core::tcp::Tcp::connect(&a).map_err(|e| format!("{a}: {e}"))?),
        None => open_board(port)?,
    };
    row(t!("Board"), board.name());
    let store = sts_core::data_dir().map(|d| d.join("net-card.bin"));
    let mut host = Host::bind(listen, board, store).map_err(|e| format!("{listen}: {e}"))?;
    if let Some(d) = web {
        host.serve(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    if let Some(k) = keys {
        host.trust(k);
    }
    let addr = host.addr().map_err(|e| e.to_string())?;
    let shown = if addr.ip().is_unspecified() { SocketAddr::new(lan_ip().unwrap_or(addr.ip()), addr.port()) } else { addr };
    row(t!("Listening"), t!("{}  (in the app: Connect > Network > {})", addr, shown));
    println!("{}", qr(&format!("http://{shown}/{}{}", sts_core::Secret::LINK, host.secret().text().replace('-', ""))));
    row(t!("Code"), host.secret().text());
    println!("{}", t!("Press Enter to pair a new device (in place of the pair button on the machine)."));
    println!("{}", t!("list: paired devices, remove 2: removes the second one."));
    let (tx, typed) = std::sync::mpsc::channel();
    std::thread::spawn(move || std::io::stdin().lines().map_while(Result::ok).try_for_each(|l| tx.send(l)));
    let mut desk = devices::Devices::default();
    let start = std::time::Instant::now();
    let mut last = String::new();
    loop {
        let now = start.elapsed().as_secs_f64();
        if let Ok(line) = typed.try_recv() {
            match line.trim() {
                "" => host.open_pairing(now),
                line => println!("{}", desk.command(line, &mut host)),
            }
        }
        host.step(now).map_err(|e| t!("lost the connection to the board: {}", e))?;
        let (owner, n) = host.who();
        let open = if host.pairing_left(now).is_some() { t!(", pairing open (2 minutes)") } else { "" };
        let line = t!("devices connected: {}, control: {}{}", n, owner.unwrap_or(t!("free")), open);
        if line != last {
            println!("{line}");
            last = line;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}

/// Address of this computer on the local network. No packet is sent, it only asks which way one would leave.
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip())
}

/// QR in the terminal: each character is two squares, one above the other.
fn qr(text: &str) -> String {
    let q = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).expect("the short link fits the QR");
    let n = q.size() + 2;
    let mut s = String::new();
    for y in (-2..n).step_by(2) {
        for x in -2..n {
            s.push(match (q.get_module(x, y), q.get_module(x, y + 1)) {
                (false, false) => '█',
                (false, true) => '▀',
                (true, false) => '▄',
                (true, true) => ' ',
            });
        }
        s.push('\n');
    }
    s
}

fn print_info(p: &Program, opt: &ExportOptions) {
    let st = p.stats();
    let est = estimate(p, opt, &Limits::default());
    row(t!("File"), &p.name);
    row(t!("Format"), p.format);
    if let Some(s) = &p.sheet {
        let mut v = vec![format!("{} x {} mm", s.width, s.height)];
        v.extend(s.material.clone());
        v.extend(s.repeat.filter(|&n| n > 1).map(|n| t!("{} sheets", n)));
        row(t!("Sheet"), v.join(", "));
    }
    if let Some(b) = p.bounds() {
        row(t!("Cutting area"), format!("{:.1} x {:.1} mm  (X {:.1}..{:.1}, Y {:.1}..{:.1})", b.width(), b.height(), b.min.x, b.max.x, b.min.y, b.max.y));
    }
    row(t!("Cut"), t!("{:.0} mm, pierces: {}", st.cut_mm, st.pierces));
    row(t!("Rapid path"), format!("{:.0} mm", st.rapid_mm));
    if st.mark_mm > 0.0 {
        let what = if opt.mark == MarkMode::Skip { t!("will be skipped") } else { t!("will be cut") };
        row(t!("Marking"), format!("{:.0} mm ({what})", st.mark_mm));
    }
    row(t!("Time"), t!("~{} (cut {}, rapid {}, pierce {})", human(est.total_s), human(est.cut_s), human(est.rapid_s), human(est.pierce_s)));
}
