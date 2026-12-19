#include "capture.h"

enum { CLOCK_SCALE_BITS = 16, CLOCK_SCALE_MASK = 65535, CLOCK_SCALE_US = 62500 };

static uint32_t micros(Listener *l, uint32_t ticks) {
    uint32_t delta = ticks - l->ticks;
    uint32_t part = (delta & CLOCK_SCALE_MASK) * CLOCK_SCALE_US + l->remainder;
    l->micros += (delta >> CLOCK_SCALE_BITS) * CLOCK_SCALE_US + (part >> CLOCK_SCALE_BITS);
    l->remainder = part & CLOCK_SCALE_MASK;
    l->ticks = ticks;
    return l->micros;
}

void listener_init(Listener *l, bool initial_high) {
    *l = (Listener){0};
    board_init(&l->board, 0, false, 0);
    l->board.high = initial_high;
}

void listener_record(Listener *l, unsigned before, uint32_t us) {
    if (l->board.frames == before) return;
    l->history[l->written % CAPTURE_COUNT] = (CaptureRecord){us, l->board.rx.last};
    if (l->written >= CAPTURE_COUNT || l->overwritten) ++l->overwritten;
    ++l->written;
}

void listener_edge(Listener *l, uint32_t ticks, bool high) {
    unsigned before = l->board.frames;
    uint32_t us = micros(l, ticks);
    board_rx_edge(&l->board, us, high);
    listener_record(l, before, us);
}

void listener_idle(Listener *l, uint32_t ticks) {
    unsigned before = l->board.frames;
    uint32_t us = micros(l, ticks);
    board_rx_idle(&l->board, us);
    listener_record(l, before, us);
}

void listener_overrun(Listener *l, uint32_t ticks, bool high) {
    l->board.rx.active = false;
    l->board.edge_at = micros(l, ticks);
    l->board.high = high;
    ++l->overruns;
}
