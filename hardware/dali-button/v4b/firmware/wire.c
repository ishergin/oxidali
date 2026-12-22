#include "wire.h"

#ifndef BENCH_SHORT_ADDRESS
#define BENCH_SHORT_ADDRESS 0
#endif

_Static_assert(BENCH_SHORT_ADDRESS >= 0 && BENCH_SHORT_ADDRESS < 64, "short address 0–63");

enum {
    GLITCH_US = 24, RX_PIN_CONFIRM_US = 32, TX_STOP_US = 2480,
    RX_HALF_MIN = 329, RX_HALF_MAX = 505,
    RX_DOUBLE_MIN = 662, RX_DOUBLE_MAX = 1005, RX_MAX_BITS = 32,
    BUS_DOWN_US = 45008, BREAK_US = 1296, RECOVERY_US = 4304,
    COLLISION_SHORT_MIN_US = 116, COLLISION_SHORT_MAX_US = 340,
    COLLISION_LONG_MIN_US = 492, COLLISION_LONG_MAX_US = 708,
    COLLISION_ACTIVE_TIMEOUT_US = 968, TX_ARM_US = 64, BUS_RECHECK_US = 32,
    NO_DEADLINE_US = 30000,
    SETTLE_MIN_US = 16600, SETTLE_SPAN_US = 800, ATTEMPT_LIMIT = 2,
    DEBOUNCE_US = 20000, MAX_SHORT_US = 400000, KEY_SCAN_US = 64,
    EVENT_DEVICE_INSTANCE = 0x8000,
    EVENT_SHORT_PRESS = 2, SHORT_ADDRESS_SHIFT = 17, INSTANCE_SHIFT = 10,
    BUS_FAILURE_US = 550000, ANSWER_FOREIGN = -2, QUIET_AFTER_POWER_US = 110000, ANSWER_LATEST_US = 12600, VIOLATION_US = 1600,
    RETRY_MIN_US = 4100, RETRY_SPAN_US = 400, EDGE_AHEAD_US = 100000
};

static bool reached(uint32_t now, uint32_t deadline) {
    return now - deadline < UINT32_C(0x80000000);
}

static uint32_t random_next(Board *b) {
    b->random ^= b->random << 13;
    b->random ^= b->random >> 17;
    b->random ^= b->random << 5;
    return b->random;
}

static uint32_t delay(Board *b) {
#if DB4B_DEVICE_PROFILE
    static const uint16_t minimum[] = {13700, 15100, 16600, 18100, 19800};
    static const uint16_t span[] = {700, 700, 800, 800, 800};
    unsigned index = b->next.priority ? b->next.priority - 1u : 0;
    return minimum[index] + (random_next(b) & 1023u) * span[index] / 1024u;
#else
    return SETTLE_MIN_US + (random_next(b) & 1023u) * SETTLE_SPAN_US / 1024u;
#endif
}

void board_init(Board *b, uint32_t now, bool calibrated, uint32_t seed) {
    *b = (Board){.raw = true, .high = true, .raw_at = now, .edge_at = now,
                 .calibrated = calibrated, .supply_good = calibrated, .random = seed ? seed : 1};
    for (unsigned i = 0; i < KEY_COUNT; ++i) b->keys[i].changed = now;
}

#if DB4B_DEVICE_PROFILE
enum { REPLY_TARGET_US = 8000, REPLY_LATEST_US = 10000, REPLY_BITS = 9 };

bool board_has_work(const Board *b) {
    return b->has_next || b->reply_pending || b->tx.state != TX_IDLE;
}

bool board_transmitting(const Board *b) {
    switch (b->tx.state) {
    case TX_IDLE:
    case TX_ARM:
    case TX_RECHARGE:
    case TX_ANSWER: return false;
    default: return true;
    }
}

static void discard_reply(Board *b) {
    if (b->reply_pending) ++b->replies_dropped;
    b->reply_pending = false;
    b->replying = false;
}

static void fetch_next(Board *b, uint32_t now) {
    ButtonTransmit next = {0};
    bool has_next = button_next(&b->core, now, &next);
    bool same = has_next && b->has_next && next.data == b->next.data && next.bits == b->next.bits
             && next.priority == b->next.priority;
    b->has_next = has_next;
    b->next = next;
    if (!same) b->tx.settle = delay(b);
    if (!same && b->tx.state == TX_ARM) b->tx.state = TX_IDLE;
}

