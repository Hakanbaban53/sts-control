/*
  sts17_net.c - talking to the network card (remote control) and sharing control between USB and the network

  The network card is connected to the main Pico with two wires. The line uses numbered frames with a checksum (crates/sts-gate/src/serial.rs):
  if plasma noise damages a byte the frame is dropped and a changed command is never run. If a frame is lost the half line is
  dropped too, and a job that comes line by line is stopped so that it does not go on with a line missing.

  Who is in control: the computer on USB if an app has opened the port, otherwise the network card. The switch happens only while the
  machine is idle and does not cut a running job. Lines are read only from the one in control; both see the status report, and stop passes from both.

  If the network card falls silent: jogging stops at once. A cut from the SD card is put on hold after ORPHAN_MS, while the torch is off (at the end of
  a part); with an area sensor it goes on to the end. The network card applies the same rule when no device is left
  (crates/sts-gate/src/gate.rs); this one is for when the network card itself freezes or its wire breaks.
*/

#include <string.h>

#include "driver.h"
#if STS17_NET
#include "grbl/hal.h"
#include "grbl/protocol.h"
#include "grbl/state_machine.h"
#include "sts17_net.h"

#define START     0x7E
#define DATA_MAX  240
#define LINK_MS   1000u   // the network card talks at least every 200 ms
#define BEAT_MS   500u    // from here to it
#define QUIET_MS  500u    // the machine must have been idle for this long before control changes
#ifndef ORPHAN_MS
#define ORPHAN_MS 30000u  // sts-gate ORPHAN_S
#endif

static io_stream_t net;              // the serial line grblHAL sees
static const io_stream_t *usb;
static bool net_leads;
static bool usb_leads;               // neither at start-up: when the board restarts the app must not lose control
static uint32_t heard;               // last intact frame; 0 = never
static stream_rx_buffer_t rx;
static enqueue_realtime_command_ptr realtime = protocol_enqueue_realtime_command;
static bool skip_line;               // a frame was lost: dropped until the end of the line
static bool abort_job;               // the job will be cancelled once the machine has stopped
static uint8_t tx[DATA_MAX + 5];
static uint_fast8_t tx_len, tx_seq;
static bool mid_line;                // the last byte sent was not a line end
static bool sending;                 // while waiting for room grblHAL may write a report in between: the frame must not be split
static uint32_t orphan_since;        // the network card, which is in control, has been silent since this moment; 0 = it is not

bool sts17_net_linked (void)
{
    return heard && hal.get_elapsed_ticks() - heard < LINK_MS;
}

static uint16_t crc (const uint8_t *p, uint_fast16_t n)
{
    uint16_t c = 0xFFFF;
    while (n--) {
        c ^= (uint16_t)(*p++ << 8);
        for (uint_fast8_t i = 0; i < 8; i++)
            c = c & 0x8000 ? (uint16_t)(c << 1 ^ 0x1021) : (uint16_t)(c << 1);
    }
    return c;
}

// ---- Sending ----

static void flush (void)
{
    tx[0] = START;
    tx[1] = (uint8_t)tx_seq++;
    tx[2] = (uint8_t)tx_len;
    uint16_t c = crc(tx + 1, tx_len + 2u);
    tx[3 + tx_len] = (uint8_t)(c >> 8);
    tx[4 + tx_len] = (uint8_t)c;
    sending = true;
    sts17_net_put(tx, tx_len + 5u);
    sending = false;
    tx_len = 0;
}

static bool put_char (const uint8_t c)
{
    if (sending)
        return false;
    tx[3 + tx_len++] = c;
    mid_line = c != '\n';
    if (c == '\n' || tx_len == DATA_MAX)
        flush();
    return true;
}

static void put (const char *s)
{
    while (*s)
        put_char((uint8_t)*s++);
}

static void put_n (const uint8_t *s, uint16_t n)
{
    while (n--)
        put_char(*s++);
}

// ---- Receiving ----

static uint16_t rx_count (void) { return (uint16_t)BUFCOUNT(rx.head, rx.tail, RX_BUFFER_SIZE); }
static uint16_t rx_free (void) { return (uint16_t)(RX_BUFFER_SIZE - 1 - rx_count()); }
static void rx_flush (void) { rx.tail = rx.head; }

