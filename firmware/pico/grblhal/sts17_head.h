/*
  sts17_head.h - between the head card (torch, height, arc) and the main board. Details: sts17_head.c
*/

#ifndef _STS17_HEAD_H_
#define _STS17_HEAD_H_

#include <stdbool.h>
#include <stdint.h>

void sts17_head_init (void);
// Called on every real-time round: receives and sends lines, handles faults.
void sts17_head_poll (void);
// Whether the head card is switched on in the settings ($450).
bool sts17_head_fitted (void);
// Whether the arc has transferred. Without a head card the main board fires the torch and this is always true.
bool sts17_head_ready (void);

// Package version of the software on the head card. "-" if it does not talk, NULL if it is not fitted.
const char *sts17_head_version (void);
// Sends an update command and waits for its answer. `received`: bytes that must have been received once D is done.
// NULL: done; otherwise the reason.
const char *sts17_head_ask (const char *command, uint32_t received);

// Hardware: at the end of sts17_head.c on the real board, in sim/native/sts_wires.c in the build for a computer.
void sts17_head_open (void);
bool sts17_head_pin_ready (void);
bool sts17_head_pin_healthy (void);
int sts17_head_getc (void); // -1: no data
void sts17_head_puts (const char *s);

#endif
