/*
  sts17_slots.c - two-slot memory, real board (RP2350).

  The slots are in firmware/pico/grblhal/partitions.json; that table is written to the board once over USB. Which slot runs at
  start-up is decided by the RP2350's own boot program. The software is built with the "try before you buy" (TBYB) mark:
  if a new version is not confirmed within 16.7 seconds (rom_explicit_buy) the chip goes back to the old one by itself.

  NOT TRIED on a real board, only compiled.
*/

#include <string.h>

#include "driver.h"
#include "boot/picoboot_constants.h"
#include "hardware/flash.h"
#include "hardware/sync.h"
#include "pico/bootrom.h"
#include "sts17_update.h"

// the same as in partitions.json
#define SLOT_A    0x002000u
#define SLOT_B    0x0F2000u
#define SLOT_SIZE 0x0F0000u
// A sector outside the slots: it says whether the trial boot was one we asked for.
#define NOTE_AT   (2044u * 1024u)
#define NOTE      0x454D4E44u // "DNME"

static int8_t running (void)
{
    boot_info_t info;

    return rom_get_boot_info(&info) ? info.partition : -1;
}

static bool pending (void)
{
    boot_info_t info;

    return rom_get_boot_info(&info) && (info.tbyb_and_update_info & BOOT_TBYB_AND_UPDATE_FLAG_BUY_PENDING);
}

static bool waiting; // a confirmation is awaited or a restart was requested

bool sts17_slot_waiting (void)
{
    return waiting;
}

static uint32_t slot_at (void)
{
    return running() == 0 ? SLOT_B : SLOT_A;
}

// Reading uncached and without the slot offset
static const uint8_t *raw (uint32_t at)
{
    return (const uint8_t *)(XIP_NOCACHE_NOALLOC_NOTRANSLATE_BASE + at);
}

static void flash_op (uint32_t op, uint32_t at, uint32_t len, const uint8_t *data)
{
    cflash_flags_t flags = { .flags = (op << CFLASH_OP_LSB) | (CFLASH_SECLEVEL_VALUE_SECURE << CFLASH_SECLEVEL_LSB) | (CFLASH_ASPACE_VALUE_STORAGE << CFLASH_ASPACE_LSB) };
    uint32_t irq = save_and_disable_interrupts(); // the interrupt code is in this memory too

    rom_flash_op(flags, XIP_BASE + at, len, (uint8_t *)data);
    restore_interrupts(irq);
}

uint32_t sts17_slot_size (void)
{
    int8_t p = running();

    return p == 0 || p == 1 ? SLOT_SIZE : 0;
}

const uint8_t *sts17_slot_data (void)
{
    return raw(slot_at());
}

void sts17_slot_write (uint32_t at, const uint8_t page[STS17_PAGE])
{
    static uint8_t ram[STS17_PAGE]; // memory cannot be read while writing: the source must be in RAM

    memcpy(ram, page, sizeof(ram));
    if (at % STS17_SECTOR == 0)
        flash_op(CFLASH_OP_VALUE_ERASE, slot_at() + at, STS17_SECTOR, NULL);
    flash_op(CFLASH_OP_VALUE_PROGRAM, slot_at() + at, STS17_PAGE, ram);
}

static void set_note (bool on)
{
    static uint8_t ram[STS17_PAGE];
    uint32_t v = NOTE;

    if ((*(const uint32_t *)raw(NOTE_AT) == NOTE) == on)
        return;
    flash_op(CFLASH_OP_VALUE_ERASE, NOTE_AT, STS17_SECTOR, NULL);
    if (on) {
        memset(ram, 0xFF, sizeof(ram));
        memcpy(ram, &v, sizeof(v));
        flash_op(CFLASH_OP_VALUE_PROGRAM, NOTE_AT, STS17_PAGE, ram);
    }
}

void sts17_slot_try (const char *version)
{
    (void)version;
    set_note(true);
    waiting = true;
    rom_reboot(REBOOT2_FLAG_REBOOT_TYPE_FLASH_UPDATE, 200, XIP_BASE + slot_at(), 0); // 200 ms later, so that the "ok" gets out
}

bool sts17_slot_keep (void)
{
    static uint8_t __attribute__((aligned(4))) work[STS17_SECTOR];

    if (pending()) {
        uint32_t irq = save_and_disable_interrupts();
        int r = rom_explicit_buy(work, sizeof(work));
        restore_interrupts(irq);
        if (r != 0)
            return false;
    }
    set_note(false);
    waiting = false;

    return true;
}

const char *sts17_version (void)
{
    return STS17_VERSION;
}

// At start-up: if we did not ask for the trial (the file was copied by hand over USB) no confirmation is awaited.
void sts17_slots_init (void)
{
    waiting = pending();
    if (pending() ? *(const uint32_t *)raw(NOTE_AT) != NOTE : sts17_slot_size() != 0)
        sts17_slot_keep();
}