static void refresh_next(Board *b, uint32_t now) {
    if (b->tx.state == TX_IDLE || b->tx.state == TX_ARM || b->tx.state == TX_RECHARGE) fetch_next(b, now);
}

static void report_outcome(Board *b, uint32_t now, bool sent, int32_t answer) {
    button_transmitted(&b->core, now, sent, answer);
    if (sent) b->tx.attempts = 0;
    else ++b->tx.dropped;
    b->has_next = false;
    b->drive = false;
    b->tx.state = TX_IDLE;
    fetch_next(b, now);
}

static void take_answer(Board *b, int32_t answer) {
    if (b->tx.state != TX_ANSWER || b->answered) return;
    b->answered = true;
    b->answer = answer;
}

static void reception_failed(Board *b) {
    button_reception_interrupted(&b->core);
    take_answer(b, BUTTON_VIOLATION);
}

static void process_command(Board *b, uint32_t end) {
    const Frame *frame = &b->rx.last;
    b->random += end;
    if (!b->random) b->random = 1;
    take_answer(b, frame->bits == 8 ? (int32_t)frame->data : ANSWER_FOREIGN);
    int32_t reply = button_receive(&b->core, frame->data, frame->bits, b->rx.start, end, random_next(b));
    refresh_next(b, end);
    if (reply == BUTTON_NO_REPLY) return;
    discard_reply(b);
    if (!b->supply_good || b->power_lost) {
        ++b->replies_dropped;
        return;
    }
    b->reply = reply;
    b->reply_at = end + REPLY_TARGET_US;
    b->reply_until = end + REPLY_LATEST_US;
    b->reply_pending = true;
}
#else
static void queue_event(Board *b, unsigned key) {
    if (!b->calibrated || !b->supply_good || b->power_lost) {
        ++b->tx.dropped;
        return;
    }
    if (b->pending == QUEUE_SIZE) {
        ++b->tx.dropped;
        return;
    }
    b->queue[(b->head + b->pending) % QUEUE_SIZE] = key;
    if (!b->pending) b->tx.settle = delay(b);
    ++b->pending;
}

static void key_step(Board *b, unsigned key, bool pressed, uint32_t now) {
    Key *k = &b->keys[key];
    if (!k->sampled) {
        *k = (Key){.raw = pressed, .stable = pressed, .armed = !pressed, .sampled = true, .changed = now};
        return;
    }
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
#endif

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
#if DB4B_DEVICE_PROFILE
            rx->start = b->edge_at;
#endif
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
#if DB4B_DEVICE_PROFILE
        reception_failed(b);
#endif
        return;
    }
    rx->middle = !rx->middle || full;
    if (!rx->middle) return;
    if ((rx->count == 0 && !b->high) || rx->count > RX_MAX_BITS) {
        rx_error(rx);
#if DB4B_DEVICE_PROFILE
        reception_failed(b);
#endif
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
#if DB4B_DEVICE_PROFILE
            process_command(b, rx->changed);
        } else if (rx->bits == b->tx.frame) {
            b->heard_itself = true;
#endif
        }
    } else {
        ++rx->errors;
#if DB4B_DEVICE_PROFILE
        reception_failed(b);
#endif
    }
}

