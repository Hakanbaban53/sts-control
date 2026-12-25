/*
  sts17_head.c - talking to the head card

  The head card handles the torch, the motor that raises and lowers it, and the arc (crates/sts-head, firmware/head-card). The main board is
  connected to it with three wires, and only these fire the torch and put it out:
    CUT      today's torch output. M3 turns it on, M5 / hold / alarm turn it off.
    READY    the arc has transferred. The M3 line waits until this comes; then the file's pierce delay (G4) runs.
    HEALTHY  0: fault (arc went out, no sheet found, torch collided...). A broken wire reads 0 too.
  The serial line (two wires) only carries settings and status; the line format is in crates/sts-head/src/link.rs.

  While $450 is off this file does not interfere with anything: the main board fires the torch directly.
*/

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "driver.h"
#include "grbl/hal.h"
#include "grbl/nvs_buffer.h"
#include "grbl/protocol.h"
#include "grbl/state_machine.h"
#include "grbl/stepper.h"
#include "sts17_head.h"

#define LINE_MS  50u     // both boards send a line at this interval
#define LINK_MS  500u    // if no line comes for this long the card counts as missing
#define ANSWER_MS 700u   // answer to an update line; erasing a sector can take 0.4 s
#define READY_MS 40000u  // longest wait for the torch to fire, including the search for the sheet

typedef struct {
    bool fitted, arc_input;
    float pierce, cut, travel, steps_mm, speed;
} head_settings_t;

static head_settings_t cfg;
static nvs_address_t nvs_address;
static on_spindle_select_ptr on_spindle_select;
static on_realtime_report_ptr on_realtime_report;
static void (*torch_set)(spindle_ptrs_t *spindle, spindle_state_t state, float rpm);

static struct {
    int state, fault;
    char height[12]; // mm or "-"
    char version[25];
    uint32_t heard;  // when the last line arrived; 0 = never
} head = { .height = "-" };
static struct {
    char command; // 0: the expected answer did not come
    uint32_t received;
    char why[12]; // "-": done
} answer;
static bool waiting, stopped;  // M3 is waiting for READY; this firing ended with a fault
static uint32_t failed_at;     // the reason of a fault has to be reported; 0 = none

bool sts17_head_fitted (void) { return cfg.fitted; }

static bool linked (void)
{
    return head.heard && hal.get_elapsed_ticks() - head.heard < LINK_MS;
}

bool sts17_head_ready (void)
{
    return !cfg.fitted || (sts17_head_pin_ready() && sts17_head_pin_healthy());
}

// 0 means "none". It is not rounded up: a moment in the future would turn the elapsed time into a huge number
static uint32_t now_not_zero (void)
{
    uint32_t t = hal.get_elapsed_ticks();
    return t ? t : 1;
}

static void failed (void)
{
    stopped = true;
    failed_at = now_not_zero();
}

// The wire arrives before the line that carries the reason: it is reported when the reason has been read. The interface reads this line
// (sts-core Controller); the number is the position in crates/sts-head Fault.
static void report_fault (void)
{
    char s[40];

    if (!failed_at || (linked() && !head.fault && hal.get_elapsed_ticks() - failed_at < 200u))
        return;
    failed_at = 0;
    snprintf(s, sizeof(s), "STS17: head fault %d", linked() ? head.fault : 7);
    report_message(s, Message_Warning);
}

static void torch_failed (spindle_ptrs_t *spindle)
{
    torch_set(spindle, (spindle_state_t){0}, 0.0f);
    failed();
    gc_spindle_off();
    system_raise_alarm(Alarm_Spindle);
}

// When firing the torch, wait until the head card has found the sheet and transferred the arc; the next lines run after that.
static void head_set_state (spindle_ptrs_t *spindle, spindle_state_t state, float rpm)
{
    bool fire = cfg.fitted && state.on && !spindle->get_state(spindle).on;

    if (fire && !linked()) {
        torch_failed(spindle);
        return;
    }
    torch_set(spindle, state, rpm);
    if (!fire)
        return;

    uint32_t since = hal.get_elapsed_ticks();
    waiting = true;
    stopped = false;
    while (!sts17_head_ready()) {
        // Stopped, or a reset came: grblHAL turns the torch off itself
        if (!delay_sec(0.02f, sys.suspend ? DelayMode_SysSuspend : DelayMode_Dwell))
            break;
        if (!spindle->get_state(spindle).on) { // a hold came in between and the torch was off: start over
            torch_set(spindle, state, rpm);
            since = hal.get_elapsed_ticks();
        }
        uint32_t t = hal.get_elapsed_ticks() - since;
        // The previous fault clears when CUT drops; wait long enough to see the new line and wire
        if ((t > 200u && !sts17_head_pin_healthy()) || !linked() || t > READY_MS) {
            torch_failed(spindle);
            break;
        }
    }
    waiting = false;
}

