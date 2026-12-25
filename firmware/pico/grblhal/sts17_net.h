/*
  sts17_net.h - talking to the network card. Details: sts17_net.c
*/

#ifndef _STS17_NET_H_
#define _STS17_NET_H_

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

void sts17_net_init (void);
void sts17_net_poll (void);     // called continuously
bool sts17_net_linked (void);   // the network card is fitted and talks

// The line: UART0 and USB on the real board, sim/native/sts_wires.c in the build for a computer
void sts17_net_open (void);
int sts17_net_getc (void);      // -1: no data
void sts17_net_put (const uint8_t *data, size_t len);
bool sts17_usb_up (void);       // the app on the computer has opened the USB port

#endif
