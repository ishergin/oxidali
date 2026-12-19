#include "wire.h"

#ifndef BENCH_SHORT_ADDRESS
#define BENCH_SHORT_ADDRESS 0
#endif

_Static_assert(BENCH_SHORT_ADDRESS >= 0 && BENCH_SHORT_ADDRESS < 64, "short address 0–63");

enum {
    GLITCH_US = 24, TX_STOP_US = 2480,
    RX_HALF_MIN = 334, RX_HALF_MAX = 500,
    RX_DOUBLE_MIN = 667, RX_DOUBLE_MAX = 1000, RX_MAX_BITS = 32,
    BUS_DOWN_US = 45008, BREAK_US = 1296, RECOVERY_US = 4304,
    COLLISION_SHORT_MIN_US = 116, COLLISION_SHORT_MAX_US = 340,
    COLLISION_LONG_MIN_US = 492, COLLISION_LONG_MAX_US = 708,
    COLLISION_ACTIVE_TIMEOUT_US = 968, TX_ARM_US = 64, BUS_RECHECK_US = 32,
    NO_DEADLINE_US = 30000,
    SETTLE_MIN_US = 16600, SETTLE_SPAN_US = 800, ATTEMPT_LIMIT = 2,
    DEBOUNCE_US = 20000, MAX_SHORT_US = 400000, KEY_SCAN_US = 64,
    EVENT_DEVICE_INSTANCE = 0x8000,
    EVENT_SHORT_PRESS = 2, SHORT_ADDRESS_SHIFT = 17, INSTANCE_SHIFT = 10
};

static bool reached(uint32_t now, uint32_t deadline) {
    return now - deadline < UINT32_C(0x80000000);
}

static uint32_t delay(Board *b) {
    b->random ^= b->random << 13;
    b->random ^= b->random >> 17;
    b->random ^= b->random << 5;
    return SETTLE_MIN_US + (b->random & 1023u) * SETTLE_SPAN_US / 1024u;
}

void board_init(Board *b, uint32_t now, bool calibrated, uint32_t seed) {
    *b = (Board){.raw = true, .high = true, .raw_at = now, .edge_at = now,
                 .calibrated = calibrated, .supply_good = calibrated, .random = seed ? seed : 1};
    for (unsigned i = 0; i < KEY_COUNT; ++i) b->keys[i].changed = now;
}

static void queue_event(Board *b, unsigned key) {
    if (!b->calibrated || !b->supply_good || b->power_lost) return;
    if (b->pending == QUEUE_SIZE) {
        ++b->tx.dropped;
        return;
    }
    if (!b->pending) b->tx.settle = delay(b);
    b->queue[(b->head + b->pending) % QUEUE_SIZE] = key;
    ++b->pending;
}

static void key_step(Board *b, unsigned key, bool pressed, uint32_t now) {
    Key *k = &b->keys[key];
    if (pressed != k->raw) {
        k->raw = pressed;
        k->changed = now;
    }
    if (pressed && k->started && k->changed == k->pressed && now - k->pressed > MAX_SHORT_US)
        k->started = false;
    if (now - k->changed < DEBOUNCE_US) return;
    if (pressed != k->stable) {
        k->stable = pressed;
        if (pressed) {
            k->started = k->armed;
            k->pressed = k->changed;
        } else if (k->started && k->changed - k->pressed <= MAX_SHORT_US) {
            queue_event(b, key);
        }
    }
    if (!pressed) k->armed = true;
}

static bool update_line(Board *b, bool raw, uint32_t now) {
    if (raw != b->raw) {
        b->raw = raw;
        b->raw_at = now;
    }
    if (raw == b->high || now - b->raw_at < GLITCH_US) return false;
    b->high = raw;
    b->edge_width = b->raw_at - b->edge_at;
    b->edge_at = b->raw_at;
    return true;
}

static void rx_error(Receiver *rx) {
    rx->active = false;
    ++rx->errors;
}

static void rx_edge(Board *b, uint32_t idle) {
    Receiver *rx = &b->rx;
    uint32_t delta = b->edge_at - rx->changed;
    rx->changed = b->edge_at;
    if (!rx->active) {
        if (!b->high && idle >= RX_STOP_US) {
            rx->active = true;
            rx->own = b->tx.state == TX_BITS;
            rx->middle = false;
            rx->bits = 0;
            rx->count = 0;
        }
        return;
    }
    bool half = delta >= RX_HALF_MIN && delta <= RX_HALF_MAX;
    bool full = delta >= RX_DOUBLE_MIN && delta <= RX_DOUBLE_MAX;
    if ((!rx->middle && !half) || (rx->middle && !half && !full)) {
        rx_error(rx);
        return;
    }
    rx->middle = !rx->middle || full;
    if (!rx->middle) return;
    if ((rx->count == 0 && !b->high) || rx->count > RX_MAX_BITS) {
        rx_error(rx);
        return;
    }
    rx->bits = (rx->bits << 1) | b->high;
    ++rx->count;
}

