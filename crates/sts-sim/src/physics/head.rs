//! Head card: the very logic of the real card (`sts-head`); its wires and mechanics are here.

use std::collections::VecDeque;
use sts_head::link::{LINE_MS, Line, Msg, Reader};
use sts_head::update::{PAGE, SECTOR, Slots, Updater};
use sts_head::{Fault, Head, Inputs, TICK_US};

/// Wires that go to the main board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wires {
    pub ready: bool,
    pub healthy: bool,
}

/// Two-slot memory of the card (real card: firmware/head-card/src/slot.rs).
struct Slot {
    memory: Vec<u8>,
    version: String,
    /// The one to go back to while the new version waits for confirmation.
    old: Option<String>,
    restart: bool,
}

impl Slots for Slot {
    fn size(&self) -> u32 {
        self.memory.len() as u32
    }
    fn write(&mut self, at: u32, page: &[u8; PAGE]) {
        let i = at as usize;
        if at.is_multiple_of(SECTOR) {
            self.memory[i..i + SECTOR as usize].fill(0xFF);
        }
        self.memory[i..i + PAGE].copy_from_slice(page);
    }
    fn read(&self, at: u32, page: &mut [u8; PAGE]) {
        page.copy_from_slice(&self.memory[at as usize..at as usize + PAGE]);
    }
    fn start(&mut self, version: &str) {
        self.old = Some(std::mem::replace(&mut self.version, version.into()));
        self.restart = true;
    }
    fn keep(&mut self) -> bool {
        self.old = None;
        true
    }
    fn restart(&mut self) {
        self.version = self.old.take().unwrap_or_default();
        self.restart = true;
    }
}

pub struct HeadCard {
    h: Head,
    slot: Slot,
    updater: Updater,
    /// Answers to the update commands.
    replies: VecDeque<String>,
    cut: bool,
    reader: Reader,
    /// Has run up to this moment (virtual clock).
    pub us: u64,
    pub torch: bool,
    pub wires: Wires,
    /// Last fault reported.
    fault: Fault,
    line_us: u64,
}

impl HeadCard {
    pub fn new(us: u64) -> Self {
        let slot = Slot { memory: vec![0xFF; 0x0F_0000], version: sts_core::sts_package::this_version().0.into(), old: None, restart: false };
        Self {
            h: Head::default(),
            slot,
            updater: Updater::new(false),
            replies: VecDeque::new(),
            cut: false,
            reader: Reader::default(),
            us,
            torch: false,
            wires: Wires { ready: false, healthy: true },
            fault: Fault::None,
            line_us: us,
        }
    }

    pub fn on_line(&mut self, s: &str) {
        for b in s.bytes().chain(*b"\n") {
            match self.reader.get(b) {
                Some(Msg::Order(o)) => self.h.order(o),
                Some(Msg::Update(c)) => self.replies.push_back(write_text(&self.updater.command(c, self.cut || self.torch, &mut self.slot))),
                None => {}
            }
        }
    }

    /// Runs up to `last`; `read_from` gives the inputs for the torch height at that moment. Returns the height changed by the steps the motor took.
    pub fn drive_steps(&mut self, last: u64, mut z: f64, steps_mm: f64, read_from: impl Fn(f64) -> Inputs) -> f64 {
        while self.us + u64::from(TICK_US) <= last {
            self.us += u64::from(TICK_US);
            let i = read_from(z);
            self.cut = i.cut;
            let o = self.h.tick(&i);
            self.updater.tick(&mut self.slot);
            if std::mem::take(&mut self.slot.restart) {
                self.h = Head::default();
                self.updater = Updater::new(self.slot.old.is_some());
            }
            z += f64::from(o.step) / steps_mm;
            self.torch = o.torch;
            self.wires = Wires { ready: o.ready, healthy: o.healthy };
        }
        z
    }

    /// A line to send to the main board; none if it is not due yet.
    pub fn line(&mut self) -> Option<String> {
        if let Some(y) = self.replies.pop_front() {
            return Some(y);
        }
        if self.us - self.line_us < u64::from(LINE_MS) * 1000 {
            return None;
        }
        self.line_us = self.us;
        Some(write_text(&Line::report(&self.h.report(), &self.slot.version)))
    }

    /// Package version of the running software.
    pub fn version(&self) -> &str {
        &self.slot.version
    }

    /// A fault that has just come up, once.
    pub fn new_fault(&mut self) -> Option<Fault> {
        let old = std::mem::replace(&mut self.fault, self.h.fault());
        (self.fault != old && self.fault != Fault::None).then_some(self.fault)
    }
}

fn write_text(l: &Line) -> String {
    String::from_utf8_lossy(l.bytes()).into_owned()
}
