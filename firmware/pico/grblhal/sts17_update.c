/*
  sts17_update.c - receives the update package over the existing link (USB or the network card's cable) and writes it to the idle
  slot. Sending side: crates/sts-package/src/board.rs. The check is the same Rust code: firmware/pico/verify.

    $STSU=B              begin
    $STSU=H<hex>         header of the package (info and signature), piece by piece
    $STSU=D<at><hex>     piece of the software that starts at byte <at> (8 digits), in order
    $STSU=E              end: read back from memory and its digest checked
    $STSU=K              the next D and E are for the head card; [STSU:NONE] if it is not fitted, the part is skipped
    $STSU=R              try the new version (the board restarts, and so does the head card)
    $STSU=O              the version on trial works, make it permanent; answered with [STSU:DONE]

  Passed on to the head card over the serial line between them (crates/sts-head/src/update.rs); only the digest of a package whose signature passed is sent.
  Works only while the machine is idle and the torch off. The reason for a refusal is written in a [STSU:...] line before "error:95".
*/

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "driver.h"
#include "grbl/hal.h"
#include "grbl/state_machine.h"
#include "sts17_head.h"
#include "sts17_update.h"

#define STATUS_UPDATE ((status_code_t)95)
#define HEAD_MAX 2124 // sts-package HEAD_MAX

typedef struct {
    uint32_t len; // 0: not in the package
    uint8_t sha256[32];
} part_t;

typedef struct {
    char version[25];
    part_t main_card, head_card;
} package_t; // Package in firmware/pico/verify

extern int32_t sts_check (const uint8_t *head, size_t len, bool sale, package_t *out);
extern bool sts_digest_matches (const uint8_t *data, size_t len, const uint8_t *want);

static uint8_t *head;       // allocated only during an update
static uint32_t head_len, received;
static package_t package;
static part_t *part;        // the part being received: package.main_card or package.head_card
static bool accepted, verified, head_card;
static uint8_t page[STS17_PAGE];

static status_code_t refuse (const char *why)
{
    hal.stream.write("[STSU:");
    hal.stream.write(why);
    hal.stream.write("]" ASCII_EOL);

    return STATUS_UPDATE;
}

// Passes it on to the head card; if refused, reports the reason as "HEAD ...".
static status_code_t ask_head (const char *command, uint32_t expect)
{
    char why[24];
    const char *r = sts17_head_ask(command, expect);

    if (r == NULL)
        return Status_OK;
    snprintf(why, sizeof(why), "HEAD %s", r);

    return refuse(why);
}

static int32_t hex_digit (char c)
{
    return c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1;
}

// Reads the bytes in a text; -1 if it is damaged or does not fit.
static int32_t hex_bytes (const char *s, uint8_t *out, uint32_t max)
{
    uint32_t n = 0;

    while (*s) {
        int32_t hi = hex_digit(s[0]), lo = hi < 0 ? -1 : hex_digit(s[1]);
        if (lo < 0 || n >= max)
            return -1;
        out[n++] = (uint8_t)(hi << 4 | lo);
        s += 2;
    }

    return (int32_t)n;
}

static status_code_t begin (void)
{
    if (sts17_slot_size() == 0)
        return refuse("SLOT"); // the board was not set up with two slots: it must be flashed once over USB
    if (head == NULL && (head = malloc(HEAD_MAX)) == NULL)
        return refuse("MEMORY");
    head_len = received = 0;
    accepted = verified = head_card = false;
    part = &package.main_card;

    return Status_OK;
}

static status_code_t add_head (const char *args)
{
    static const char *const why[] = { "PACKAGE", "SIGNATURE", "MODEL", "BOARD", "KIND", "OLD" };
    int32_t n = head && !accepted ? hex_bytes(args, head + head_len, HEAD_MAX - head_len) : -1;

    if (n < 0)
        return refuse("PACKAGE");
    head_len += (uint32_t)n;

    int32_t r = sts_check(head, head_len, STS17_SALE, &package);
    if (r < 0)
        return refuse(why[-r - 1]);
    if (r == 1) {
        if (part->len > sts17_slot_size())
            return refuse("SLOT");
        accepted = true;
    }

    return Status_OK;
}