static void first_echo(Board *b, uint32_t at) {
#if DB4B_DEVICE_PROFILE
    if (b->replying) return;
#endif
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

bool board_reconcile_level(Board *b, uint32_t now, bool high) {
    if (b->raw != high) {
        b->raw = high;
        b->raw_at = now;
    }
    if (high == b->high || now - b->raw_at < RX_PIN_CONFIRM_US) return false;
    board_missed_edge(b, now, high);
    return true;
}

static void finish_frame(Board *b, uint32_t now, bool sent) {
#if DB4B_DEVICE_PROFILE
    if (!b->replying) {
        report_outcome(b, now, sent, BUTTON_NO_REPLY);
        return;
    }
    b->replying = false;
    b->reply_pending = false;
#else
    (void)now;
    (void)sent;
    --b->pending;
    b->head = (b->head + 1) % QUEUE_SIZE;
    b->tx.settle = delay(b);
    b->tx.attempts = 0;
#endif
    b->tx.state = TX_IDLE;
    b->drive = false;
}

static void drive(Board *b, bool low, uint32_t now) {
    if (low == b->drive) return;
    b->drive = low;
    b->tx.check_at = now + CHECK_US;
}

#if DB4B_DEVICE_PROFILE
uint32_t board_plan_frame(const Board *b) {
    if (b->reply_pending) return (UINT32_C(1) << (REPLY_BITS - 1)) | ((uint32_t)b->reply & UINT8_MAX);
    return (UINT32_C(1) << b->next.bits) | b->next.data;
}

static unsigned tx_length(const Board *b) {
    return b->replying ? REPLY_BITS : b->next.bits + 1u;
}
#else
static uint32_t event_frame(const Board *b) {
    return (1u << (START_AND_DATA_BITS - 1))
         | (BENCH_SHORT_ADDRESS << SHORT_ADDRESS_SHIFT)
         | EVENT_DEVICE_INSTANCE | (b->queue[b->head] << INSTANCE_SHIFT) | EVENT_SHORT_PRESS;
}

static unsigned tx_length(const Board *b) {
    (void)b;
    return START_AND_DATA_BITS;
}
#endif

static void tx_start(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
#if DB4B_DEVICE_PROFILE
    b->replying = b->reply_pending;
    tx->frame = board_plan_frame(b);
    button_reception_interrupted(&b->core);
#else
    tx->frame = event_frame(b);
#endif
    tx->half = 0;
    tx->state = TX_BITS;
    tx->release_us = 0;
    tx->first_echo = false;
    tx->due = now + TX_HALF_US;
#if DB4B_DEVICE_PROFILE
    if (!b->replying)
#endif
        ++tx->attempts;
    b->rx.active = false;
    drive(b, true, now);
}

static void ordinary_retry(Board *b, uint32_t now) {
#if DB4B_DEVICE_PROFILE
    finish_frame(b, now, false);
#else
    if (b->tx.attempts >= ATTEMPT_LIMIT) {
        ++b->tx.dropped;
        finish_frame(b, now, false);
    } else {
        b->tx.state = TX_IDLE;
        b->tx.settle = delay(b);
    }
#endif
}

static bool short_destroy(uint32_t width) {
    return width >= COLLISION_SHORT_MIN_US && width <= COLLISION_SHORT_MAX_US;
}

static bool slot_low(const Board *b, unsigned half);

static unsigned release_half(const Board *b) {
    unsigned half = b->tx.half;
    if (half && !slot_low(b, half - 1)) --half;
    return half;
}

static bool midpoint(const Board *b, bool active) {
    unsigned half = release_half(b);
    if (active && half) {
        --half;
        if (half && slot_low(b, half - 1)) --half;
    }
    return (half & 1u) != 0;
}

static bool destroy_interval(const Board *b, uint32_t width, bool active) {
    if (short_destroy(width)) return true;
    if (!midpoint(b, active)) return active && width >= COLLISION_LONG_MIN_US;
    return (width >= COLLISION_LONG_MIN_US && width <= COLLISION_LONG_MAX_US)
        || (active && width >= COLLISION_ACTIVE_TIMEOUT_US);
}

static void start_break(Board *b, uint32_t now) {
    drive(b, true, now);
    b->tx.state = TX_BREAK;
    b->tx.due = now + BREAK_US;
}

static void yield_collision(Board *b, uint32_t now) {
    ++b->tx.yielded;
    b->rx.own = false;
    ordinary_retry(b, now);
}

static void recessive_collision(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    ++tx->collisions;
    uint32_t released_at = tx->check_at - CHECK_US;
    if (reached(b->edge_at, released_at)) {
        if (destroy_interval(b, b->edge_width, false)) start_break(b, now);
        else yield_collision(b, now);
    } else {
        tx->state = TX_VERIFY;
        unsigned timeout = midpoint(b, true) ? COLLISION_ACTIVE_TIMEOUT_US : COLLISION_LONG_MIN_US;
        tx->due = b->edge_at + timeout;
    }
}

static void verify_collision(Board *b, uint32_t now) {
    if (b->high) {
        if (destroy_interval(b, b->edge_width, true)) start_break(b, now);
        else yield_collision(b, now);
    } else if (reached(now, b->tx.due)) {
        start_break(b, now);
    }
}

static bool echo_matches(Board *b, uint32_t now) {
#if DB4B_DEVICE_PROFILE
    if (b->replying) return true;
#endif
    Transmitter *tx = &b->tx;
    if (!reached(now, tx->check_at) || b->drive != b->high) return true;
    if (b->drive) {
        ++tx->faults;
        finish_frame(b, now, false);
    } else {
        recessive_collision(b, now);
    }
    return false;
}

static bool slot_low(const Board *b, unsigned half) {
    unsigned length = tx_length(b);
    if (half >= length * 2) return false;
    bool value = (b->tx.frame >> (length - 1u - half / 2)) & 1u;
    return value != (half % 2 != 0);
}

static void advance_half(Board *b, uint32_t now) {
    Transmitter *tx = &b->tx;
    if (++tx->half == tx_length(b) * 2) {
        drive(b, false, now);
        tx->due = now + TX_STOP_US;
        tx->state = TX_STOP;
        return;
    }
    bool value = slot_low(b, tx->half);
    drive(b, value, now);
    tx->due += (uint32_t)(TX_HALF_US + (value ? tx->release_us : -tx->release_us));
    if (tx->half + 1 < tx_length(b) * 2 && slot_low(b, tx->half + 1) == value) {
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
#if DB4B_DEVICE_PROFILE
        report_outcome(b, now, false, BUTTON_NO_REPLY);
        if (!b->has_next) return;
        tx->settle = RETRY_MIN_US + (random_next(b) & 1023u) * RETRY_SPAN_US / 1024u;
#endif
        tx->state = TX_RECOVERY;
    } else {
        ordinary_retry(b, now);
    }
}

static uint32_t recovery_time(const Board *b) {
#if DB4B_DEVICE_PROFILE
    return b->tx.settle;
#else
    (void)b;
    return RECOVERY_US;
#endif
}

static void stopped(Board *b, uint32_t now) {
#if DB4B_DEVICE_PROFILE
    if (b->replying) {
        ++b->replies;
    } else {
        ++b->tx.sent;
        if (b->next.expects_answer) {
            b->answered = false;
            b->tx.state = TX_ANSWER;
            b->tx.due = b->edge_at + ANSWER_LATEST_US;
            return;
        }
    }
#else
    ++b->tx.sent;
#endif
    finish_frame(b, now, true);
}

#if DB4B_DEVICE_PROFILE
static void answer_step(Board *b, uint32_t now) {
    if (!b->answered && (b->rx.active || !reached(now, b->tx.due))) return;
    int32_t answer = b->answered ? b->answer : BUTTON_NO_REPLY;
    report_outcome(b, now, answer != ANSWER_FOREIGN, answer);
}

static void violation_step(Board *b, uint32_t now) {
    if (!reached(now, b->tx.due)) return;
    ++b->replies;
    finish_frame(b, now, true);
}

static void violate(Board *b, uint32_t now) {
    b->replying = true;
    button_reception_interrupted(&b->core);
    b->rx.active = false;
    b->tx.state = TX_VIOLATE;
    b->tx.due = now + VIOLATION_US;
    drive(b, true, now);
}
#endif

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
        if (echo_matches(b, now) && reached(now, tx->due)) stopped(b, now);
        break;
    case TX_RECOVERY:
        if (!b->raw || !b->high) {
            tx->settle = delay(b);
            tx->state = TX_IDLE;
        } else if (now - b->edge_at >= recovery_time(b)) {
            ++tx->recovered;
            tx_start(b, now);
        }
        break;
    case TX_BREAK:
    case TX_RELEASE:
        recover(b, now);
        break;
#if DB4B_DEVICE_PROFILE
    case TX_ANSWER: answer_step(b, now); break;
    case TX_VIOLATE: violation_step(b, now); break;
#else
    case TX_ANSWER:
    case TX_VIOLATE: break;
#endif
    }
}

