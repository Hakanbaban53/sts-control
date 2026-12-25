/*
  sts_wires.c - connects the computer version of grblHAL to the virtual bench.

  The firmware itself (grblHAL core, settings in sts17_defaults.h, my_plugin.c) runs unchanged; only the
  "wires" are here: step and torch outputs go to the virtual bench, inputs such as the emergency stop come from it.

  STS_ESTOP=0|1 emergency stop at start-up, STS_SD=<folder> folder that stands in for the SD card.
  STS_NET=1 network card fitted: the third connection ('N') is its serial line, and it starts with the USB cable unplugged.
  Two connections (three with STS_NET) are opened to the local port in the environment variable STS_BENCH=<port>:
    1. first byte 'U': serial line, raw bytes.
    2. first byte 'K': wires, text line by line:
         to the bench   "s <us> <x> <x2> <y> <z> <torch>"  step counts (signed) and torch output, on the virtual clock
                  "k <line>"                         a serial line to the head card (sts17_head.c)
         to here        "i <name> <0|1>"                   estop, hold, start, xlim, ylim, ready, healthy (1 = pin high), usb (1 = plugged in)
                  "k <line>"                         a serial line from the head card
                  "t <us>"                           the head card has run up to this moment
                  "h <factor>"                       speed: 1 real time, 0 as fast as possible
*/

// Before the system headers: vfs.h uses the name st_mtime, which sys/stat.h turns into a macro
#include "mcu.h"
#include "driver.h"
#include "simulator.h"
#include "platform.h"
#include "grbl/hal.h"
#include "grbl/system.h"
#include "fs_posix.h"
#include "sts17_head.h"
#include "sts17_net.h"
#include "sdcard/fs_stream.h"

#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
typedef SOCKET sock_t;
#define WOULD_BLOCK() (WSAGetLastError() == WSAEWOULDBLOCK)
#else
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/socket.h>
#include <unistd.h>
typedef int sock_t;
#define WOULD_BLOCK() (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)
#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif
#endif
#ifdef _WIN32
#define MSG_NOSIGNAL 0
#endif

#define SAMPLE_US 1000u  // sampling interval while moving (virtual clock)
#define BEAT_US 20000u   // reported even if nothing changes: the bench's clock follows the firmware's

void sts17_plugin_init (void); // entry point of my_plugin.c (build.sh renames it)

static sock_t uart_fd = -1, wire_fd = -1, net_fd = -1;
static atomic_bool usb_up = true;
static int32_t steps[3];
static _Atomic uint32_t inputs; // control_signals_t; 1 = pin high
static uint32_t inputs_seen;
static uint64_t sampled_at;
static bool moved, torch_was;
static void (*pulse_start)(stepper_t *stepper);

// The head card runs on the bench: in fast mode the firmware goes at most this far ahead of it
#define HEAD_LAG_US 20000u
static atomic_bool head_ready, head_healthy;
static bool head_used;
static uint64_t head_at;
static char head_rx[256];
static _Atomic int head_in, head_out;

static uint64_t now_us (void) { return sim.masterclock / (F_CPU / 1000000); }

static sock_t connect_as (int port, char kind)
{
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons((uint16_t)port) };
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    sock_t s = socket(AF_INET, SOCK_STREAM, 0);
    int one = 1;
    if (connect(s, (struct sockaddr *)&a, sizeof(a)) != 0 || send(s, &kind, 1, 0) != 1) {
        fprintf(stderr, "could not connect to the virtual bench (port %d)\n", port);
        exit(3);
    }
    setsockopt(s, IPPROTO_TCP, TCP_NODELAY, (const char *)&one, sizeof(one));
#ifdef _WIN32
    u_long nb = 1;
    ioctlsocket(s, FIONBIO, &nb);
#else
    fcntl(s, F_SETFL, fcntl(s, F_GETFL, 0) | O_NONBLOCK);
#endif
    return s;
}

// If the bench has closed the firmware is done too: no process is left behind.
static void put_all (sock_t s, const char *d, int n)
{
    while (n > 0) {
        int k = (int)send(s, d, n, MSG_NOSIGNAL);
        if (k > 0) {
            d += k;
            n -= k;
        } else if (k < 0 && WOULD_BLOCK())
            platform_sleep(200);
        else
            _exit(0);
    }
}

static char wbuf[8192];
static int wlen;
static uint32_t wflushed;

static void wires_flush (void)
{
    if (wlen)
        put_all(wire_fd, wbuf, wlen);
    wlen = 0;
    wflushed = platform_ns();
}

static void sample (void)
{
    bool torch = gpio[SPINDLE_PORT].state.value & 1;
    if (wlen > (int)sizeof(wbuf) - 128)
        wires_flush();
    sampled_at = now_us();
    moved = false;
    torch_was = torch;
    // Both X motors hang on the same step line: here the two always move together
    wlen += snprintf(wbuf + wlen, sizeof(wbuf) - wlen, "s %llu %d %d %d %d %d\n", (unsigned long long)sampled_at,
                     (int)steps[0], (int)steps[0], (int)steps[1], (int)steps[2], torch);
}

