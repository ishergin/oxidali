#include "store.h"
#include "fast_tx.h"
#include "app_hw.h"
#include <stdio.h>
#include <stdlib.h>

enum { RX = 1, KEY = 2, POWER = 4, TX = 8, ACTIVE = 16 };
enum { POLL_US = 4000 };

void replay_init(StoreAdc *a);
bool replay_service(StoreAdc *a, uint32_t now, const uint16_t *sample, uint16_t *mv);

typedef struct {
    Board board;
    StoreAdc adc;
    AppClock clock;
    FastTx fast;
    uint32_t tick, capture;
    unsigned planned, reference_us;
    unsigned boot, stable, read_at, resets;
    uint16_t mv;
    bool running, predict, active;
} Circuit;

static void boot(Circuit *c, uint32_t now, bool powered) {
    if (!powered) {
        if (c->running) ++c->resets;
        c->running = false;
        return;
    }
    if (c->running) return;
    board_init(&c->board, now, false, 0x12345);
    clock_init(&c->clock);
    replay_init(&c->adc);
    c->running = true;
    c->clock.us = now;
    c->stable = 0;
    c->capture = 16;
    c->boot = c->read_at = now;
    c->mv = 0;
    printf("boot,%u\n", now);
}

static void begin_plan(Circuit *c, uint32_t t) {
    const AppClock *k = &c->clock;
    FastTiming timing = {clock_ticks(k, TX_HALF_US), clock_ticks(k, 2 * TX_HALF_US),
                         clock_ticks(k, CHECK_US), clock_echo_reference(k),
                         clock_ticks(k, EARLY_US), clock_ticks(k, LATE_US)};
    board_tx_plan(&c->board, &c->fast.plan);
    fast_tx_load(&c->fast, &timing);
    c->tick = clock_raw(k, t);
    fast_tx_begin(&c->fast, (uint16_t)c->tick);
}

static void echo(Circuit *c, bool high) {
    Board *b = &c->board;
    FastTx *f = &c->fast;
    if (b->tx.state != TX_BITS || b->drive == high || fast_tx_last(f)) return;
    if (!fast_tx_echo(f, (uint16_t)c->capture)) return;
    c->tick += (uint16_t)(f->next - f->at);
    b->tx.due = clock_us(&c->clock, c->tick);
    ++c->planned;
}

static void capture(Circuit *c, uint32_t t, bool high) {
    Board *b = &c->board;
    uint64_t end = (uint64_t)(t - c->boot + 1) * MSI_NOMINAL_SPAN * 512;
    if ((uint64_t)c->capture * 1000000 < end) {
        c->stable = b->high == high ? 0 : c->stable + 1;
        if (c->stable == 6) {
            board_rx_edge(b, t, high);
            echo(c, high);
            printf("capture,%u,%u\n", t, high);
            c->stable = 0;
        }
        c->capture += 16;
    }
    if (b->high == high) board_rx_idle(b, t);
}

static void inputs(Circuit *c, uint32_t t, const uint16_t *sample) {
    unsigned elapsed = t - c->boot;
    if (replay_service(&c->adc, elapsed, sample, &c->mv)) {
        c->read_at = t;
        printf("adc,%u,%u\n", t, c->mv);
    }
    store_apply(&c->board, elapsed >= c->reference_us, c->mv, t - c->read_at, t);
    if (elapsed % POLL_US == 0)
        board_keys(&c->board, t, (sample[0] & KEY) != 0);
}

static void step(Circuit *c, uint32_t now, const uint16_t *sample) {
    Board *b = &c->board;
    bool high = c->predict ? !b->drive : (sample[0] & RX) != 0;
    bool low;
    uint32_t due;
    if (board_tx_compare(b, &due, &low) && now >= due) {
        if (b->tx.state == TX_BITS && !fast_tx_fired(&c->fast)) {
            fprintf(stderr, "Missing compare plan at %u", now);
            exit(2);
        }
        board_compare_done(b, due);
    }
    capture(c, now, high);
    inputs(c, now, sample);
    bool transmitting = b->tx.state == TX_BITS;
    board_run(b, now, high);
    if (!transmitting && b->tx.state == TX_BITS) begin_plan(c, now);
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

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    char *end;
    unsigned long delay = strtoul(argv[1], &end, 10);
    if (*end || delay == 0 || delay > UINT32_MAX) return 2;
    Circuit c = {.reference_us = (uint32_t)delay};
    uint16_t sample[3];
    size_t got;
    unsigned t = 0;
    while ((got = fread(sample, 1, sizeof sample, stdin)) == sizeof sample)
        update(&c, t++, sample);
    if (got || !t) return 2;
    const Board *b = &c.board;
    printf("planned,%u,%u\n", c.boot, c.planned);
    printf("result,%u,%u,%u,%u,%u,%u,%u,%u,%u,%u\n", b->frames, b->rx.errors,
           b->tx.sent, b->tx.collisions, b->tx.recovered, b->tx.faults, b->tx.yielded,
           b->tx.dropped, c.resets, c.predict);
    return ferror(stdin) ? 1 : 0;
}
