/*
  my_machine_map.h - pin map of the Steel's Plazma ST-S (STS17), for the grblHAL RP2040/RP2350 driver

  This file is copied over grblHAL's boards/my_machine_map.h (firmware/pico/build.sh).
  Pin numbers are those of the old wiring; what each one is wired to is in
  docs/pins/main-pico.md, and a test compares that list with the firmware. To change a pin, edit this file and the list.

  - An external 4.7k to GND on 14 and 19 (from the head card), so that a broken wire reads 0. The RP2350's own pull-down may not be
    enough for this (erratum E9). While $450 is off the four pins of the head card are not used.
  - UART0 (12, 13) belongs to the network card; the virtual Pico build uses it in place of USB.
  - GPIO23, 24, 25 and 29 are inside the board, not brought out. grblHAL wants at least 3 axes, so the unused
    Z has its step on 23, direction on 25 and limit on 24; Z never moves.
*/

#if N_ABC_MOTORS > 1
#error "The STS17 map supports only one extra motor (2nd X motor)"
#endif

#define BOARD_NAME "Steel's Plazma ST-S (STS17)"
#define BOARD_URL  "https://github.com/Hakanbaban53/sts-plazma"

// Every axis makes its steps in its own PIO state machine, so step pins do not have to be consecutive.
#define STEP_PORT                   GPIO_PIO_1
#define X_STEP_PIN                  1
#define Y_STEP_PIN                  5
#define Z_STEP_PIN                  23

#define DIRECTION_PORT              GPIO_OUTPUT
#define DIRECTION_OUTMODE           GPIO_MAP
#define X_DIRECTION_PIN             0
#define Y_DIRECTION_PIN             4
#define Z_DIRECTION_PIN             25

#define ENABLE_PORT                 GPIO_OUTPUT
#define X_ENABLE_PIN                2
#define Y_ENABLE_PIN                8

// 2nd motor of the X axis (ganged). Its direction pin is 16, driven opposite to the 1st motor with $8.
// Its step pin 18 pulses together with GPIO1, so the PUL wire of the 2nd driver works on either (the old wiring has it on 1).
// For auto squaring it must be on 18 and X_AUTO_SQUARE switched on; limit pin 9 is read only then.
#if N_ABC_MOTORS > 0
#define M3_AVAILABLE
#define M3_STEP_PIN                 18
#define M3_DIRECTION_PIN            16
#define M3_ENABLE_PIN               3
#define M3_LIMIT_PIN                9
#endif

// Limit inputs (NC switches to GND) are defined but none is fitted; $21 (hard limits) and $22 (homing) are off by default.
#define X_LIMIT_PIN                 7
#define Y_LIMIT_PIN                 6
#define Z_LIMIT_PIN                 24
#define LIMIT_INMODE                GPIO_MAP

// Torch: spindle enable output. No PWM or direction.
#define AUXOUTPUT0_PORT             GPIO_OUTPUT
#define AUXOUTPUT0_PIN              17

#if DRIVER_SPINDLE_ENABLE
#define SPINDLE_PORT                GPIO_OUTPUT
#endif
#if DRIVER_SPINDLE_ENABLE & SPINDLE_ENA
#define SPINDLE_ENABLE_PIN          AUXOUTPUT0_PIN
#endif

// Control inputs.
#define AUXINPUT0_PIN               10 // Emergency stop
#define AUXINPUT1_PIN               11 // Feed hold
#define AUXINPUT2_PIN               15 // Cycle start

// Head card (sts17_head.c)
#define STS17_HEAD_READY_PIN        14
#define STS17_HEAD_HEALTHY_PIN      19
#define SERIAL1_PORT                1
#define UART_1_TX_PIN               20
#define UART_1_RX_PIN               21

#if CONTROL_ENABLE & CONTROL_HALT
#define RESET_PIN                   AUXINPUT0_PIN
#endif
#if CONTROL_ENABLE & CONTROL_FEED_HOLD
#define FEED_HOLD_PIN               AUXINPUT1_PIN
#endif
#if CONTROL_ENABLE & CONTROL_CYCLE_START
#define CYCLE_START_PIN             AUXINPUT2_PIN
#endif

// UART0: network card (sts17_net.c). The virtual Pico build uses it instead of USB (rp2040js reads the UART directly).
#define UART_TX_PIN                 12
#define UART_RX_PIN                 13

// Optional SD card (build.sh): the file is cut from the card itself, and the job goes on if the interface drops off.
// SPI1: GPIO26 SCK, GPIO27 MOSI, GPIO28 MISO, GPIO22 CS.
#if SDCARD_ENABLE
#define SPI_PORT                    1
#define SPI_SCK_PIN                 26
#define SPI_MOSI_PIN                27
#define SPI_MISO_PIN                28
#define SD_CS_PIN                   22
#endif
