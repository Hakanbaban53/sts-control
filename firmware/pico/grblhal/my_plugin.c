/*
  Steel's Plazma ST-S (STS17): a small grblHAL plugin specific to plasma.

  Turns the torch off during a feed hold.
  On hold grblHAL leaves the spindle (here the torch) on; with plasma that means burning through the sheet
  while the machine stands still. When a hold comes ("!" from software or the button on the board) the axes slow down
  and the torch output is switched off the moment they stop: if it went off while slowing down, the last 2-3 mm would not be cut.
  On resume ("~" or the cycle start button) grblHAL fires the torch again; the machine waits as long as the job's last
  pierce delay (G4) and then goes on. Without the wait, the way until the arc transfers would stay uncut and the part would hang on the sheet.

  Independent of the connection: even if the interface drops off, the hold button on the board turns the torch off.

  Stalled stream guard: in grblHAL the job advances as the interface sends lines. If the connection breaks the machine
  finishes the motion in the buffer and stops, but the torch (M3) stays on and keeps burning in the same place.
  If the torch burns longer than STS17_STALL_MS while the machine is idle (no motion), the torch is turned off and
  a soft reset is done. In a normal program the torch burns at rest only during the pierce delay (G4); the pierce delay
  must be shorter than this time (the interface allows no more than 3.5 s).

  Freeze guard: if the software hangs the outputs stay as they are and the torch can stay on. The chip's watchdog restarts the
  board if the main loop does not come round for STS17_DOG_TORCH_MS; at start-up every output is off. With the torch off the time
  is long: SD card and memory work can hold the loop for seconds. The cause is reported once, with the first `$I` answer.

  Fitted parts: in the output of `$I` the line [STS17:...] says whether the head card, area sensor and network card are fitted.
  The options are in my_machine.h, the head card's in $450 (sts17_head.c).
*/

#include "driver.h" // my_machine.h and the pin map
#include "grbl/hal.h"
#include "grbl/state_machine.h"
#include "sts17_head.h"
#if STS17_NET
#include "sts17_net.h"
#endif
#if STS17_UPDATE
#include "sts17_update.h"
#endif

#ifndef STS17_STALL_MS
#define STS17_STALL_MS 4000
#endif
#define STS17_DOG_TORCH_MS 2000u
#define STS17_DOG_MS       8000u // the network card waits 12 s (sts-gate FROZEN_S)

static on_state_change_ptr on_state_change;
static on_execute_realtime_ptr on_execute_realtime;
static uint64_t idle_torch_since; // µs; 0 = not counting
static uint16_t pierce_ms;         // the job's last pierce delay
static uint16_t on_delay;          // the own value of $394, kept during a hold
static bool on_hold;
static bool put_out;               // the torch is turned off once per hold: when it fires again on resume the state is still Hold:0
static on_report_options_ptr on_report_options;
static bool was_frozen;            // this boot comes after a freeze; cleared once reported

static void sts17_state_changed (sys_state_t state)
{
    if (state == STATE_HOLD) {
        put_out = true;
        if (!on_hold) {
            on_hold = true;
            on_delay = settings.spindle.on_delay;
            if (pierce_ms > on_delay)
                settings.spindle.on_delay = pierce_ms; // on resume it waits this long once the torch fires
        }
    } else if (on_hold) {
        on_hold = false;
        settings.spindle.on_delay = on_delay;
    }

    if (on_state_change)
        on_state_change(state);
}

#ifndef STS17_WIRES_ELSEWHERE

#include "hardware/watchdog.h"

static void feed_dog (bool torch)
{
    static uint32_t ms;
    uint32_t want = torch ? STS17_DOG_TORCH_MS : STS17_DOG_MS;

#if STS17_UPDATE
    if (sts17_slot_waiting())
        return; // the watchdog belongs to the chip's boot program right now: extending it would keep an unconfirmed version from rolling back
#endif
    if (ms == want)
        watchdog_update();
    else
        watchdog_enable(ms = want, true);
}

#else

static void feed_dog (bool torch) { (void)torch; } // the build for a computer

#endif