static void keep (uint8_t c)
{
    uint_fast16_t next = BUFNEXT(rx.head, rx);
    if (next == rx.tail)
        rx.overflow = true;
    else {
        rx.data[rx.head] = c;
        rx.head = next;
    }
}

static void rx_cancel (void)
{
    rx_flush();
    keep(ASCII_CAN);
}

static bool torch_on (void)
{
    spindle_ptrs_t *spindle = spindle_get(0);
    return spindle && spindle->get_state && spindle->get_state(spindle).on;
}

static void box_lost (void)
{
    // While cutting from the SD card no lines come over the line; during a file upload checking and repeating are YMODEM's job
    if (!net_leads || realtime != protocol_enqueue_realtime_command || stream_is_file())
        return;
    keep(ASCII_CAN); // grblHAL drops the half line
    skip_line = true;
    if (state_get() & (STATE_CYCLE | STATE_JOG | STATE_HOLD) || torch_on()) {
        abort_job = true;
        grbl.enqueue_realtime_command(CMD_FEED_HOLD);
    }
    report_message("STS17: network line damaged", Message_Warning);
}

static void take (const uint8_t *p, uint_fast16_t n)
{
    while (n--) {
        uint8_t c = *p++;
        if (realtime(c))
            continue;
        if (skip_line)
            skip_line = c != '\n';
        else if (net_leads)
            keep(c);
    }
}

static void receive (void)
{
    static uint8_t box[DATA_MAX + 5];
    static uint_fast16_t n;
    static int next = -1;
    int c;

    while ((c = sts17_net_getc()) >= 0) {
        box[n++] = (uint8_t)c;
        // While looking for the start of a frame the bytes at hand are scanned again: a damaged length must not swallow the next frame too
        for (;;) {
            uint_fast16_t at = 0;
            while (at < n && box[at] != START)
                at++;
            if (at)
                memmove(box, box + at, n -= at);
            if (n < 3)
                break;
            uint_fast16_t len = box[2];
            if (len <= DATA_MAX && n < len + 5)
                break;
            if (len <= DATA_MAX && crc(box + 1, len + 2) == (uint16_t)(box[len + 3] << 8 | box[len + 4])) {
                bool lost = next >= 0 && next != box[1] && sts17_net_linked();
                next = (uint8_t)(box[1] + 1);
                heard = hal.get_elapsed_ticks();
                if (!heard)
                    heard = 1;
                if (lost)
                    box_lost();
                take(box + 3, len);
                n = 0;
                break;
            }
            memmove(box, box + 1, --n); // not intact
        }
    }
}

static int32_t get_char (void)
{
    receive();
    if (rx.tail == rx.head)
        return SERIAL_NO_DATA;
    uint8_t c = rx.data[rx.tail];
    rx.tail = BUFNEXT(rx.tail, rx);
    return c;
}

static bool net_enqueue (uint8_t c) { return realtime(c); }
static bool suspend (bool on) { return stream_rx_suspend(&rx, on); }
static bool no_disable (bool disable) { return !disable; }

static enqueue_realtime_command_ptr set_realtime (enqueue_realtime_command_ptr handler)
{
    enqueue_realtime_command_ptr old = realtime;
    if (handler)
        realtime = handler;
    return old;
}

// ---- Control ----

static void lead (bool to_net)
{
    // Writing to everyone in the list of connections (write_all) does not depend on the selection
    stream_write_ptr all = hal.stream.write_all;
    memcpy(&hal.stream, to_net ? &net : usb, offsetof(io_stream_t, report));
    hal.stream.write_all = all;
    hal.stream.set_enqueue_rt_handler(protocol_enqueue_realtime_command);
    hal.stream.reset_read_buffer(); // what it writes out of turn is not handled
    net_leads = to_net;
    usb_leads = !to_net;
    skip_line = false;
    if (grbl.on_stream_changed)
        grbl.on_stream_changed();
}

static void tell_net (void)
{
    if (realtime != protocol_enqueue_realtime_command)
        return; // a file is being uploaded
    if (mid_line)
        put(ASCII_EOL);
    put(usb_leads ? "[USB:1]" ASCII_EOL : "[USB:0]" ASCII_EOL);
}