static bool valid_length(unsigned bits) {
    return bits == 8 || bits == 16 || bits == 24 || bits == 32;
}

static void rx_timeout(Board *b, uint32_t elapsed, bool high) {
    Receiver *rx = &b->rx;
    if (!rx->active || elapsed < RX_STOP_US) return;
    rx->active = false;
    if (high && rx->count && valid_length(rx->count - 1)) {
        uint32_t mask = UINT32_MAX >> (RX_MAX_BITS + 1 - rx->count);
        if (!rx->own) {
            rx->last = (Frame){rx->bits & mask, rx->count - 1};
            ++b->frames;
        }
    } else {
        ++rx->errors;
    }
}

static void first_echo(Board *b, uint32_t at) {
    Transmitter *tx = &b->tx;
    if (tx->state != TX_BITS || tx->half || !b->drive || tx->first_echo) return;
    uint32_t started = tx->check_at - CHECK_US;
    uint32_t elapsed = at - started;
    if (elapsed > CHECK_US) return;
    int trim = (int)elapsed - ECHO_REFERENCE_US;
    if (trim < -EARLY_US) trim = -EARLY_US;
    if (trim > LATE_US) trim = LATE_US;
    tx->release_us = trim;
    tx->due = started + (uint32_t)(TX_HALF_US + trim);
    tx->first_echo = true;
}

void board_rx_edge(Board *b, uint32_t at, bool high) {
    if (high == b->high) return;
    if (!high) first_echo(b, at);
    uint32_t elapsed = at - b->edge_at;
    rx_timeout(b, elapsed, b->high);
    b->edge_width = elapsed;
    b->edge_at = at;
    b->raw = b->high = high;
    rx_edge(b, elapsed);
}

void board_rx_idle(Board *b, uint32_t now) {
    rx_timeout(b, now - b->edge_at, b->high);
}

static void pop_event(Board *b) {
    --b->pending;
    b->head = (b->head + 1) % QUEUE_SIZE;
    b->tx.settle = delay(b);
    b->tx.attempts = 0;
    b->tx.state = TX_IDLE;
    b->drive = false;
}

static void drive(Board *b, bool low, uint32_t now) {
    if (low == b->drive) return;
    b->drive = low;
    b->tx.check_at = now + CHECK_US;
}

static uint32_t event_frame(const Board *b) {
    return (1u << (START_AND_DATA_BITS - 1))
         | (BENCH_SHORT_ADDRESS << SHORT_ADDRESS_SHIFT)
         | EVENT_DEVICE_INSTANCE | (b->queue[b->head] << INSTANCE_SHIFT) | EVENT_SHORT_PRESS;
}

static void tx_start(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    tx->frame = event_frame(b);
    tx->half = 0;
    tx->state = TX_BITS;
    tx->release_us = 0;
    tx->first_echo = false;
    tx->due = now + TX_HALF_US;
    ++tx->attempts;
    b->rx.active = false;
    drive(b, true, now);
}

static void ordinary_retry(Board *b) {
    if (b->tx.attempts >= ATTEMPT_LIMIT) {
        ++b->tx.dropped;
        pop_event(b);
    } else {
        b->tx.state = TX_IDLE;
        b->tx.settle = delay(b);
    }
}

static bool short_destroy(uint32_t width) {
    return width >= COLLISION_SHORT_MIN_US && width <= COLLISION_SHORT_MAX_US;
}

static bool active_destroy(uint32_t width) {
    return short_destroy(width) || (width >= COLLISION_LONG_MIN_US && width <= COLLISION_LONG_MAX_US)
        || width >= COLLISION_ACTIVE_TIMEOUT_US;
}

static void start_break(Board *b, uint32_t now) {
    drive(b, true, now);
    b->tx.state = TX_BREAK;
    b->tx.due = now + BREAK_US;
}

static void yield_collision(Board *b) {
    ++b->tx.yielded;
    b->rx.own = false;
    ordinary_retry(b);
}

