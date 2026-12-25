//! What only a connection through the network card has: turns in control, pairing, Wi-Fi and updating.

use super::Controller;
use crate::{Device, DeviceId, Net, Refusal, Role, Take, Update, t};

impl Controller {
    /// Whether this device controls the machine (always yes over USB).
    pub fn in_control(&self) -> bool {
        matches!(self.transport.role(), None | Some(Role::Mine))
    }

    /// Who is in control when connected through the network card.
    pub fn role(&self) -> Option<&Role> {
        self.transport.role()
    }

    pub fn take_control(&mut self, how: Take) {
        if let Err(e) = self.transport.take_control(how) {
            self.lost(&e);
        }
    }

    pub fn release_control(&mut self) {
        if let Err(e) = self.transport.release_control() {
            self.lost(&e);
        }
    }

    pub fn refusal(&mut self) -> Option<Refusal> {
        self.transport.refusal()
    }

    pub fn paired(&mut self) -> Option<Device> {
        self.transport.paired()
    }

    pub fn devices(&self) -> &[(DeviceId, String)] {
        self.transport.devices()
    }

    pub fn net(&self) -> Option<&Net> {
        self.transport.net()
    }

    pub fn set_wifi(&mut self, ssid: String, pass: String) {
        let _ = self.transport.set_wifi(ssid, pass);
    }

    pub fn update(&self) -> Option<&Update> {
        self.transport.update()
    }

    pub fn send_package(&mut self, package: Vec<u8>) {
        self.transport.send_package(package);
    }

    pub fn install(&mut self) {
        let _ = self.transport.install();
    }

    pub fn forget_device(&mut self, d: DeviceId) {
        let _ = self.transport.forget(d); // a broken connection is reported by reading
    }

    pub(super) fn control_changed(&mut self) {
        self.drop_queues();
        if self.had_control {
            self.probed = false; // the previous device may have changed settings: read them again
            self.last_status_req = f64::NEG_INFINITY;
            self.note(t!("This device has control"));
        } else {
            self.abort_job(t!("Another device took control").into());
            self.abort_upload(t!("Another device has control"));
            self.note(t!("This device no longer has control, watching only"));
        }
    }
}
