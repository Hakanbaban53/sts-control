//! USB cable: finding boards that are plugged in, and the connection.

use crate::t;
use std::io;

#[cfg_attr(target_os = "android", path = "serial/android.rs")]
#[cfg_attr(not(target_os = "android"), path = "serial/desktop.rs")]
mod system;
pub use system::Serial;

/// Device on a serial port. Recognised by its USB identity; its firmware is known only after connecting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PortKind {
    /// Raspberry Pi vendor identity (Pico, Pico 2).
    Pico,
    /// Another USB serial device (converter, Arduino, phone…).
    Usb,
    /// A port on the mainboard, Bluetooth or unknown.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    /// Name to open (COM3, /dev/ttyACM0, /dev/cu.usbmodem101).
    pub path: String,
    pub kind: PortKind,
    /// Name reported by the device itself.
    pub product: Option<String>,
    /// Android asks the user before the app may use the cable.
    pub allowed: bool,
}

impl Port {
    /// The STS17 firmware shows up on USB under its own name (Windows does not pass this name on).
    pub fn is_sts(&self) -> bool {
        self.product.as_deref().is_some_and(|p| p.starts_with("STS"))
    }
    pub fn label(&self) -> &str {
        match self.kind {
            _ if self.is_sts() => t!("Plasma board"),
            PortKind::Pico => "Raspberry Pi Pico",
            PortKind::Usb => t!("Other USB device"),
            PortKind::Other => t!("Serial port"),
        }
    }
}

/// USB vendor number of Raspberry Pi.
const VID_RASPBERRY: u16 = 0x2E8A;

/// Ports that are plugged in, Picos first. Empty `ttyS` ports of the mainboard and macOS's duplicate (`tty.`) names are skipped.
pub fn ports() -> Vec<Port> {
    sort_ports(system::list())
}

fn sort_ports(list: impl IntoIterator<Item = Port>) -> Vec<Port> {
    let mut v: Vec<Port> = list.into_iter().filter(|p| !p.path.starts_with("/dev/tty.") && !(p.kind == PortKind::Other && p.path.starts_with("/dev/ttyS"))).collect();
    v.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.path.cmp(&b.path)));
    v
}

/// Says what happened and what to do when a port cannot be opened.
pub fn open_error(path: &str, e: &io::Error) -> String {
    let text = e.to_string().to_lowercase();
    if e.kind() == io::ErrorKind::PermissionDenied && cfg!(target_os = "android") {
        return t!("Allow the app to use the USB cable. It connects by itself after that.").into();
    }
    if e.kind() == io::ErrorKind::PermissionDenied && cfg!(target_os = "linux") {
        // The serial port group depends on the distribution (Debian/Ubuntu: dialout, Arch: uucp)
        let group = if std::path::Path::new("/etc/arch-release").exists() { "uucp" } else { "dialout" };
        return t!("No permission for {}. Run this in a terminal, then log out and in again: sudo usermod -aG {} $USER", path, group);
    }
    if e.kind() == io::ErrorKind::PermissionDenied || text.contains("busy") || text.contains("access is denied") {
        return t!("{} is open in another program. Close that program and try again.", path);
    }
    if e.kind() == io::ErrorKind::NotFound || text.contains("no such") {
        return t!("{} not found. The cable may be unplugged, plug it in and search again.", path);
    }
    t!("{} could not be opened: {}", path, e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(path: &str, kind: PortKind) -> Port {
        Port { path: path.into(), kind, product: None, allowed: true }
    }

    #[test]
    fn pico_comes_first_and_noise_is_hidden() {
        let v = sort_ports([
            port("/dev/ttyS0", PortKind::Other),
            port("/dev/ttyUSB0", PortKind::Usb),
            port("/dev/tty.usbmodem1", PortKind::Pico),
            port("/dev/ttyACM1", PortKind::Pico),
            port("/dev/ttyACM0", PortKind::Pico),
        ]);
        let names: Vec<_> = v.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(names, ["/dev/ttyACM0", "/dev/ttyACM1", "/dev/ttyUSB0"]);
    }

    #[test]
    fn open_errors_say_what_to_do() {
        let e = open_error("COM3", &io::Error::new(io::ErrorKind::NotFound, "x"));
        assert!(e.contains("cable"), "{e}");
        let e = open_error("/dev/ttyACM0", &io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(e.contains(if cfg!(target_os = "linux") { "usermod" } else { "in another program" }), "{e}");
        let e = open_error("/dev/ttyACM0", &io::Error::other("Device or resource busy"));
        assert!(e.contains("in another program"), "{e}");
    }
}