// The next part is the head card's.
static status_code_t begin_head_card (void)
{
    char s[2 + 8 + 64 + 25];
    int n;

    if (!verified || package.head_card.len == 0)
        return refuse("PACKAGE");
    if (!sts17_head_fitted()) {
        hal.stream.write("[STSU:NONE]" ASCII_EOL);
        return Status_OK;
    }
    head_card = true;
    verified = false;
    received = 0;
    part = &package.head_card;
    n = snprintf(s, sizeof(s), "B%08lx", (unsigned long)part->len);
    for (uint_fast8_t i = 0; i < 32; i++)
        n += snprintf(s + n, sizeof(s) - n, "%02x", part->sha256[i]);
    strcpy(s + n, package.version);

    return ask_head(s, 0);
}

static status_code_t add_data (const char *args)
{
    uint8_t at[4], data[112]; // this much also fits a line of the head card (sts-head link.rs MAX)
    char where[9];

    if (strlen(args) < 8)
        return refuse("COMMAND");
    memcpy(where, args, 8);
    where[8] = '\0';
    int32_t n = hex_bytes(args + 8, data, sizeof(data));
    if (hex_bytes(where, at, 4) != 4 || n <= 0)
        return refuse("COMMAND");
    if (!accepted)
        return refuse("PACKAGE");
    if (((uint32_t)at[0] << 24 | (uint32_t)at[1] << 16 | (uint32_t)at[2] << 8 | at[3]) != received || received + (uint32_t)n > part->len)
        return refuse("ORDER");

    if (head_card) {
        char s[2 + 8 + 2 * sizeof(data)] = "D";
        memcpy(s + 1, args, 8 + 2 * (size_t)n); // hex_bytes has checked the length; the rest is zeros
        status_code_t r = ask_head(s, received + (uint32_t)n);
        if (r == Status_OK)
            received += (uint32_t)n;
        return r;
    }

    for (int32_t i = 0; i < n; i++) {
        page[received % STS17_PAGE] = data[i];
        received++;
        if (received % STS17_PAGE == 0 || received == part->len) {
            uint32_t used = (received - 1) % STS17_PAGE + 1;
            memset(page + used, 0xFF, STS17_PAGE - used);
            sts17_slot_write((received - 1) / STS17_PAGE * STS17_PAGE, page);
        }
    }

    return Status_OK;
}

static status_code_t update_command (sys_state_t state, char *args)
{
    spindle_ptrs_t *spindle = spindle_get(0);

    if (args == NULL || *args == '\0')
        return Status_InvalidStatement;
    if (state != STATE_IDLE || (spindle && spindle->get_state && spindle->get_state(spindle).on))
        return refuse("BUSY");

    switch (*args++) {
        case 'B':
            return begin();
        case 'H':
            return add_head(args);
        case 'D':
            return add_data(args);
        case 'E':
            free(head);
            head = NULL;
            if (!accepted || received != part->len)
                return refuse("PACKAGE");
            if (head_card) {
                status_code_t r = ask_head("E", received);
                verified = r == Status_OK;
                return r;
            }
            verified = sts_digest_matches(sts17_slot_data(), part->len, part->sha256);
            return verified ? Status_OK : refuse("DIGEST");
        case 'K':
            return begin_head_card();
        case 'R': {
            if (!verified)
                return refuse("PACKAGE");
            status_code_t r = head_card ? ask_head("R", received) : Status_OK;
            if (r == Status_OK)
                sts17_slot_try(package.version);
            return r;
        }
        case 'O': {
            status_code_t r = sts17_head_version() && strcmp(sts17_head_version(), "-") ? ask_head("O", 0) : Status_OK;
            if (r != Status_OK)
                return r;
            if (!sts17_slot_keep())
                return refuse("MEMORY");
            hal.stream.write("[STSU:DONE]" ASCII_EOL);
            return Status_OK;
        }
    }

    return refuse("COMMAND");
}

void sts17_update_init (void)
{
    static const sys_command_t list[] = {
        { "STSU", update_command, {}, { .str = "$STSU=... - STS17 update package" } }
    };
    static sys_commands_t commands = { .n_commands = sizeof(list) / sizeof(sys_command_t), .commands = list };

    system_register_commands(&commands);
}