// No reset before it has slowed down and stopped: the position would be lost
static void finish_abort (sys_state_t state)
{
    if (abort_job && (state == STATE_HOLD ? state_get_substate() == 0 : !(state & (STATE_CYCLE | STATE_JOG)))) {
        abort_job = false;
        grbl.enqueue_realtime_command(CMD_RESET);
    }
}

static void choose (sys_state_t state, bool torch, uint32_t now)
{
    static uint32_t busy_at = (uint32_t)-(int32_t)QUIET_MS; // chosen without waiting at start-up
    static bool greeted;
    bool want = !sts17_usb_up() && (net_leads || sts17_net_linked());

    if (!(state == STATE_IDLE || (state & (STATE_ALARM | STATE_ESTOP))) || torch || stream_is_file() || realtime != protocol_enqueue_realtime_command)
        busy_at = now;
    if (want == net_leads || now - busy_at < QUIET_MS)
        return;
    lead(want);
    tell_net();
    // Let a newly connected computer get to know the board from scratch. The network, too, learns from this that the board restarted: the welcome text had gone to USB
    if (!want || !greeted)
        grbl.report.init_message(hal.stream.write);
    greeted |= want;
}

static void watch (sys_state_t state, bool torch, uint32_t now)
{
    if (!net_leads || sts17_net_linked())
        orphan_since = 0;
    else {
        if (!orphan_since)
            orphan_since = now ? now : 1;
        if (state == STATE_JOG)
            grbl.enqueue_realtime_command(CMD_JOG_CANCEL);
        else if (!STS17_SENSOR && state == STATE_CYCLE && stream_is_file() && !torch && now - orphan_since > ORPHAN_MS) {
            grbl.enqueue_realtime_command(CMD_FEED_HOLD);
            report_message("STS17: network card silent, held after this part", Message_Warning);
        }
    }
}

void sts17_net_poll (void)
{
    static uint32_t beat_at;
    static bool linked_was;
    bool torch = torch_on();
    sys_state_t state = state_get();
    uint32_t now = hal.get_elapsed_ticks();

    if (!usb)
        return;
    receive();
    usb_leads = !net_leads && (usb_leads || sts17_usb_up());
    finish_abort(state);
    choose(state, torch, now);
    watch(state, torch, now);
    bool linked = sts17_net_linked();
    if (now - beat_at >= BEAT_MS || (linked && !linked_was)) { // a network card that has just started should know at once who is in control
        beat_at = now;
        tell_net();
    }
    linked_was = linked;
    if (tx_len) // a YMODEM answer is not a line
        flush();
}

void sts17_net_init (void)
{
    if (!(usb = stream_get_base()))
        return;

    net = (io_stream_t){
        .type = StreamType_Serial,
        .is_connected = sts17_net_linked,
        .get_rx_buffer_free = rx_free,
        .get_rx_buffer_count = rx_count,
        .read = get_char,
        .write = put,
        .write_n = put_n,
        .write_char = put_char,
        .enqueue_rt_command = net_enqueue,
        .reset_read_buffer = rx_flush,
        .cancel_read_buffer = rx_cancel,
        .suspend_read = suspend,
        .disable_rx = no_disable,
        .set_enqueue_rt_handler = set_realtime,
    };
    sts17_net_open();
    stream_connect(&net); // from now on the status report goes to both; control starts with USB
    lead(false);
    usb_leads = false; // until USB is seen to be up: a phone that was in control must keep it when the board restarts
}

// ---- Pins of the real board (my_machine_map.h) ----

#ifndef STS17_WIRES_ELSEWHERE

static const io_stream_t *uart;

static bool not_a_command (uint8_t c)
{
    (void)c;
    return false; // no byte is a grblHAL command before its frame is opened
}

void sts17_net_open (void)
{
    uart = stream_open_instance(0, 460800, not_a_command, "Net card");
    gpio_pull_up(UART_RX_PIN); // keep the line quiet while no card is fitted
}

int sts17_net_getc (void) { return uart ? uart->read() : -1; }
void sts17_net_put (const uint8_t *data, size_t len) { if (uart) uart->write_n(data, (uint16_t)len); }
bool sts17_usb_up (void) { return usb && usb->is_connected && usb->is_connected(); }

#endif
#endif // STS17_NET