static bool head_select (spindle_ptrs_t *spindle)
{
    if (spindle->set_state != head_set_state) {
        torch_set = spindle->set_state;
        spindle->set_state = head_set_state;
    }
    return on_spindle_select == NULL || on_spindle_select(spindle);
}

static uint8_t checksum (const char *s, const char *end)
{
    uint8_t c = 0;
    while (s < end)
        c ^= (uint8_t)*s++;
    return c;
}

static void receive (void)
{
    static char line[64];
    static uint_fast8_t n;
    int c;

    while ((c = sts17_head_getc()) >= 0) {
        if (c != '\n') {
            if (n < sizeof(line) - 1)
                line[n++] = (char)c;
            continue;
        }
        line[n] = '\0';
        n = 0;
        char *p = strrchr(line, '*');
        if (!p || strtoul(p + 1, NULL, 16) != checksum(line, p))
            continue;
        *p = '\0';
        if (line[0] == 'K') {
            head.state = strtol(line + 1, &p, 10);
            head.fault = strtol(p, &p, 10);
            strcpy(head.height, strncmp(p, " - ", 3) ? ftoa((float)atoi(p) / 1000.0f, 1) : "-");
            if ((p = strrchr(line, ' ')))
                strncpy(head.version, p + 1, sizeof(head.version) - 1);
            head.heard = now_not_zero();
        } else if (line[0] == 'G' && strlen(line) > 12) { // "G <command><received, 8 digits> <reason>"
            size_t len = strnlen(line + 12, sizeof(answer.why) - 1); // a longer reason is cut
            memcpy(answer.why, line + 12, len);
            answer.why[len] = '\0';
            line[11] = '\0';
            answer.received = strtoul(line + 3, NULL, 16);
            answer.command = line[2];
        }
    }
}

const char *sts17_head_version (void)
{
    return !cfg.fitted ? NULL : linked() && *head.version ? head.version : "-";
}

// The wires are shared with the 50 ms lines; a damaged or missed line is sent again (the head card recognises a repeat).
const char *sts17_head_ask (const char *command, uint32_t received)
{
    char s[256];
    int n = snprintf(s, sizeof(s) - 5, "G %s", command);

    sprintf(s + n, "*%02X\n", checksum(s, s + n));
    for (uint_fast8_t i = 0; i < 3; i++) {
        uint32_t since = hal.get_elapsed_ticks();
        answer.command = '\0';
        sts17_head_puts(s);
        while (hal.get_elapsed_ticks() - since < ANSWER_MS) {
            if (!protocol_execute_realtime()) // lines are read by sts17_head_poll
                return "NO ANSWER";
            if (answer.command != *command)
                continue;
            if (strcmp(answer.why, "-"))
                return answer.why;
            if (*command != 'D' || answer.received == received)
                return NULL;
        }
    }

    return "NO ANSWER";
}

static void send (bool moving)
{
    static uint32_t sent;
    char s[80];
    uint32_t now = hal.get_elapsed_ticks();

    if (now - sent < LINE_MS)
        return;
    sent = now;
    int n = snprintf(s, sizeof(s) - 5, "H %d %ld %ld %ld %ld %ld %d", moving, lroundf(cfg.pierce * 1000.0f), lroundf(cfg.cut * 1000.0f),
                     lroundf(cfg.travel * 1000.0f), lroundf(cfg.steps_mm * 1000.0f), lroundf(cfg.speed), cfg.arc_input);
    sprintf(s + n, "*%02X\n", checksum(s, s + n));
    sts17_head_puts(s);
}

void sts17_head_poll (void)
{
    if (!cfg.fitted)
        return;

    spindle_ptrs_t *spindle = spindle_get(0);
    bool torch = spindle && spindle->get_state(spindle).on;

    receive();
    send(torch && !waiting && st_is_stepping());

    report_fault();

    if (!torch)
        stopped = false;
    else if (!waiting && !stopped && (!sts17_head_ready() || !linked())) {
        // A fault during a cut: the head has put out the torch itself. The machine stops and the operator resumes or ends the job
        if (state_get() == STATE_CYCLE) {
            failed();
            grbl.enqueue_realtime_command(CMD_FEED_HOLD);
        } else if (state_get() == STATE_IDLE)
            torch_failed(spindle);
    }
}

