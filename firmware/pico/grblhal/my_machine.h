/*
  my_machine.h - grblHAL configuration of the Steel's Plazma ST-S (STS17)

  firmware/pico/build.sh puts this file in place of the my_machine.h of the grblHAL RP2040 driver.
  Only build options are here. Defaults of the $ settings are in sts17_defaults.h;
  that file is given to the compiler with -include, because grblHAL must see the defaults before config.h.
*/

#define BOARD_MY_MACHINE        // pins: my_machine_map.h

#ifndef USB_SERIAL_CDC
#define USB_SERIAL_CDC          1 // Real board: USB serial. The simulation build passes 0 (UART0).
#endif

// The X axis is driven by two motors (2nd motor: M3). Auto squaring can be switched on once switches are fitted.
#define X_GANGED                1
//#define X_AUTO_SQUARE         1

#define PROBE_ENABLE            0 // No probe
#define PLASMA_ENABLE           0 // THC plugin: can be set to 1 once a Z axis and arc OK are fitted

// Emergency stop: grblHAL's E-stop input (ESTOP_ENABLE defaults to 1). When it triggers, step generation and the torch
// are cut at once and the machine goes into alarm; it does not move until the button is released and $X / a reset arrives.
#define ESTOP_ENABLE            1

// Fitted parts. With all at 0 the main board works alone: it drives the torch directly and the computer connects over USB.
// Once board and pins are settled the code of the part is added and this becomes 1; the interface reads it with $I.
#ifndef STS17_HEAD
#define STS17_HEAD              0 // Head card (torch, height, arc OK): initial value of $450, switched on from the settings
#endif
#ifndef STS17_SALE
#define STS17_SALE              0 // Machine for sale: only release packages are installed
#endif
#ifndef STS17_SENSOR
#define STS17_SENSOR            0 // Area sensor
#endif
#ifndef STS17_NET
#define STS17_NET               1 // Serial line of the network card (sts17_net.c). If the card is fitted it is noticed by itself
#endif