#if DB4B_DEVICE_PROFILE
bool board_line_free(const Board *b, uint32_t now) {
    uint32_t idle = now - b->edge_at;
    return b->tx.state == TX_IDLE && !b->reply_pending && !b->drive && b->raw && b->high && !b->power_lost
        && idle >= RX_STOP_US && idle < UINT32_MAX - EDGE_AHEAD_US;
}

static void bus_returned(Board *b, uint32_t now) {
    b->quiet = true;
    b->quiet_until = b->edge_at + QUIET_AFTER_POWER_US;
    if (b->failed) button_power_cycle(&b->core, now, random_next(b));
    b->failed = false;
}

static void bus_lost(Board *b) {
    discard_reply(b);
    button_bus_down(&b->core);
    b->has_next = false;
}
#else
static void bus_lost(Board *b) {
    b->tx.dropped += b->pending;
    b->pending = 0;
    for (unsigned i = 0; i < KEY_COUNT; ++i) {
        b->keys[i].started = false;
        b->keys[i].armed = false;
    }
}
#endif

static void power_step(Board *b, uint32_t now) {
#if DB4B_DEVICE_PROFILE
    if (b->high && b->power_lost) bus_returned(b, now);
    if (b->power_lost && !b->high && now - b->edge_at >= BUS_FAILURE_US) b->failed = true;
    if (b->quiet && reached(now, b->quiet_until)) b->quiet = false;
#endif
    if (b->high) b->power_lost = false;
    if (b->high || b->power_lost || now - b->edge_at < BUS_DOWN_US) return;
    b->power_lost = true;
    ++b->power_losses;
    b->drive = false;
    b->tx.state = TX_IDLE;
    b->tx.attempts = 0;
    bus_lost(b);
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
#if DB4B_DEVICE_PROFILE
    if (now % KEY_SCAN_US == 0) board_keys(b, now, pressed_keys);
#else
    if (now % KEY_SCAN_US == 0) {
        unsigned i = (now / KEY_SCAN_US) % KEY_COUNT;
        key_step(b, i, (pressed_keys & (1u << i)) != 0, now);
    }
#endif
}

