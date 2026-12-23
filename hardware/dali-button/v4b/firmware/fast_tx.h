#ifndef DB4B_FAST_TX_H
#define DB4B_FAST_TX_H

#include "wire.h"

typedef struct { uint16_t half, twice, check, reference, early, late; } FastTiming;

typedef struct {
    TxPlan plan;
    uint16_t interval[TX_PLAN_EDGES];
    uint16_t at, before, next, window, reference, early, late, edge, previous;
    int16_t trim[2];
    unsigned done, echoes;
    bool echoed;
} FastTx;

static inline void fast_tx_load(FastTx *f, const FastTiming *t) {
    for (unsigned i = 0; i < f->plan.count; ++i) f->interval[i] = f->plan.halves[i] == 1 ? t->half : t->twice;
    f->window = t->check;
    f->reference = t->reference;
    f->early = t->early;
    f->late = t->late;
}

static inline void fast_tx_begin(FastTx *f, uint16_t start) {
    f->done = f->echoes = 0;
    f->at = f->before = f->next = f->edge = f->previous = start;
    f->trim[0] = f->trim[1] = 0;
    f->echoed = false;
}

static inline bool fast_tx_low(const FastTx *f) {
    return f->done % 2 == 0;
}

static inline bool fast_tx_last(const FastTx *f) {
    return f->done + 1 >= f->plan.count;
}

static inline bool fast_tx_echo(FastTx *f, uint16_t edge) {
    uint16_t since = (uint16_t)(edge - f->at);
    if (f->echoed || since > f->window) return false;
    f->echoed = true;
    f->previous = f->edge;
    f->edge = edge;
    ++f->echoes;
    if (!f->done) {
        int trim = (int)since - f->reference;
        if (trim < -(int)f->early) trim = -(int)f->early;
        if (trim > (int)f->late) trim = f->late;
        f->trim[0] = (int16_t)trim;
        f->trim[1] = (int16_t)-trim;
    }
    f->next = (uint16_t)(f->at + f->interval[f->done] + f->trim[f->done % 2]);
    return true;
}

#if DB4B_DEVICE_PROFILE
static inline uint16_t fast_reply_next(FastTx *f) {
    f->echoed = true;
    return f->next = (uint16_t)(f->at + f->interval[f->done] + f->trim[f->done % 2]);
}

static inline bool fast_reply_adjust(FastTx *f, uint16_t edge, uint16_t now) {
    if (f->done || f->echoes || (uint16_t)(edge - f->at) > f->window) return false;
    if ((uint16_t)(now - f->at) > f->interval[0] / 2) return false;
    f->echoed = false;
    return fast_tx_echo(f, edge);
}
#endif

static inline bool fast_tx_fired(FastTx *f) {
    if (!f->echoed) return false;
    f->before = f->at;
    f->at = f->next;
    ++f->done;
    f->echoed = false;
    return true;
}

static inline bool fast_tx_echo_high(const FastTx *f) {
    return f->echoes % 2 == 0;
}

static inline bool fast_tx_ahead(uint16_t target, uint16_t counter) {
    return (int16_t)(uint16_t)(target - counter) > 0;
}

#endif
