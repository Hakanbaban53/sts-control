/*
  sts17_defaults.h - defaults of the $ settings for the Steel's Plazma ST-S

  These values are written only on the first start (or after $RST=$); later they can be changed with $ settings.
  Measured values come from the old firmware, where they were noted as "measured on the real machine".
  build.sh gives this file to the compiler before every source file (-include).
*/
#pragma once

// Name shown on USB: the interface recognises this machine among the ports.
#define USBD_MANUFACTURER       "Steel's Plazma"
#define USBD_PRODUCT            "STS17"

// --- Measured calibration ---
#define DEFAULT_X_STEPS_PER_MM  271.186f
#define DEFAULT_Y_STEPS_PER_MM  263.1578947f
#define DEFAULT_Z_STEPS_PER_MM  250.0f   // no Z, not used

// Old firmware: steps at 20 kHz at most (X 20000/271.186*60 = 4425 mm/min), acceleration 1000 mm/s².
#define DEFAULT_X_MAX_RATE      4400.0f  // mm/dk
#define DEFAULT_Y_MAX_RATE      4500.0f  // mm/dk
#define DEFAULT_Z_MAX_RATE      500.0f
#define DEFAULT_X_ACCELERATION  1000.0f  // mm/s²
#define DEFAULT_Y_ACCELERATION  1000.0f
#define DEFAULT_Z_ACCELERATION  10.0f
#define DEFAULT_X_MAX_TRAVEL    1500.0f  // mm (AREA_MAX_MM of the old firmware)
#define DEFAULT_Y_MAX_TRAVEL    1500.0f
#define DEFAULT_Z_MAX_TRAVEL    10.0f

// Directions: in the old firmware positive X = direction pin 0, positive Y = direction pin 1 (X_POZ_DIR 0, Y_POZ_DIR 1).
// In grblHAL direction pin 1 = negative direction, so only Y is inverted.
#define DEFAULT_DIR_SIGNALS_INVERT_MASK      Y_AXIS_BIT
// The 2nd X motor turns opposite to the 1st (old firmware: xdir2 = !xdir1).
#define DEFAULT_GANGED_DIRECTION_INVERT_MASK X_AXIS_BIT
// The drivers' enable input is active low (ENA_ACTIVE 0): grblHAL's default is the same (AXES_BITMASK).

#define DEFAULT_STEP_PULSE_MICROSECONDS      5.0f
#define DEFAULT_STEPPER_IDLE_LOCK_TIME       255  // Motors should hold when stopped too (so that the gantry does not slip)

// Control inputs: emergency stop NC (normally at GND, triggers when it opens, so a broken wire stops the machine too);
// feed hold and cycle start are NO buttons (GND when pressed). That is why only these two are inverted.
// CAREFUL: without an NC button on GPIO10 (or a bridge to GND on a desk) the machine stays in emergency stop.
#define DEFAULT_CONTROL_SIGNALS_INVERT_MASK  (SIGNALS_FEEDHOLD_BIT|SIGNALS_CYCLESTART_BIT)

// The torch is on the spindle enable output: M3 on, M5 off, the S value does not matter.
#define DEFAULT_SPINDLE_ENABLE_OFF_WITH_ZERO_SPEED Off
#define DEFAULT_LASER_MODE                   Off

// No switches are fitted.
#define DEFAULT_HOMING_ENABLE                Off
#define DEFAULT_HARD_LIMIT_ENABLE            Off
#define DEFAULT_SOFT_LIMIT_ENABLE            Off