void board_keys(Board *b, uint32_t now, unsigned pressed) {
#if DB4B_DEVICE_PROFILE
    if (b->power_lost) return;
    button_inputs(&b->core, now, pressed);
    refresh_next(b, now);
#else
    for (unsigned i = 0; i < KEY_COUNT; ++i) key_step(b, i, (pressed & (1u << i)) != 0, now);
#endif
}

void board_defer_retry(Board *b, uint32_t until) {
    b->tx.state = TX_RECHARGE;
    b->tx.due = until;
    b->tx.settle = delay(b);
    b->supply_good = false;
    b->drive = false;
}

#if DB4B_DEVICE_PROFILE
void board_supply(Board *b, bool calibrated, bool supply_good) {
    b->calibrated = calibrated;
    b->supply_good = supply_good;
    if (!supply_good) discard_reply(b);
    if (!calibrated) button_reception_interrupted(&b->core);
    if ((calibrated || b->replying) && supply_good) return;
    if (b->tx.state == TX_IDLE) return;
    b->drive = false;
    b->tx.state = TX_IDLE;
    b->tx.settle = delay(b);
}

static bool run_reply(Board *b, uint32_t now) {
    if (!b->reply_pending || b->replying) return false;
    if (reached(now, b->reply_until)) {
        discard_reply(b);
        return false;
    }
    if (b->tx.state != TX_IDLE) return false;
    if (!reached(now, b->reply_at)) return true;
    if (b->reply == BUTTON_VIOLATION) violate(b, now);
    else tx_start(b, now);
    return true;
}
#else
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
#endif

void board_run(Board *b, uint32_t now, bool raw_high) {
    b->raw = raw_high;
    power_step(b, now);
#if DB4B_DEVICE_PROFILE
    if (!b->supply_good || b->persistence_busy || b->power_lost || b->quiet || run_reply(b, now)) return;
    if ((b->calibrated || b->replying) && board_has_work(b)) tx_step(b, now);
#else
    if (b->pending && b->calibrated && b->supply_good) tx_step(b, now);
#endif
}

static bool may_send(const Board *b) {
#if DB4B_DEVICE_PROFILE
    return b->supply_good && (b->calibrated || b->replying || b->reply_pending);
#else
    return b->supply_good && b->calibrated;
#endif
}

static uint32_t sooner(uint32_t now, uint32_t a, uint32_t b) {
    if (reached(now, a) || reached(now, b)) return now;
    return a - now < b - now ? a : b;
}

