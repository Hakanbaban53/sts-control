//! The card's own flash: saved settings, the update package and the idle software slot.

use alloc::vec::Vec;
use esp_bootloader_esp_idf::ota::Ota;
use esp_bootloader_esp_idf::partitions::{AppPartitionSubType, DataPartitionSubType, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionEntry, PartitionType, read_partition_table};
use sts_gate::keep::{Boot, Flash, Keep, SECTOR, Saved, append};
use sts_gate::update::Store;

/// A single partition.
struct Part<'a, 'd> {
    flash: &'a mut FlashStorage<'d>,
    at: PartitionEntry,
}

impl Flash for Part<'_, '_> {
    fn read(&mut self, at: usize, buf: &mut [u8]) -> bool {
        self.at.as_flash_region(self.flash).is_ok_and(|mut r| u32::try_from(at).is_ok_and(|at| r.read(at, buf).is_ok()))
    }
    fn erase(&mut self, at: usize) -> bool {
        self.at.as_flash_region(self.flash).is_ok_and(|mut r| u32::try_from(at).is_ok_and(|from| u32::try_from(at + SECTOR).is_ok_and(|to| r.erase(from, to).is_ok())))
    }
    fn write(&mut self, at: usize, data: &[u8]) -> bool {
        self.at.as_flash_region(self.flash).is_ok_and(|mut r| u32::try_from(at).is_ok_and(|at| r.write(at, data).is_ok()))
    }
}

pub struct Memory {
    flash: FlashStorage<'static>,
    settings: PartitionEntry,
    ota: PartitionEntry,
    package: PartitionEntry,
    /// The idle software slot.
    other: PartitionEntry,
    /// Running slot: 0 or 1.
    slot: u8,
    keep: Keep,
    pub saved: Saved,
}

impl Memory {
    /// First thing at boot: if an unconfirmed version has booted for the second time, go back to the old one (does not return, the card restarts).
    pub fn open(mut flash: FlashStorage<'static>) -> Self {
        let mut buf = [0; PARTITION_TABLE_MAX_LEN];
        let table = read_partition_table(&mut flash, &mut buf).expect("no partition table");
        let find = |t| table.find_partition(t).ok().flatten().expect("a partition is missing: flash with partitions.csv");
        let slots = [AppPartitionSubType::Ota0, AppPartitionSubType::Ota1].map(|s| find(PartitionType::App(s)));
        let slot = u8::from(table.booted_partition().ok().flatten().is_some_and(|b| b.offset() == slots[1].offset()));
        let settings = find(PartitionType::Data(DataPartitionSubType::Nvs));
        let package = table.iter().find(|p| p.label_as_str() == "package").expect("no package partition");
        let ota = find(PartitionType::Data(DataPartitionSubType::Ota));
        let (keep, saved) = Keep::open(&mut Part { flash: &mut flash, at: settings });
        let mut m = Self { flash, settings, ota, package, other: slots[usize::from(1 - slot)], slot, keep, saved };
        let before = m.saved.trying;
        let boot = m.saved.boot(slot);
        if m.saved.trying != before {
            m.save();
        }
        if boot == Boot::Back && m.boot_from(1 - slot) {
            esp_hal::system::software_reset();
        }
        m
    }

    pub fn save(&mut self) -> bool {
        self.keep.save(&mut Part { flash: &mut self.flash, at: self.settings }, &self.saved)
    }

    fn boot_from(&mut self, slot: u8) -> bool {
        let app = if slot == 0 { AppPartitionSubType::Ota0 } else { AppPartitionSubType::Ota1 };
        Ota::new(self.ota.as_auto_flash_region(&mut self.flash), 2).and_then(|mut o| o.set_current_app_partition(app)).is_ok()
    }

    fn part(&mut self, at: PartitionEntry) -> Part<'_, 'static> {
        Part { flash: &mut self.flash, at }
    }
}

impl Store for Memory {
    fn room(&self) -> usize {
        self.package.len() as usize
    }
    fn write(&mut self, at: usize, data: &[u8]) -> bool {
        append(&mut self.part(self.package), at, data)
    }
    fn read(&mut self, at: usize, buf: &mut [u8]) -> bool {
        self.part(self.package).read(at, buf)
    }
    fn slot_write(&mut self, at: usize, data: &[u8]) -> bool {
        append(&mut self.part(self.other), at, data)
    }
    fn slot_read(&mut self, at: usize, buf: &mut [u8]) -> bool {
        self.part(self.other).read(at, buf)
    }
    fn slot_try(&mut self) -> bool {
        let new = 1 - self.slot;
        self.saved.trying = Some((new, false));
        self.save() && self.boot_from(new)
    }
    fn trying(&self) -> bool {
        self.saved.trying.is_some()
    }
    fn keep(&mut self) -> bool {
        self.saved.trying = None;
        self.save()
    }
    fn note(&mut self) -> Vec<u8> {
        self.saved.note.clone()
    }
    fn set_note(&mut self, note: &[u8]) {
        self.saved.note = note.into();
        self.save();
    }
}
