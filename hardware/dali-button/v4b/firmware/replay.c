#include "wire.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef REPLAY_FILTER_US
#define REPLAY_FILTER_US 24
#endif

enum { KEY_DOWN_US = 24000, KEY_UP_US = 50000, KEY_SAMPLE_US = 4000, FILTER_US = REPLAY_FILTER_US };
static const unsigned seed = 0x12345;

static void report(const Board *b, unsigned now, bool drive_before, unsigned state_before, unsigned frames_before) {
    if (b->drive != drive_before) printf("drive,%u,%u\n", now, b->drive);
    if ((unsigned)b->tx.state != state_before) printf("state,%u,%u\n", now, b->tx.state);
    if (b->frames != frames_before) printf("frame,%u,%u,%06x\n", now, b->rx.last.bits, b->rx.last.data);
}

typedef struct {
    Board board;
    uint32_t raw_since, next;
    bool raw;
} Replay;

static void sample(Replay *r, uint32_t now, bool high, bool key) {
    Board *b = &r->board;
    if (high != r->raw) {
        r->raw = high;
        r->raw_since = now;
    }
    bool edge = high != b->high && now - r->raw_since >= FILTER_US;
    bool keys = now % KEY_SAMPLE_US == 0;
    if (!edge && !keys && now - r->next >= UINT32_C(0x80000000)) return;
    uint32_t edge_due;
    bool next_low;
    if (board_tx_compare(b, &edge_due, &next_low) && now - edge_due < UINT32_C(0x80000000))
        board_compare_done(b, edge_due);
    if (edge) board_rx_edge(b, now, high);
    if (high == b->high) board_rx_idle(b, now);
    if (keys) board_keys(b, now, key && now >= KEY_DOWN_US && now < KEY_UP_US);
    board_run(b, now, high);
    r->next = board_deadline(b, now);
}

int main(int argc, char **argv) {
    bool ideal = argc == 3 && strcmp(argv[1], "ideal") == 0;
    bool key = ideal || (argc == 3 && strcmp(argv[1], "tx") == 0);
    if (argc != 3 || (!key && strcmp(argv[1], "rx") != 0)) return 2;
    unsigned phase = (unsigned)strtoul(argv[2], NULL, 10);
    Replay replay = {.raw = true};
    Board *b = &replay.board;
    board_init(b, 0, true, seed);
    unsigned now = 0;
    for (int ch; (ch = getchar()) != EOF;) {
        if (ch != '0' && ch != '1') return 2;
        bool previous = b->drive;
        unsigned state = b->tx.state, frames = b->frames;
        sample(&replay, now, ch == '1' && (!ideal || !previous), key);
        report(b, now + phase, previous, state, frames);
        now += REPLAY_STEP_US;
    }
    printf("result,%u,%u,%u,%u,%u,%u,%u\n", b->frames, b->rx.errors, b->tx.sent,
           b->tx.collisions, b->tx.recovered, b->tx.faults, b->tx.yielded);
}