uint32_t board_deadline(const Board *b, uint32_t now) {
    const Transmitter *tx = &b->tx;
    uint32_t next = now + NO_DEADLINE_US;
    if (b->raw != b->high) next = sooner(now, next, b->raw_at + RX_PIN_CONFIRM_US);
    if (b->rx.active) next = sooner(now, next, b->edge_at + RX_STOP_US);
    if (!b->high && !b->power_lost) next = sooner(now, next, b->edge_at + BUS_DOWN_US);
#if DB4B_DEVICE_PROFILE
    if (!b->high && b->power_lost && !b->failed) next = sooner(now, next, b->edge_at + BUS_FAILURE_US);
    if (b->quiet) next = sooner(now, next, b->quiet_until);
    if ((b->persistence_busy || b->quiet) && tx->state == TX_IDLE) return next;
    if (!may_send(b)) return next;
    if (b->reply_pending && !b->replying && tx->state == TX_IDLE)
        return sooner(now, next, b->reply_at);
    if (!board_has_work(b)) return next;
#else
    if (!b->pending || !may_send(b)) return next;
#endif
    if (tx->state == TX_IDLE || tx->state == TX_RECOVERY) {
        if (!b->high) return next;
        uint32_t idle = tx->state == TX_RECOVERY ? recovery_time(b) : tx->settle;
        return sooner(now, next, b->raw ? b->edge_at + idle : now + BUS_RECHECK_US);
    }
    if (tx->state != TX_ANSWER || !b->rx.active) next = sooner(now, next, tx->due);
    if ((tx->state == TX_BITS || tx->state == TX_STOP) && !reached(now, tx->check_at))
        next = sooner(now, next, tx->check_at);
    return next;
}

bool board_tx_compare(const Board *b, uint32_t *when, bool *low) {
    if (b->tx.state != TX_BITS && b->tx.state != TX_BREAK && b->tx.state != TX_VIOLATE) return false;
    *when = b->tx.due;
    *low = b->tx.state == TX_BITS && slot_low(b, b->tx.half + 1);
    return *low != b->drive;
}

void board_missed_edge(Board *b, uint32_t now, bool high) {
    b->rx.active = false;
    b->edge_at = now;
    b->raw_at = now;
    b->edge_width = 0;
    b->raw = b->high = high;
    ++b->tx.faults;
#if DB4B_DEVICE_PROFILE
    bool sending = b->tx.state != TX_IDLE && b->tx.state != TX_ARM && b->tx.state != TX_RECHARGE;
    if (b->replying) {
        b->tx.state = TX_IDLE;
        b->drive = false;
    } else if (sending) {
        finish_frame(b, now, false);
    }
    discard_reply(b);
    button_reception_interrupted(&b->core);
#else
    if (b->pending && b->tx.state != TX_IDLE) finish_frame(b, now, false);
#endif
}

#if DB4B_DEVICE_PROFILE
void board_rx_adopt(Board *b, unsigned half, uint32_t start) {
    Receiver *rx = &b->rx;
    unsigned length = tx_length(b);
    rx->active = rx->own = true;
    rx->start = start;
    rx->changed = b->edge_at;
    rx->middle = half % 2u != 0;
    rx->count = (half + 1u) / 2u;
    rx->bits = b->tx.frame >> (length - rx->count);
}
#endif

void board_echo_sync(Board *b, uint32_t at, uint32_t width, bool high) {
    b->rx.active = false;
    b->edge_at = at;
    b->edge_width = width;
    b->raw = b->high = high;
}

void board_compare_done(Board *b, uint32_t when) {
    if (b->tx.state == TX_BITS) advance_half(b, when);
    else if (b->tx.state == TX_BREAK) recover(b, when);
#if DB4B_DEVICE_PROFILE
    else if (b->tx.state == TX_VIOLATE) violation_step(b, when);
#endif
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
#if DB4B_DEVICE_PROFILE
    uint32_t frame = board_plan_frame(b);
    unsigned length = b->reply_pending ? REPLY_BITS : b->next.bits + 1u;
#else
    uint32_t frame = event_frame(b);
    unsigned length = START_AND_DATA_BITS;
#endif
    unsigned at = 0;
    bool previous_low = false;
    plan->count = 0;
    for (unsigned bit = 0; bit < length; ++bit) {
        bool one = (frame >> (length - 1u - bit)) & 1u;
        if (one != previous_low) plan_transition(plan, &at, 2 * bit);
        plan_transition(plan, &at, 2 * bit + 1);
        previous_low = !one;
    }
    unsigned halves = length * 2;
    if (previous_low) plan_transition(plan, &at, halves);
    plan->halves[plan->count - 1] = halves - at;
    plan->half_after[plan->count - 1] = previous_low ? halves : halves - 1;
}

void board_tx_sync(Board *b, unsigned half, uint32_t transition_at, uint32_t next_at, bool low) {
    b->tx.half = half;
    b->tx.due = next_at;
    b->tx.check_at = transition_at + CHECK_US;
    b->drive = low;
}