static void recessive_collision(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    ++tx->collisions;
    uint32_t released_at = tx->check_at - CHECK_US;
    if (reached(b->edge_at, released_at)) {
        if (short_destroy(b->edge_width)) start_break(b, now);
        else yield_collision(b);
    } else {
        tx->state = TX_VERIFY;
        tx->due = b->edge_at + COLLISION_ACTIVE_TIMEOUT_US;
    }
}

static void verify_collision(Board *b, uint32_t now) {
    if (b->high) {
        if (active_destroy(b->edge_width)) start_break(b, now);
        else yield_collision(b);
    } else if (reached(now, b->tx.due)) {
        start_break(b, now);
    }
}

static bool echo_matches(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    if (!reached(now, tx->check_at) || b->drive != b->high) return true;
    if (b->drive) {
        ++tx->faults;
        pop_event(b);
    } else {
        recessive_collision(b, now);
    }
    return false;
}

static bool slot_low(const Transmitter *tx, unsigned half) {
    if (half >= TX_HALVES) return false;
    bool value = (tx->frame >> (START_AND_DATA_BITS - 1u - half / 2)) & 1u;
    return value != (half % 2 != 0);
}

static void advance_half(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    if (++tx->half == TX_HALVES) {
        drive(b, false, now);
        tx->due = now + TX_STOP_US;
        tx->state = TX_STOP;
        return;
    }
    bool value = slot_low(tx, tx->half);
    drive(b, value, now);
    tx->due += (uint32_t)(TX_HALF_US + (value ? tx->release_us : -tx->release_us));
    if (tx->half + 1 < TX_HALVES && slot_low(tx, tx->half + 1) == value) {
        ++tx->half;
        tx->due += TX_HALF_US;
    }
}

static void advance_bits(Board *b, uint32_t now) {
    if (echo_matches(b, now) && reached(now, b->tx.due)) advance_half(b, now);
}

static void recover(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    if (!reached(now, tx->due)) return;
    if (tx->state == TX_BREAK) {
        drive(b, false, now);
        tx->due = now + CHECK_US;
        tx->state = TX_RELEASE;
    } else if (tx->attempts < ATTEMPT_LIMIT && b->high && b->raw) {
        tx->state = TX_RECOVERY;
    } else {
        ordinary_retry(b);
    }
}

static void arm(Board *b, uint32_t now) {
    b->tx.state = TX_ARM;
    b->tx.due = now + TX_ARM_US;
}

static void tx_step(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    switch (tx->state) {
    case TX_IDLE:
        if (b->raw && b->high && now - b->edge_at >= tx->settle) arm(b, now);
        break;
    case TX_ARM:
        if (!b->raw || !b->high) tx->state = TX_IDLE;
        else if (reached(now, tx->due)) tx_start(b, now);
        break;
    case TX_RECHARGE: break;
    case TX_VERIFY:
        verify_collision(b, now);
        break;
    case TX_BITS:
        advance_bits(b, now);
        break;
    case TX_STOP:
        if (echo_matches(b, now) && reached(now, tx->due)) {
            ++tx->sent;
            pop_event(b);
        }
        break;
    case TX_RECOVERY:
        if (!b->raw || !b->high) tx->state = TX_IDLE;
        else if (now - b->edge_at >= RECOVERY_US) {
            ++tx->recovered;
            tx_start(b, now);
        }
        break;
    case TX_BREAK:
    case TX_RELEASE:
        recover(b, now);
        break;
    }
}

static void power_step(Board *b, uint32_t now) {
    if (b->high) b->power_lost = false;
    if (b->high || b->power_lost || now - b->edge_at < BUS_DOWN_US) return;
    b->power_lost = true;
    ++b->power_losses;
    b->tx.dropped += b->pending;
    b->pending = 0;
    b->drive = false;
    b->tx.state = TX_IDLE;
    b->tx.attempts = 0;
    for (unsigned i = 0; i < KEY_COUNT; ++i) {
        b->keys[i].started = false;
        b->keys[i].armed = false;
    }
}

void board_step(Board *b, uint32_t now, bool raw, unsigned pressed_keys) {
    uint32_t previous_edge = b->edge_at;
    bool edge = update_line(b, raw, now);
    if (edge && !raw) first_echo(b, now);
    {
        uint32_t end = (edge || b->raw != b->high) ? b->raw_at : now;
        rx_timeout(b, end - previous_edge, b->high != edge);
        if (edge) rx_edge(b, b->edge_at - previous_edge);
    }
    board_run(b, now, raw);
    if (now % KEY_SCAN_US == 0) {
        unsigned i = (now / KEY_SCAN_US) % KEY_COUNT;
        key_step(b, i, (pressed_keys & (1u << i)) != 0, now);
    }
}

