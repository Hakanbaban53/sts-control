//! Virtual Pico (RP2040): there is no two-slot memory, an update is refused with "SLOT".

use sts_head::update::{PAGE, Slots};

pub struct Bank;

impl Bank {
    pub fn new() -> (Self, bool) {
        (Self, false)
    }
    pub fn will_restart(&self) -> bool {
        false
    }
    pub fn restart_now(&self) {}
}

impl Slots for Bank {
    fn size(&self) -> u32 {
        0
    }
    fn write(&mut self, _: u32, _: &[u8; PAGE]) {}
    fn read(&self, _: u32, _: &mut [u8; PAGE]) {}
    fn start(&mut self, _: &str) {}
    fn keep(&mut self) -> bool {
        true
    }
    fn restart(&mut self) {}
}
