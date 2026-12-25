//! Two-slot memory (RP2350). The slots are the same as on the main board (`firmware/pico/grblhal/partitions.json`) and are written to
//! the board once over USB. The chip's boot program decides which one runs. Software built with the `package` feature is marked
//! "try before you buy" (TBYB): a board that restarts without a confirmation boots the old one.
//!
//! NOT TRIED on a real board, only compiled.

use crate::hal::rom_data::{explicit_buy, flash_op, reboot, sys_info_api::boot_info};
use sts_head::update::{PAGE, SECTOR, Slots};

/// `PAGE` as the flash routines want it.
const PAGE_BYTES: u32 = 256;
const _: () = assert!(PAGE_BYTES as usize == PAGE);

const SLOT_A: u32 = 0x00_2000;
const SLOT_B: u32 = 0x0F_2000;
const SLOT_SIZE: u32 = 0x0F_0000;
/// A sector outside the slots: it says whether the trial boot was one we asked for.
const NOTE_AT: u32 = 2044 * 1024;
const NOTE: u32 = 0x454D_4E44; // "DNME"

const FLASH: u32 = 0x1000_0000;
/// Where the memory is read uncached and without the slot offset.
const RAW: u32 = 0x1C00_0000;

#[derive(Clone, Copy)]
enum Op {
    Erase = 0,
    Program = 1,
}

pub struct Bank {
    /// Running slot: 0 or 1; -1 if there is no partition table.
    running: i8,
    pending: bool,
    /// The requested restart: whether it is with the new version.
    restart: Option<bool>,
}

fn flash(op: Op, at: u32, len: u32, data: *mut u8) {
    // The operation starts at bit 16; 1 << 8: secure side. Safe: what is written is either the other slot or the note sector, and `data` is in RAM.
    // There are no interrupts on this board; the ROM turns execution from flash back on before it returns.
    unsafe { flash_op((op as u32) << 16 | 1 << 8, FLASH + at, len, data) };
}

fn note() -> bool {
    // Safe: the address is inside the 4 MB memory and aligned
    unsafe { core::ptr::read_volatile((RAW + NOTE_AT) as *const u32) == NOTE }
}

fn set_note(on: bool) {
    if note() == on {
        return;
    }
    flash(Op::Erase, NOTE_AT, SECTOR, core::ptr::null_mut());
    if on {
        let mut page = [0xFF; PAGE];
        page[..4].copy_from_slice(&NOTE.to_le_bytes());
        flash(Op::Program, NOTE_AT, PAGE_BYTES, page.as_mut_ptr());
    }
}

impl Bank {
    /// The returned `bool`: this boot is the trial we asked for, a confirmation will be awaited. Not awaited if the file was copied by hand over USB.
    pub fn new() -> (Self, bool) {
        let info = boot_info().ok().flatten();
        let mut b = Self { running: info.as_ref().map_or(-1, |i| i.partition), pending: info.is_some_and(|i| i.tbyb_update_info & 1 != 0), restart: None };
        let trying = b.pending && note();
        if !trying && (b.pending || b.size() > 0) {
            b.keep();
        }
        (b, trying)
    }

    fn slot(&self) -> u32 {
        if self.running == 0 { SLOT_B } else { SLOT_A }
    }

    pub fn will_restart(&self) -> bool {
        self.restart.is_some()
    }

    /// Requested restart. Called after the answer has gone to the main board.
    pub fn restart_now(&self) -> ! {
        const NORMAL: u32 = 0;
        const FLASH_UPDATE: u32 = 4;
        if self.restart == Some(true) {
            set_note(true);
            reboot(FLASH_UPDATE, 1, FLASH + self.slot(), 0);
        } else {
            reboot(NORMAL, 1, 0, 0);
        }
        loop {
            cortex_m::asm::nop();
        }
    }
}

impl Slots for Bank {
    fn size(&self) -> u32 {
        if matches!(self.running, 0 | 1) { SLOT_SIZE } else { 0 }
    }
    fn write(&mut self, at: u32, page: &[u8; PAGE]) {
        let mut ram = *page;
        if at.is_multiple_of(SECTOR) {
            flash(Op::Erase, self.slot() + at, SECTOR, core::ptr::null_mut());
        }
        flash(Op::Program, self.slot() + at, PAGE_BYTES, ram.as_mut_ptr());
    }
    fn read(&self, at: u32, page: &mut [u8; PAGE]) {
        // Safe: the place is inside the slot and read uncached
        *page = unsafe { core::ptr::read_volatile((RAW + self.slot() + at) as *const [u8; PAGE]) };
    }
    fn start(&mut self, _version: &str) {
        self.restart = Some(true);
    }
    fn keep(&mut self) -> bool {
        #[repr(align(4))]
        struct Work([u8; SECTOR as usize]);
        // Safe: the work area has the requested size and is aligned
        if self.pending && unsafe { explicit_buy(Work([0; SECTOR as usize]).0.as_mut_ptr(), SECTOR) } != 0 {
            return false;
        }
        self.pending = false;
        set_note(false);
        true
    }
    fn restart(&mut self) {
        self.restart = Some(false);
    }
}
