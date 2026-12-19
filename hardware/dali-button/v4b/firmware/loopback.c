#include "store.h"
#include <stdio.h>

enum { RX = 1, KEY = 2, POWER = 4, TX = 8, ACTIVE = 16 };
enum { FILTER_US = 24, POLL_US = 4000, ADC_US = 12000, CLOCK_US = 25000, FACTORY = 1650 };

typedef struct {
    Board board;
    unsigned boot, raw_at, read_at, resets;
    uint16_t mv;
    bool running, raw, predict, active;
} Circuit;

static void boot(Circuit *c, uint32_t now, bool powered) {
    if (!powered) {
        if (c->running) ++c->resets;
        c->running = false;
        return;
    }
    if (c->running) return;
    board_init(&c->board, now, false, 0x12345);
    c->running = true;
    c->raw = true;
    c->boot = c->raw_at = c->read_at = now;
    c->mv = 0;
    printf("boot,%u\n", now);
}

static void capture(Circuit *c, uint32_t t, bool high) {
    Board *b = &c->board;
    if (c->raw != high) {
        c->raw = high;
        c->raw_at = t;
    }
    if (b->high != high && t - c->raw_at >= FILTER_US)
        board_rx_edge(b, t, high);
    if (b->high == high) board_rx_idle(b, t);
}

static void inputs(Circuit *c, uint32_t t, const uint16_t *sample) {
    unsigned elapsed = t - c->boot;
    if (elapsed % ADC_US == 0) {
        c->mv = store_mv(sample[1], sample[2], FACTORY);
        c->read_at = t;
        printf("adc,%u,%u\n", t, c->mv);
    }
    store_apply(&c->board, elapsed >= CLOCK_US, c->mv, t - c->read_at, t);
    if (elapsed % POLL_US == 0)
        board_keys(&c->board, t, (sample[0] & KEY) != 0);
}

static void step(Circuit *c, uint32_t now, const uint16_t *sample) {
    Board *b = &c->board;
    bool high = c->predict ? !b->drive : (sample[0] & RX) != 0;
    bool low;
    uint32_t due;
    if (board_tx_compare(b, &due, &low) && now >= due)
        board_compare_done(b, due);
    capture(c, now, high);
    inputs(c, now, sample);
    board_run(b, now, high);
    c->active = b->tx.state != TX_IDLE && b->tx.state != TX_RECHARGE;
}

static void update(Circuit *c, uint32_t t, const uint16_t *sample) {
    Board *b = &c->board;
    bool before = b->drive, active = c->active;
    unsigned state = b->tx.state, frames = b->frames;
    boot(c, t, sample[0] & POWER);
    if (c->running) step(c, t, sample);
    else c->active = b->drive = false;
    if (before != b->drive) printf("drive,%u,%u\n", t, b->drive);
    if (active != c->active) printf("active,%u,%u\n", t, c->active);
    if (state != (unsigned)b->tx.state) printf("state,%u,%u\n", t, b->tx.state);
    if (b->frames > frames) printf("frame,%u,%u,%06x\n", t, b->rx.last.bits, b->rx.last.data);
    if (b->drive != !!(sample[0] & TX) || c->active != !!(sample[0] & ACTIVE))
        c->predict = true;
}

int main(void) {
    Circuit c = {0};
    uint16_t sample[3];
    for (unsigned t = 0; fread(sample, sizeof sample, 1, stdin) == 1; ++t)
        update(&c, t, sample);
    const Board *b = &c.board;
    printf("result,%u,%u,%u,%u,%u,%u,%u,%u,%u,%u\n", b->frames, b->rx.errors,
           b->tx.sent, b->tx.collisions, b->tx.recovered, b->tx.faults, b->tx.yielded,
           b->tx.dropped, c.resets, c.predict);
    return ferror(stdin) ? 1 : 0;
}
