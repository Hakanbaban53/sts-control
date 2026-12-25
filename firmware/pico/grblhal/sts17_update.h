/*
  sts17_update.h - installing the update package on the main board: common face.

  The commands are in sts17_update.c. The part that touches memory depends on the board:
    real board (Pico 2)      firmware/pico/grblhal/sts17_slots.c
    build for a computer     sim/native/sts_slots_native.c
*/

#ifndef _STS17_UPDATE_H_
#define _STS17_UPDATE_H_

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define STS17_PAGE   256u  // unit of writing
#define STS17_SECTOR 4096u // unit of erasing

void sts17_update_init (void);

// Size of the idle slot; 0 if the card was not set up with two slots.
uint32_t sts17_slot_size (void);
// Where the slot is read.
const uint8_t *sts17_slot_data (void);
// Writes one page; on the first page of a sector it erases the sector first. Whether it is right is checked at the end by the digest.
void sts17_slot_write (uint32_t at, const uint8_t page[STS17_PAGE]);
// Restarts the board with the version in the idle slot. Without a confirmation the old one boots after ~17 s.
void sts17_slot_try (const char *version);
// A trial is running or was requested: the board will restart by itself.
bool sts17_slot_waiting (void);
// Makes the version on trial permanent.
bool sts17_slot_keep (void);
// Package version of the running software.
const char *sts17_version (void);

#endif
