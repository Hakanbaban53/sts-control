//! Serial ports of Windows, Linux and macOS.

use super::{Port, PortKind, VID_RASPBERRY};
use crate::controller::{Transport, write_all};
use std::io::{self, Read};
use std::time::Duration;

/// Everything the system calls a serial port.
pub fn list() -> Vec<Port> {
    let list = serialport::available_ports().unwrap_or_default();
    list.into_iter()
        .map(|p| {
            let (kind, product) = match p.port_type {
                serialport::SerialPortType::UsbPort(u) => (if u.vid == VID_RASPBERRY { PortKind::Pico } else { PortKind::Usb }, u.product),
                _ => (PortKind::Other, None),
            };
            Port { path: p.port_name, kind, product, allowed: true }
        })
        .collect()
}

pub struct Serial {
    port: Box<dyn serialport::SerialPort>,
    name: String,
}

impl Serial {
    pub fn open(path: &str) -> io::Result<Self> {
        let mut port = serialport::new(path, 115_200).timeout(Duration::from_millis(1)).open()?;
        // Pico USB serial: sends no data until DTR is on.
        let _ = port.write_data_terminal_ready(true);
        Ok(Self { port, name: path.into() })
    }
}

impl Transport for Serial {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        write_all(&mut self.port, data)
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.port.bytes_to_read()? {
            0 => Ok(0),
            n => {
                let take = buf.len().min(n as usize);
                self.port.read(&mut buf[..take])
            }
        }
    }
    fn name(&self) -> String {
        self.name.clone()
    }
}