static void sts17_guard (sys_state_t state)
{
    sts17_head_poll();
#if STS17_NET
    sts17_net_poll();
#endif

    spindle_ptrs_t *spindle = spindle_get(0);
    bool torch = spindle && spindle->get_state && spindle->get_state(spindle).on;

    feed_dog(torch);

    if (put_out && state == STATE_HOLD && state_get_substate() == 0) { // Hold:0, the axes have stopped
        put_out = false;
        // Switch the torch output off directly. grblHAL's spindle stop override (0x9E) does not work here:
        // the parser has long read the next M5 in the buffer, takes the spindle for off and ignores the request.
        // On resume grblHAL fires the torch again by itself, because the output differs from the state at the time of the hold.
        if (torch)
            spindle->set_state(spindle, (spindle_state_t){0}, 0.0f);
        torch = false;
    }

    // µs counter: comes from the hardware timer (independent of the 1 ms systick counter)
    uint64_t now = hal.get_micros ? hal.get_micros() : (uint64_t)hal.get_elapsed_ticks() * 1000u;

    // While the head card looks for the sheet the torch is not burning yet: the time starts when the arc transfers
    if (state == STATE_IDLE && torch && sts17_head_ready()) {
        if (idle_torch_since == 0)
            idle_torch_since = now ? now : 1;
        else if (now > idle_torch_since && now - idle_torch_since > (uint64_t)STS17_STALL_MS * 1000u) {
            idle_torch_since = 0;
            spindle->set_state(spindle, (spindle_state_t){0}, 0.0f);
            report_message("STS17: torch off, no motion (stream stalled?)", Message_Warning);
            grbl.enqueue_realtime_command(CMD_RESET); // the parser should forget M3 and the job be cancelled
        }
    } else {
        if (state == STATE_CYCLE && torch && idle_torch_since)
            pierce_ms = (uint16_t)((now - idle_torch_since) / 1000u);
        idle_torch_since = 0;
    }

    if (on_execute_realtime)
        on_execute_realtime(state);
}

static void sts17_report_options (bool newopt)
{
    on_report_options(newopt);

    if (!newopt) {
        report_plugin("STS17 torch-off-on-hold", "1.5");
        // Fitted parts: the interface shows what is missing and does not count it as an error (sts-core Parts::parse).
        hal.stream.write("[STS17:HEAD:");
        hal.stream.write(uitoa(sts17_head_fitted()));
        hal.stream.write("|SENSOR:");
        hal.stream.write(uitoa(STS17_SENSOR));
        hal.stream.write("|NET:");
#if STS17_NET
        hal.stream.write(uitoa(sts17_net_linked())); // if fitted it talks by itself
#else
        hal.stream.write("0");
#endif
        hal.stream.write("|ESTOP:");
        hal.stream.write(uitoa(AUXINPUT0_PIN));
#if STS17_UPDATE
        hal.stream.write("|PKT:"); // version of the update package; without it the board cannot be updated with a package
        hal.stream.write(sts17_version());
        if (sts17_head_version()) {
            hal.stream.write("|HPKT:"); // version of the head card; "-" if it does not talk
            hal.stream.write(sts17_head_version());
        }
#endif
        hal.stream.write("]" ASCII_EOL);
        if (was_frozen) {
            was_frozen = false;
            report_message("STS17: card was frozen, restarted", Message_Warning); // sts-core Controller reads this
        }
    }
}

void my_plugin_init (void)
{
#ifndef STS17_WIRES_ELSEWHERE
    was_frozen = watchdog_enable_caused_reboot();
#endif
    sts17_head_init();
#if STS17_NET
    sts17_net_init();
#endif

    on_state_change = grbl.on_state_change;
    grbl.on_state_change = sts17_state_changed;

    on_execute_realtime = grbl.on_execute_realtime;
    grbl.on_execute_realtime = sts17_guard;

    on_report_options = grbl.on_report_options;
    grbl.on_report_options = sts17_report_options;

#if STS17_UPDATE
    extern void sts17_slots_init (void);
    sts17_slots_init();
    sts17_update_init();
#endif
}