void board_keys(Board *b, uint32_t now, unsigned pressed) {
    for (unsigned i = 0; i < KEY_COUNT; ++i) key_step(b, i, (pressed & (1u << i)) != 0, now);
}

void board_defer_retry(Board *b, uint32_t until) {
    b->tx.state = TX_RECHARGE;
    b->tx.due = until;
    b->tx.settle = delay(b);
    b->supply_good = false;
    b->drive = false;
}

void board_supply(Board *b, bool calibrated, bool supply_good) {
    b->calibrated = calibrated;
    b->supply_good = supply_good;
    if (calibrated && supply_good) return;
    b->tx.dropped += b->pending;
    b->pending = 0;
    b->tx.attempts = 0;
    b->tx.state = TX_IDLE;
    b->drive = false;
}

void board_run(Board *b, uint32_t now, bool raw_high) {
    b->raw = raw_high;
    power_step(b, now);
    if (b->pending && b->calibrated && b->supply_good) tx_step(b, now);
}

static uint32_t sooner(uint32_t now, uint32_t a, uint32_t b) {
    if (reached(now, a) || reached(now, b)) return now;
    return a - now < b - now ? a : b;
}

uint32_t board_deadline(const Board *b, uint32_t now) {
    const Transmitter *tx = &b->tx;
    uint32_t next = now + NO_DEADLINE_US;
    if (b->rx.active) next = sooner(now, next, b->edge_at + RX_STOP_US);
    if (!b->high && !b->power_lost) next = sooner(now, next, b->edge_at + BUS_DOWN_US);
    if (!b->pending) return next;
    if (tx->state == TX_IDLE || tx->state == TX_RECOVERY) {
        if (!b->high) return next;
        uint32_t idle = tx->state == TX_RECOVERY ? RECOVERY_US : tx->settle;
        return sooner(now, next, b->raw ? b->edge_at + idle : now + BUS_RECHECK_US);
    }
    next = sooner(now, next, tx->due);
    if ((tx->state == TX_BITS || tx->state == TX_STOP) && !reached(now, tx->check_at))
        next = sooner(now, next, tx->check_at);
    return next;
}

bool board_tx_compare(const Board *b, uint32_t *when, bool *low) {
    if (b->tx.state != TX_BITS && b->tx.state != TX_BREAK) return false;
    *when = b->tx.due;
    *low = b->tx.state == TX_BITS && slot_low(&b->tx, b->tx.half + 1);
    return *low != b->drive;
}

void board_missed_edge(Board *b, uint32_t now, bool high) {
    b->rx.active = false;
    b->edge_at = now;
    b->raw = b->high = high;
    ++b->tx.faults;
    if (b->pending && b->tx.state != TX_IDLE) pop_event(b);
}

void board_echo_sync(Board *b, uint32_t at, uint32_t width, bool high) {
    b->rx.active = false;
    b->edge_at = at;
    b->edge_width = width;
    b->raw = b->high = high;
}

void board_compare_done(Board *b, uint32_t when) {
    if (b->tx.state == TX_BITS) advance_half(b, when);
    else if (b->tx.state == TX_BREAK) recover(b, when);
}

static void plan_transition(TxPlan *plan, unsigned *at, unsigned half) {
    if (plan->count) {
        plan->halves[plan->count - 1] = half - *at;
        plan->half_after[plan->count - 1] = half - 1;
    }
    *at = half;
    ++plan->count;
}

void board_tx_plan(const Board *b, TxPlan *plan) {
    uint32_t frame = event_frame(b);
    unsigned at = 0;
    bool previous_low = false;
    plan->count = 0;
    for (unsigned bit = 0; bit < START_AND_DATA_BITS; ++bit) {
        bool one = (frame >> (START_AND_DATA_BITS - 1u - bit)) & 1u;
        if (one != previous_low) plan_transition(plan, &at, 2 * bit);
        plan_transition(plan, &at, 2 * bit + 1);
        previous_low = !one;
    }
    if (previous_low) plan_transition(plan, &at, TX_HALVES);
    plan->halves[plan->count - 1] = TX_HALVES - at;
    plan->half_after[plan->count - 1] = previous_low ? TX_HALVES : TX_HALVES - 1;
}

void board_tx_sync(Board *b, unsigned half, uint32_t transition_at, uint32_t next_at, bool low) {
    b->tx.half = half;
    b->tx.due = next_at;
    b->tx.check_at = transition_at + CHECK_US;
    b->drive = low;
}