void sts17_head_open (void) {}
bool sts17_head_pin_ready (void) { return head_ready; }
bool sts17_head_pin_healthy (void) { return head_healthy; }

int sts17_head_getc (void)
{
    if (head_out == head_in)
        return -1;
    int c = (uint8_t)head_rx[head_out];
    head_out = (head_out + 1) % (int)sizeof(head_rx);
    return c;
}

// Comes from the foreground, the wire thread sends it. A line that does not fit is lost: it can be lost on the real line too
static char head_tx[1024];
static _Atomic int head_tx_in, head_tx_out;
void sts17_head_puts (const char *s)
{
    int in = head_tx_in, room = (head_tx_out - in - 1 + (int)sizeof(head_tx)) % (int)sizeof(head_tx);
    if ((int)strlen(s) > room)
        return;
    for (; *s; s++) {
        head_tx[in] = *s;
        in = (in + 1) % (int)sizeof(head_tx);
    }
    head_tx_in = in; // the line becomes visible as a whole
}

// Line of the network card: read and written in the foreground
void sts17_net_open (void) {}
bool sts17_usb_up (void) { return usb_up; }

int sts17_net_getc (void)
{
    static uint8_t buf[1024];
    static int len, at;
    static uint32_t polled;

    if (net_fd == (sock_t)-1)
        return -1;
    if (at == len) {
        uint32_t t = platform_ns();
        if (t - polled < 200000u)
            return -1;
        polled = t;
        at = 0;
        len = (int)recv(net_fd, (char *)buf, sizeof(buf), 0);
        if (len == 0) { // the network card was removed
            net_fd = -1;
            return -1;
        }
        if (len < 0)
            len = 0;
        if (!len)
            return -1;
    }
    return buf[at++];
}

void sts17_net_put (const uint8_t *data, size_t len)
{
    if (net_fd != (sock_t)-1)
        send(net_fd, (const char *)data, (int)len, MSG_NOSIGNAL);
}

static void count_steps (stepper_t *stepper)
{
    pulse_start(stepper);
    for (int i = 0; i < 3; i++)
        if (stepper->step_out.bits & (1 << i)) {
            steps[i] += stepper->dir_out.bits & (1 << i) ? -1 : 1;
            moved = true;
        }
    if (now_us() - sampled_at >= SAMPLE_US)
        sample();
}

// mcu.c reads from here (patched by build.sh); -1: no data.
int sts_getchar (void)
{
    static uint8_t buf[4096];
    static int len, at;
    static uint32_t polled;

    if (!sim.on_byte || uart_fd == (sock_t)-1)
        return -1;
    if (at == len) {
        uint32_t t = platform_ns();
        if (t - polled < 200000u)
            return -1;
        polled = t;
        at = 0;
        len = (int)recv(uart_fd, (char *)buf, sizeof(buf), 0);
        if (len == 0 || (len < 0 && !WOULD_BLOCK()))
            _exit(0);
        if (len < 0)
            len = 0;
        if (!len)
            return -1;
    }
    return buf[at++];
}

static char ubuf[256];
static int ulen, uidle;

static void uart_flush (void)
{
    if (ulen)
        put_all(uart_fd, ubuf, ulen);
    ulen = 0;
}

// Lines go out in one piece; bytes without a line end (YMODEM answers) when the line falls silent.
static void uart_put (uint8_t c)
{
    ubuf[ulen++] = (char)c;
    uidle = 0;
    if (c == '\n' || ulen == sizeof(ubuf))
        uart_flush();
}

static void wire_command (char *l)
{
    char name[16];
    unsigned long long us;
    float v;
    if (sscanf(l, "t %llu", &us) == 1)
        head_at = us;
    else if (!strncmp(l, "k ", 2)) {
        for (l += 2; ; l++) {
            head_rx[head_in] = *l ? *l : '\n';
            head_in = (head_in + 1) % (int)sizeof(head_rx);
            if (!*l)
                break;
        }
    } else if (sscanf(l, "h %f", &v) == 1)
        args.speedup = v < 0.0f ? 0.0f : v;
    else if (sscanf(l, "i %15s %f", name, &v) == 2) {
        control_signals_t s = { .mask = (uint16_t)inputs };
        bool on = v != 0.0f;
        if (!strcmp(name, "estop")) s.e_stop = on;
        else if (!strcmp(name, "hold")) s.feed_hold = on;
        else if (!strcmp(name, "start")) s.cycle_start = on;
        else if (!strcmp(name, "usb")) usb_up = on;
        else if (!strcmp(name, "ready")) head_ready = on;
        else if (!strcmp(name, "healthy")) head_healthy = on;
        else if (!strcmp(name, "xlim")) mcu_gpio_in(&gpio[LIMITS_PORT0], on ? X_AXIS_BIT : 0, X_AXIS_BIT);
        else if (!strcmp(name, "ylim")) mcu_gpio_in(&gpio[LIMITS_PORT0], on ? Y_AXIS_BIT : 0, Y_AXIS_BIT);
        atomic_store(&inputs, s.mask);
    }
}

