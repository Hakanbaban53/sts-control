//! The way to the board: a serial port, the network or the virtual machine.

use crate::{Device, DeviceId, Net, Refusal, Role, Take, Update};
use std::io;

/// Serial port, network or virtual machine.
pub trait Transport {
    fn write(&mut self, data: &[u8]) -> io::Result<()>;
    /// Reads without waiting; returns 0 if there is no data.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    /// Used by the virtual machine to advance its time.
    fn tick(&mut self, _now: f64) {}
    fn name(&self) -> String;
    /// For how many seconds the network card in between has been silent; `None` = there is no network card in between.
    fn net_silent(&self) -> Option<f64> {
        None
    }

    // Turn in control: only through a network card. Over USB this device is always in control.
    /// Role of this device; `None` = no turns.
    fn role(&self) -> Option<&Role> {
        None
    }
    fn take_control(&mut self, _how: Take) -> io::Result<()> {
        Ok(())
    }
    fn release_control(&mut self) -> io::Result<()> {
        Ok(())
    }
    /// Refusal of the last request (cleared when read).
    fn refusal(&mut self) -> Option<Refusal> {
        None
    }
    /// Stops the machine whoever is in control. `None` = this connection has no separate way for it.
    fn stop(&mut self) -> Option<io::Result<()>> {
        None
    }
    /// A machine newly paired on this connection; must be saved (cleared when read).
    fn paired(&mut self) -> Option<Device> {
        None
    }
    /// Devices paired with the machine.
    fn devices(&self) -> &[(DeviceId, String)] {
        &[]
    }
    fn forget(&mut self, _device: DeviceId) -> io::Result<()> {
        Ok(())
    }
    /// State of the network card on the network. `None`: we are not connected over the network.
    fn net(&self) -> Option<&Net> {
        None
    }
    /// Wi-Fi the network card should join; an empty name clears the setting.
    fn set_wifi(&mut self, _ssid: String, _pass: String) -> io::Result<()> {
        Ok(())
    }
    /// State of the update on the network card. `None`: there is no network card.
    fn update(&self) -> Option<&Update> {
        None
    }
    /// Starts sending the package; progress shows in [`Transport::update`].
    fn send_package(&mut self, _package: Vec<u8>) {}
    fn install(&mut self) -> io::Result<()> {
        Ok(())
    }
    /// A file transfer started/ended: the network card does not put bytes of its own in between.
    fn raw_mode(&mut self, _on: bool) -> io::Result<()> {
        Ok(())
    }
}

/// If the buffer is full waits a little and tries again, for at most a second. No `flush`: if the board hangs it would lock up the interface (and STOP).
pub(crate) fn write_all(w: &mut impl io::Write, mut data: &[u8]) -> io::Result<()> {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(1);
    while !data.is_empty() {
        match w.write(data) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

impl Default for Box<dyn Transport> {
    fn default() -> Self {
        Box::new(Closed)
    }
}

/// A connection that was let go.
pub(super) struct Closed;

impl Transport for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::NotConnected.into())
    }
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
    fn name(&self) -> String {
        String::new()
    }
}
