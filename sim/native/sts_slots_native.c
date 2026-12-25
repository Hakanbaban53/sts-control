/*
  sts_slots_native.c - counterpart of the two-slot memory on a computer (real board: firmware/pico/grblhal/sts17_slots.c).

  A restart is imitated with a soft reset: only the reported version changes. Without a confirmation it goes back to the old one
  after 16.7 seconds of virtual time.
*/

#include <string.h>

#include "driver.h"
#include "grbl/hal.h"
#include "sts17_update.h"

#define SLOT_SIZE 0x0F0000u

static uint8_t slot[SLOT_SIZE];
static char version[25] = STS17_VERSION, old[25];
static uint64_t trial; // start of the trial, µs; 0 = none
static on_execute_realtime_ptr on_execute_realtime;

static uint64_t now_us (void)
{
    return (uint64_t)hal.get_elapsed_ticks() * 1000u; // this driver has no hal.get_micros
}

uint32_t sts17_slot_size (void)
{
    return SLOT_SIZE;
}

const uint8_t *sts17_slot_data (void)
{
    return slot;
}

void sts17_slot_write (uint32_t at, const uint8_t page[STS17_PAGE])
{
    if (at % STS17_SECTOR == 0)
        memset(slot + at, 0xFF, STS17_SECTOR);
    memcpy(slot + at, page, STS17_PAGE);
}

void sts17_slot_try (const char *v)
{
    memcpy(old, version, sizeof(old));
    strncpy(version, v, sizeof(version) - 1);
    trial = now_us() + 1;
    grbl.enqueue_realtime_command(CMD_RESET);
}

bool sts17_slot_keep (void)
{
    trial = 0;

    return true;
}

const char *sts17_version (void)
{
    return version;
}

static void watch (sys_state_t state)
{
    if (trial && now_us() > trial + 16700000u) {
        trial = 0;
        memcpy(version, old, sizeof(version));
        grbl.enqueue_realtime_command(CMD_RESET);
    }
    on_execute_realtime(state);
}

void sts17_slots_init (void)
{
    on_execute_realtime = grbl.on_execute_realtime;
    grbl.on_execute_realtime = watch;
}