// Handles the lines that come from the bench.
static void wires_read (void)
{
    static char line[128];
    static int n;
    char in[256];

    int k = (int)recv(wire_fd, in, sizeof(in), 0);
    if (k == 0)
        _exit(0);
    for (int i = 0; i < k; i++) {
        if (in[i] == '\n') {
            line[n] = 0;
            n = 0;
            wire_command(line);
        } else if (n < (int)sizeof(line) - 1)
            line[n++] = in[i];
    }
}

// Called for every serial byte slot, on the hardware thread.
static void on_byte (void)
{
    static uint32_t polled;

    if (ulen && ++uidle > 2)
        uart_flush();

    uint32_t in_now = atomic_load(&inputs);
    if (in_now != inputs_seen) {
        inputs_seen = in_now;
        if (hal.control.interrupt_callback)
            hal.control.interrupt_callback(hal.control.get_state());
    }
    while (head_tx_out != head_tx_in) {
        static bool open_line;
        if (wlen > (int)sizeof(wbuf) - 128)
            wires_flush();
        if (!open_line) {
            memcpy(wbuf + wlen, "k ", 2);
            wlen += 2;
        }
        char c = head_tx[head_tx_out];
        wbuf[wlen++] = c;
        open_line = c != '\n';
        head_tx_out = (head_tx_out + 1) % (int)sizeof(head_tx);
        head_used = true;
    }
    uint64_t age = now_us() - sampled_at;
    if ((head_used && age >= SAMPLE_US) || (gpio[SPINDLE_PORT].state.value & 1) != torch_was || (moved && age >= SAMPLE_US) || age >= BEAT_US)
        sample();

    uint32_t t = platform_ns();
    if (t - wflushed > 2000000u || wlen > 1300)
        wires_flush();
    if (t - polled >= 1000000u) {
        polled = t;
        wires_read();
    }
    if (head_used && sampled_at > head_at + HEAD_LAG_US) {
        wires_flush();
        while (sampled_at > head_at + HEAD_LAG_US / 2) {
            wires_read();
            platform_sleep(50);
        }
    }
}

static control_signals_t get_control (void)
{
    control_signals_t s = { .mask = (uint16_t)atomic_load(&inputs) };
    s.mask ^= settings.control_invert.mask;
    s.limits_override = settings.control_invert.limits_override;
    return s;
}

// On the real board $FM mounts the SD card; here the folder in STS_SD is the SD card. Without a folder there is no card in.
static status_code_t mount_card (sys_state_t state, char *args)
{
    static bool mounted;
    const char *dir = getenv("STS_SD");
    (void)state; (void)args;
    if (!mounted)
        mounted = dir && fs_posix_mount("/", dir);
    return mounted ? Status_OK : Status_SDMountError;
}

void my_plugin_init (void)
{
    const char *port = getenv("STS_BENCH");

    extern const io_stream_t *serialInit (void);
    stream_connect(serialInit()); // unlike the one of the real board, this driver does not add the line to the list of connections
    sts17_plugin_init();
    if (!port)
        return; // without a bench: can be used with grblHAL_sim's own -p option

#ifdef _WIN32
    WSADATA w;
    WSAStartup(MAKEWORD(2, 2), &w);
#endif
    // STS_ESTOP=0: the emergency stop circuit is closed. If omitted it starts pressed, as with no wire connected (pin high)
    const char *estop = getenv("STS_ESTOP");
    control_signals_t s = { .e_stop = !(estop && *estop == '0'), .feed_hold = On, .cycle_start = On };
    atomic_store(&inputs, s.mask);
    inputs_seen = s.mask;
    uart_fd = connect_as(atoi(port), 'U');
    wire_fd = connect_as(atoi(port), 'K');
    if (getenv("STS_NET")) {
        net_fd = connect_as(atoi(port), 'N');
        usb_up = false;
    }

    static const sys_command_t list[] = { { "FM", mount_card, { .noargs = On }, { .str = "mount SD card" } } };
    static sys_commands_t commands = { .n_commands = 1, .commands = list };
    extern void fs_stream_init (void); // grblHAL does not declare this in its headers
    fs_stream_init();
    system_register_commands(&commands);

    hal.driver_version = "STS17 virtual";
    hal.signals_cap.e_stop = On;
    hal.signals_cap.reset = Off;
    hal.signals_cap.safety_door_ajar = Off;
    hal.signals_cap.feed_hold = hal.signals_cap.cycle_start = On;
    hal.control.get_state = get_control;
    pulse_start = hal.stepper.pulse_start;
    hal.stepper.pulse_start = count_steps;

    sim.baud_ticks = F_CPU / 460800; // the real board talks over USB, much faster than 115200
    sim.on_byte = on_byte;
    sim.putchar = uart_put;
}