static void head_report (stream_write_ptr write, report_tracking_flags_t report)
{
    if (cfg.fitted) {
        char s[40];
        snprintf(s, sizeof(s), "|HEAD:%d,%d,%s", linked() ? head.state : -1, linked() ? head.fault : 7, head.height);
        write(s);
    }
    if (on_realtime_report)
        on_realtime_report(write, report);
}

// ---- Settings ----

static const setting_group_detail_t groups[] = {
    { Group_Root, Group_UserSettings, "STS17 head card", NULL }
};

static const setting_detail_t list[] = {
    { Setting_UserDefined_0, Group_UserSettings, "Head card fitted", NULL, Format_Bool, NULL, NULL, NULL, Setting_NonCore, &cfg.fitted, NULL, NULL, { 0 } },
    { Setting_UserDefined_1, Group_UserSettings, "Pierce height", "mm", Format_Decimal, "#0.00", "0.5", "20", Setting_NonCore, &cfg.pierce, NULL, NULL, { 0 } },
    { Setting_UserDefined_2, Group_UserSettings, "Cut height", "mm", Format_Decimal, "#0.00", "0.3", "10", Setting_NonCore, &cfg.cut, NULL, NULL, { 0 } },
    { Setting_UserDefined_3, Group_UserSettings, "Travel height", "mm", Format_Decimal, "#0.0", "2", "100", Setting_NonCore, &cfg.travel, NULL, NULL, { 0 } },
    { Setting_UserDefined_4, Group_UserSettings, "Head steps", "step/mm", Format_Decimal, "####0.000", "1", "6000", Setting_NonCore, &cfg.steps_mm, NULL, NULL, { 0 } },
    { Setting_UserDefined_5, Group_UserSettings, "Head speed", "mm/min", Format_Decimal, "###0", "60", "6000", Setting_NonCore, &cfg.speed, NULL, NULL, { 0 } },
    { Setting_UserDefined_6, Group_UserSettings, "Arc OK input fitted", NULL, Format_Bool, NULL, NULL, NULL, Setting_NonCore, &cfg.arc_input, NULL, NULL, { 0 } },
};

static void save (void)
{
    hal.nvs.memcpy_to_nvs(nvs_address, (uint8_t *)&cfg, sizeof(cfg), true);
}

// the same as crates/sts-head Order::default
static void restore (void)
{
    cfg = (head_settings_t){ .fitted = STS17_HEAD, .arc_input = true, .pierce = 3.8f, .cut = 1.5f, .travel = 15.0f, .steps_mm = 400.0f, .speed = 2500.0f };
    save();
}

static void load (void)
{
    if (hal.nvs.memcpy_from_nvs((uint8_t *)&cfg, nvs_address, sizeof(cfg), true) != NVS_TransferResult_OK)
        restore();
}

void sts17_head_init (void)
{
    static setting_details_t details = {
        .groups = groups, .n_groups = sizeof(groups) / sizeof(groups[0]),
        .settings = list, .n_settings = sizeof(list) / sizeof(list[0]),
        .save = save, .load = load, .restore = restore,
    };

    if (!(nvs_address = nvs_alloc(sizeof(cfg))))
        return;
    settings_register(&details);
    sts17_head_open();

    on_spindle_select = grbl.on_spindle_select;
    grbl.on_spindle_select = head_select;
    on_realtime_report = grbl.on_realtime_report;
    grbl.on_realtime_report = head_report;
}

// ---- Pins of the real board (my_machine_map.h) ----

#ifndef STS17_WIRES_ELSEWHERE

static const io_stream_t *uart;

static bool ignore_realtime (uint8_t c)
{
    (void)c;
    return false; // no byte from this line is a grblHAL command
}

void sts17_head_open (void)
{
    // If the wires are broken both read 0: not ready, not healthy
    static const uint8_t pins[] = { STS17_HEAD_READY_PIN, STS17_HEAD_HEALTHY_PIN };
    for (uint_fast8_t i = 0; i < sizeof(pins); i++) {
        gpio_init(pins[i]);
        gpio_pull_down(pins[i]);
    }
    uart = stream_open_instance(1, 115200, ignore_realtime, "Head card");
}

bool sts17_head_pin_ready (void) { return gpio_get(STS17_HEAD_READY_PIN); }
bool sts17_head_pin_healthy (void) { return gpio_get(STS17_HEAD_HEALTHY_PIN); }
int sts17_head_getc (void) { return uart ? uart->read() : -1; }
void sts17_head_puts (const char *s) { if (uart) uart->write(s); }

#endif
