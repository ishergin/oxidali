#include "capture.h"
#include "app_hw.h"
#include "fast_tx.h"
#include "store.h"
#include <assert.h>
#include <stdio.h>

#ifndef BENCH_SHORT_ADDRESS
#define BENCH_SHORT_ADDRESS 0
#endif

enum { STEP = 8, HALF = 416, END = 140000, KEY_START = 24000, KEY_END = 60000 };
enum { KEY_EVENT = 0x008002 | BENCH_SHORT_ADDRESS << 17, KEY_COUNT_ALL = 4, TX_START = 1000, ARM_US = 64,
       TICK_WRAP = 65536, ECHO_DELAYS_US = 70, NS_PER_US = 1000, REFERENCE_INTERVAL_NS = 1953125,
       FOREIGN_HALF_US = 332, FRAME_STOP_US = 2400, SETTLE_MIN_US = 16600, BREAK_RELEASE_AT = 5000,
       RECOVERY_FRAME_AFTER_US = 3000, RECHARGE_MV = 5610, RECHARGED_MV = 6000, STORE_AGE_US = 50 };
typedef struct {
    Board board;
    unsigned now, first_low, break_start, break_end, retry_start;
    unsigned fall_delay, rise_delay, echo_at;
    bool echo, desired_echo;
} Fixture;

static void init(Fixture *f) {
    *f = (Fixture){.echo = true, .desired_echo = true, .fall_delay = 8, .rise_delay = 16};
    board_init(&f->board, 0, true, 0x12345);
}

static bool level(unsigned now, unsigned start, uint32_t word, unsigned bits, unsigned half) {
    if (now < start || now - start >= (bits + 1) * 2 * half) return true;
    unsigned slot = (now - start) / half;
    bool value;
    if (slot < 2) value = true;
    else value = (word >> (bits - slot / 2)) & 1u;
    return value == (slot % 2 != 0);
}

static void advance(Fixture *f, bool foreign, unsigned keys) {
    if (f->echo_at == f->now) f->echo = f->desired_echo;
    bool old = f->board.drive;
    TxState previous = f->board.tx.state;
    board_step(&f->board, f->now, f->echo && foreign, keys);
    if (!old && f->board.drive && !f->first_low) f->first_low = f->now;
    if (f->break_end && previous != TX_BITS && f->board.tx.state == TX_BITS) f->retry_start = f->now;
    if (previous != TX_BREAK && f->board.tx.state == TX_BREAK) f->break_start = f->now;
    if (previous == TX_BREAK && f->board.tx.state != TX_BREAK) f->break_end = f->now;
    if (old != f->board.drive) {
        f->desired_echo = !f->board.drive;
        f->echo_at = f->now + (f->desired_echo ? f->rise_delay : f->fall_delay);
    }
    f->now += STEP;
}

static void forward_capture(unsigned bits, unsigned half, unsigned phase, uint32_t data) {
    Fixture f;
    init(&f);
    for (; f.now < 45000;) advance(&f, level(f.now, 4096 + phase, data, bits, half), 0);
    assert(f.board.frames == 1 && f.board.rx.last.bits == bits && f.board.rx.last.data == data);
}

static void rejects_injected_noise(void) {
    Fixture f;
    init(&f);
    for (; f.now < 50000;) {
        bool high = level(f.now, 4096, 0x3512, 16, HALF);
        if ((f.now >= 5104 && f.now < 5120)) high = !high;
        if (f.now >= 25000 && f.now < 25800) high = false;
        advance(&f, high, 0);
    }
    assert(f.board.frames == 1 && f.board.rx.last.data == 0x3512);
    assert(f.board.rx.errors >= 1);
}

static void stop_boundary(void) {
    Fixture f;
    init(&f);
    unsigned first = 4096, second = first + 18 * HALF + 2400;
    for (; f.now < 40000;) {
        bool a = level(f.now, first, 0x56, 8, HALF);
        bool b = level(f.now, second, 0x5a, 8, HALF);
        advance(&f, a && b, 0);
    }
    assert(f.board.frames == 2 && f.board.rx.last.data == 0x5a);
}

static void keys_wait_for_master(unsigned fall_delay, unsigned rise_delay) {
    Fixture f, observer;
    init(&f);
    init(&observer);
    f.fall_delay = fall_delay;
    f.rise_delay = rise_delay;
    unsigned prior = 0, seen = 0;
    for (; f.now < 260000;) {
        bool foreign = level(f.now, 72000, 0x01a0, 16, HALF);
        bool keys = f.now >= KEY_START && f.now < KEY_END;
        advance(&observer, !f.board.drive && foreign, 0);
        advance(&f, foreign, keys ? 15 : 0);
        if (observer.board.frames == prior || observer.board.rx.last.bits != 24) continue;
        prior = observer.board.frames;
        unsigned event = observer.board.rx.last.data;
        unsigned key = (event >> 10) & 3;
        assert((event & ~0xc00u) == KEY_EVENT && !(seen & (1u << key)));
        seen |= 1u << key;
    }
    assert(f.first_low >= 72000 + 17 * 2 * HALF - HALF + 16300);
    assert(f.first_low <= 72000 + 17 * 2 * HALF + 17700);
    assert(f.board.frames == 1 && f.board.tx.sent == 4 && observer.board.frames == 5);
    assert(seen == 15);
}

static void collision_retry(bool lasting, bool drive_fault) {
    Fixture f, observer;
    init(&f);
    init(&observer);
    if (drive_fault) f.fall_delay = 800;
    for (; f.now < END;) {
        bool peer = f.first_low && f.now >= f.first_low + HALF + HALF / 2
            && f.now < f.first_low + (lasting ? 4200 : 1450);
        bool keys = f.now >= KEY_START && f.now < KEY_END;
        advance(&observer, !f.board.drive && !peer, 0);
        advance(&f, !peer, keys);
    }
    assert(f.first_low);
    if (drive_fault) {
        assert(f.board.tx.faults == 1 && f.board.tx.sent == 0 && f.break_start == 0);
        return;
    }
    assert(f.board.tx.collisions == 1 && f.board.tx.sent == 1);
    assert(f.break_end - f.break_start >= 1200 && f.break_end - f.break_start <= 1400);
    assert(f.board.tx.recovered == (unsigned)!lasting);
    if (!lasting) {
        unsigned idle = f.retry_start - f.break_end - f.rise_delay;
        assert(idle >= 4000 && idle <= 4600);
    }
    assert(observer.board.frames == 1 && observer.board.rx.last.data == KEY_EVENT);
}

static void two_masters_share_a_bus(unsigned second_key) {
    Fixture a, b, observer;
    init(&a);
    init(&b);
    init(&observer);
    unsigned captured = 0, events = 0;
    for (; a.now < 210000;) {
        bool foreign = level(a.now, 72000, 0x01a0, 16, HALF);
        bool keys = a.now >= KEY_START && a.now < KEY_END;
        bool a_low = a.board.drive, b_low = b.board.drive;
        advance(&observer, foreign && !a_low && !b_low, 0);
        advance(&a, foreign && !b_low, keys ? 1 : 0);
        advance(&b, foreign && !a_low, keys ? 1u << second_key : 0);
        if (captured != observer.board.frames) {
            captured = observer.board.frames;
            Frame last = observer.board.rx.last;
            if (last.bits == 24) {
                assert(last.data == KEY_EVENT || last.data == (KEY_EVENT | (second_key << 10)));
                events |= 1u << ((last.data >> 10) & 3);
            }
        }
    }
    assert(a.first_low == b.first_low && a.first_low > 72000);
    unsigned differences = second_key != 0;
    assert(a.board.tx.collisions + b.board.tx.collisions == differences);
    assert(a.board.tx.yielded + b.board.tx.yielded == differences);
    assert(a.break_start == 0 && b.break_start == 0);
    assert(a.board.tx.sent == 1 && b.board.tx.sent == 1);
    assert(observer.board.frames == 2 + differences && observer.board.rx.last.bits == 24);
    assert(events == (1u | (1u << second_key)));
}

static void power_and_clock(void) {
    Fixture f;
    init(&f);
    for (; f.now < END;) {
        bool high = f.now >= 65000;
        advance(&f, high, f.now >= KEY_START && f.now < KEY_END);
    }
    assert(!f.first_low && f.board.power_losses == 1);
    init(&f);
    board_init(&f.board, 0, false, 3);
    for (; f.now < END;) advance(&f, true, f.now >= KEY_START && f.now < KEY_END);
    assert(!f.first_low);
}

static void timer_wrap(void) {
    Fixture f;
    init(&f);
    f.now = UINT32_MAX - 4991;
    board_init(&f.board, f.now, true, 5);
    for (unsigned offset = 0; offset < END; offset += STEP)
        advance(&f, level(offset, 4800, 0x5a, 8, HALF), 0);
    assert(f.board.frames == 1 && f.board.rx.last.data == 0x5a);
}

static uint32_t capture_ticks(unsigned us) {
    return (us * UINT32_C(16384) + 7812) / 15625;
}

static void captured_frame(Listener *listener, uint32_t base, unsigned bits, uint32_t word) {
    unsigned end = (bits + 1) * 2 * HALF;
    bool previous = true;
    for (unsigned t = 0; t <= end; t += HALF) {
        bool high = level(t, 0, word, bits, HALF);
        if (high != previous) listener_edge(listener, base + capture_ticks(t), high);
        previous = high;
    }
    listener_idle(listener, base + capture_ticks(end) + CAPTURE_STOP_TICKS);
}

static void capture_history_and_resync(void) {
    Listener listener;
    listener_init(&listener, true);
    uint32_t base = UINT32_MAX - 17000;
    listener.ticks = base - capture_ticks(4000);
    for (unsigned i = 0; i < CAPTURE_COUNT + 3; ++i) {
        captured_frame(&listener, base, 24, 0x008000u + i);
        base += capture_ticks(30000);
    }
    assert(listener.written == CAPTURE_COUNT + 3 && listener.overwritten == 3);
    assert(listener.history[2].frame.bits == 24 && listener.history[2].frame.data == 0x8022);
    listener_edge(&listener, base, false);
    listener_overrun(&listener, base + 20, true);
    listener_idle(&listener, base + CAPTURE_STOP_TICKS + 20);
    assert(listener.overruns == 1 && listener.written == CAPTURE_COUNT + 3);
    captured_frame(&listener, base + capture_ticks(4000), 16, 0x01A0);
    assert(listener.history[3].frame.bits == 16 && listener.history[3].frame.data == 0x01A0);
}

static void scheduled_power_gate(void) {
    Board b;
    board_init(&b, 0, false, 1);
    board_supply(&b, true, true);
    board_keys(&b, 20000, 0);
    board_keys(&b, 24000, 1);
    board_keys(&b, 45000, 1);
    board_keys(&b, 55000, 0);
    board_keys(&b, 76000, 0);
    board_run(&b, 76000, true);
    assert(b.tx.state == TX_ARM && !b.drive);
    board_rx_edge(&b, 76016, false);
    board_run(&b, 76016, false);
    assert(b.tx.state == TX_IDLE && !b.drive && b.pending == 1);
    board_rx_edge(&b, 76700, true);
    uint32_t now = board_deadline(&b, 76700);
    board_run(&b, now, true);
    now = board_deadline(&b, now);
    board_run(&b, now, true);
    uint32_t compare;
    bool low;
    assert(b.drive && board_tx_compare(&b, &compare, &low) && !low && compare - now == 417);
    board_supply(&b, true, false);
    assert(!b.drive && !b.pending && b.tx.dropped == 1);
}

static void adaptive_release(void) {
    for (unsigned delay = 17; delay <= 64; ++delay) {
        Board b;
        board_init(&b, 0, true, 1);
        b.pending = 1;
        uint32_t start = UINT32_MAX - 20;
        board_run(&b, start - 64, true);
        board_run(&b, start, true);
        assert(b.tx.state == TX_BITS && b.drive);
        board_rx_edge(&b, start + delay, false);
        uint32_t due;
        bool low;
        assert(board_tx_compare(&b, &due, &low) && !low);
        unsigned width = delay < 29 ? 414 : delay > 58 ? 443 : 385 + delay;
        assert(due - start == width);
        board_compare_done(&b, due);
        assert(board_tx_compare(&b, &due, &low) && low && due - start == 1251);
    }
}

static void recharge_before_retry(void) {
    Board b;
    board_init(&b, 0, true, 1);
    b.pending = b.tx.attempts = 1;
    b.tx.state = TX_RECOVERY;
    uint32_t start = UINT32_MAX - 100;
    assert(!store_apply(&b, true, 6200, 900, start));
    assert(b.tx.state == TX_RECHARGE && !b.drive && b.pending == 1);
    assert(!store_apply(&b, true, 6200, 2900, start + 2000));
    assert(store_apply(&b, true, 6300, 100, start + 10000));
    assert(b.tx.state == TX_IDLE && b.pending == 1 && b.tx.settle >= 16600);
    b.tx.state = TX_RECOVERY;
    assert(!store_apply(&b, true, 5800, 1, start));
    assert(!store_apply(&b, true, 6300, 1, start + STORE_RECHARGE_US));
    assert(!b.pending && b.tx.dropped == 1);
}

static void recharge_arbitration(void) {
    Board b;
    board_init(&b, 0, true, 1);
    b.pending = b.tx.attempts = 1;
    b.tx.state = TX_RECOVERY;
    assert(!store_apply(&b, true, 5610, 10, 1000));
    for (uint32_t t = 2000; t < 44000; t += 1000) {
        assert(!store_apply(&b, true, 5999, 50, t));
        board_run(&b, t, true);
        assert(b.pending && !b.drive && b.tx.state == TX_RECHARGE);
    }
    board_rx_edge(&b, 44000, false);
    assert(store_apply(&b, true, 6000, 50, 44000));
    board_run(&b, 44000, false);
    assert(b.pending && !b.drive && b.tx.state == TX_IDLE);
    board_rx_edge(&b, 44417, true);
    board_run(&b, 50000, true);
    assert(b.tx.state == TX_IDLE && !b.drive);
    board_run(&b, 62000, true);
    assert(b.tx.state == TX_ARM && !b.drive);
    board_run(&b, 62064, true);
    assert(b.tx.state == TX_BITS && b.drive && b.tx.attempts == 2);
}

static void store_during_frame(void) {
    Board b;
    board_init(&b, 0, true, 1);
    b.pending = 1;
    board_run(&b, 18000, true);
    assert(b.tx.state == TX_ARM && !b.drive);
    board_supply(&b, true, store_ready(b.tx.state, 5999, 500));
    board_run(&b, 18064, true);
    assert(!b.drive && b.tx.state == TX_IDLE && b.tx.dropped == 1);
    assert(store_ready(TX_ARM, 6500, 19999) && !store_ready(TX_ARM, 6500, 20000));
    assert(store_ready(TX_RECOVERY, 7200, 0) && !store_ready(TX_RECOVERY, 7199, 0));
    assert(!store_ready(TX_IDLE, 5999, 0) && !store_ready(TX_ARM, 5999, 0));
    assert(store_ready(TX_BITS, 5600, 0) && store_ready(TX_STOP, 5600, 0));
    assert(store_ready(TX_BREAK, 5600, 0) && store_ready(TX_RELEASE, 5600, 0));
    assert(store_ready(TX_VERIFY, 5600, 0) && !store_ready(TX_VERIFY, 4949, 0));
}

static void monitor_and_clock(void) {
    assert(store_mv(744, 1500, 1650) == 6595);
    assert(!store_mv(744, 0, 1650) && !store_mv(4095, 1500, 1650));
    assert(store_ready(TX_IDLE, 6000, 0) && !store_ready(TX_IDLE, 5999, 0));
    assert(store_ready(TX_BITS, 4950, 0) && !store_ready(TX_BITS, 4949, 0));
    assert(!store_ready(TX_BITS, 7000, STORE_FRESH_US));
    assert(store_ready(TX_BITS, 21499, 0) && !store_ready(TX_BITS, 21500, 0));
    assert(store_ready(TX_IDLE, 20999, 0) && !store_ready(TX_IDLE, 21000, 0));
    assert(!store_ready(TX_IDLE, 0, 0) && !store_ready(TX_BITS, 25000, 0));
    assert(!store_mv(4000, 1500, 1650));
    AppClock clock;
    clock_init(&clock);
    clock.raw = UINT32_MAX - 300;
    clock.us = 200;
    uint32_t raw = clock_raw(&clock, 616);
    uint32_t wrapped = (uint32_t)(416ull * MSI_NOMINAL_SPAN * NS_PER_US / REFERENCE_INTERVAL_NS) - 301u;
    assert(raw - wrapped + 1u <= 2u && (clock_us(&clock, raw) == 615 || clock_us(&clock, raw) == 616));
    uint32_t us = clock_us(&clock, raw);
    clock_rebase(&clock, raw, 8000);
    assert(clock_us(&clock, raw) == us);
    assert(clock_us(&clock, clock_raw(&clock, us + 416)) >= us + 415);
}

static void expired_reference_stays_expired(void) {
    Reference ref = {.last = UINT32_MAX - 100, .span = MSI_NOMINAL_SPAN};
    reference_expire(&ref, ref.last + CLOCK_STALE_US - 1);
    assert(ref.span == MSI_NOMINAL_SPAN);
    reference_expire(&ref, ref.last + CLOCK_STALE_US);
    assert(!ref.span);
    reference_expire(&ref, ref.last + 1);
    assert(!ref.span);
    ref.last += 20;
    ref.span = MSI_NOMINAL_SPAN;
    reference_expire(&ref, ref.last + 1);
    assert(ref.span == MSI_NOMINAL_SPAN);
}

static void timer_echo_reference(void) {
    const unsigned spans[] = {7400, MSI_NOMINAL_SPAN, 8800};
    const uint16_t expected[] = {118, 121, 124};
    for (unsigned i = 0; i < sizeof(spans) / sizeof(spans[0]); ++i) {
        AppClock clock;
        clock_init(&clock);
        clock_rebase(&clock, 0, spans[i]);
        assert(clock_echo_reference(&clock) == expected[i]);
        FastTiming timing = {clock_ticks(&clock, TX_HALF_US), clock_ticks(&clock, 2 * TX_HALF_US),
            clock_ticks(&clock, CHECK_US), clock_echo_reference(&clock),
            clock_ticks(&clock, EARLY_US), clock_ticks(&clock, LATE_US)};
        FastTx fast = {.plan = {.halves = {1}, .count = 1}};
        fast_tx_load(&fast, &timing);
        for (int phase = -8; phase <= 8; ++phase) {
            fast_tx_begin(&fast, 1000);
            assert(fast_tx_echo(&fast, 1000 + expected[i] + phase));
            assert(fast.trim[0] == phase && fast.trim[1] == -phase);
            assert(fast.next == 1000 + timing.half + phase);
        }
    }
}

static void early_keys(void) {
    Board b;
    board_init(&b, 0, false, 1);
    board_keys(&b, 0, 2);
    board_keys(&b, 4000, 3);
    board_keys(&b, 24000, 3);
    board_keys(&b, 36000, 0);
    board_keys(&b, 56000, 0);
    assert(!b.pending && b.tx.dropped == 1);
    board_supply(&b, true, true);
    board_keys(&b, 60000, 3);
    board_keys(&b, 80000, 3);
    board_keys(&b, 100000, 0);
    board_keys(&b, 120000, 0);
    assert(b.pending == 2 && b.tx.dropped == 1);
    board_init(&b, 0, true, 1);
    board_keys(&b, 0, 0);
    board_keys(&b, 4000, 1);
    board_keys(&b, 24000, 1);
    board_keys(&b, 36000, 0);
    board_keys(&b, 56000, 0);
    assert(b.pending == 1);
}

static void start_frame(Board *b, unsigned key) {
    board_init(b, 0, true, 1);
    b->queue[b->head] = key;
    b->pending = 1;
    board_run(b, TX_START - ARM_US, true);
    board_run(b, TX_START, true);
    assert(b->tx.state == TX_BITS && b->drive);
}

static void destroyed_active_start_bit(void) {
    Board b;
    start_frame(&b, 0);
    board_rx_edge(&b, TX_START + 32, false);
    uint32_t release;
    bool low;
    assert(board_tx_compare(&b, &release, &low) && !low);
    board_compare_done(&b, release);
    board_run(&b, release + CHECK_US, false);
    assert(b.tx.state == TX_VERIFY);
    board_run(&b, TX_START + 32 + 492, false);
    assert(b.tx.state == TX_BREAK && b.drive);
}

static const FastTiming microsecond_timing = {TX_HALF_US, 2 * TX_HALF_US, CHECK_US, ECHO_REFERENCE_US,
                                              EARLY_US, LATE_US};

static void plan_follows_wire(unsigned key) {
    Board b;
    start_frame(&b, key);
    TxPlan plan;
    board_tx_plan(&b, &plan);
    assert(plan.count >= 2 && plan.count <= TX_PLAN_EDGES);
    unsigned at = 0;
    assert(b.tx.half == plan.half_after[0]);
    for (unsigned i = 0; i + 1 < plan.count; ++i) {
        uint32_t due;
        bool low;
        assert(plan.halves[i] == 1 || plan.halves[i] == 2);
        at += plan.halves[i];
        assert(board_tx_compare(&b, &due, &low) && low == (i % 2 != 0));
        assert(due - TX_START == at * TX_HALF_US);
        board_compare_done(&b, due);
        assert(b.tx.half == plan.half_after[i + 1]);
    }
    at += plan.halves[plan.count - 1];
    assert(at == TX_HALVES && b.tx.state == TX_STOP && !b.drive && plan.count % 2 == 0);
}

static void fast_schedule_matches_wire(unsigned key, unsigned delay) {
    Board b;
    start_frame(&b, key);
    FastTx fast;
    board_tx_plan(&b, &fast.plan);
    fast_tx_load(&fast, &microsecond_timing);
    fast_tx_begin(&fast, TX_START);
    bool high = true;
    for (unsigned i = 0; i + 1 < fast.plan.count; ++i) {
        uint16_t edge = (uint16_t)(fast.at + delay);
        assert(fast_tx_low(&fast) == (i % 2 == 0) && !fast_tx_last(&fast));
        assert(fast_tx_echo(&fast, edge) == (delay <= CHECK_US));
        if (delay > CHECK_US) return;
        board_rx_edge(&b, edge, !high);
        high = !high;
        assert(fast.echoes == i + 1 && fast_tx_echo_high(&fast) == high && fast.edge == edge);
        uint32_t due;
        bool low;
        assert(board_tx_compare(&b, &due, &low) && (uint16_t)due == fast.next);
        board_compare_done(&b, due);
        assert(fast_tx_fired(&fast) && fast.at == (uint16_t)due && fast.done == i + 1);
    }
    assert(fast_tx_last(&fast) && b.tx.state == TX_STOP);
}

static void fast_rejects_without_echo(void) {
    Board b;
    start_frame(&b, 0);
    FastTx fast;
    board_tx_plan(&b, &fast.plan);
    fast_tx_load(&fast, &microsecond_timing);
    fast_tx_begin(&fast, UINT16_MAX - 10);
    assert(!fast_tx_fired(&fast) && fast.done == 0);
    assert(fast_tx_echo(&fast, (uint16_t)(UINT16_MAX - 10 + ECHO_REFERENCE_US)));
    assert(fast.trim[0] == 0 && fast.next == (uint16_t)(UINT16_MAX - 10 + TX_HALF_US));
    assert(!fast_tx_echo(&fast, (uint16_t)(UINT16_MAX - 10 + ECHO_REFERENCE_US + 1)));
    fast_tx_begin(&fast, 100);
    assert(fast_tx_echo(&fast, 100));
    assert(fast.trim[0] == -EARLY_US && fast.trim[1] == EARLY_US);
    fast_tx_begin(&fast, 100);
    assert(fast_tx_echo(&fast, 100 + CHECK_US) && fast.trim[0] == LATE_US);
    fast_tx_begin(&fast, 100);
    assert(!fast_tx_echo(&fast, 100 + CHECK_US + 1) && !fast.echoed && fast.echoes == 0);
}

static void compare_ahead_of_counter(void) {
    assert(fast_tx_ahead(10, 0) && !fast_tx_ahead(0, 0) && !fast_tx_ahead(0, 10));
    assert(fast_tx_ahead(5, TICK_WRAP - 5) && !fast_tx_ahead(TICK_WRAP - 5, 5));
    assert(fast_tx_ahead(INT16_MAX, 0) && !fast_tx_ahead((uint16_t)(INT16_MAX + 1), 0));
}

static void sync_hands_frame_back(void) {
    Board b;
    start_frame(&b, 1);
    board_tx_sync(&b, 7, 5000, 5417, false);
    assert(b.tx.half == 7 && b.tx.due == 5417 && b.tx.check_at == 5000 + CHECK_US && !b.drive);
    board_echo_sync(&b, 5020, 417, true);
    assert(b.edge_at == 5020 && b.edge_width == 417 && b.high && b.raw && !b.rx.active);
    uint32_t due;
    bool low;
    assert(board_tx_compare(&b, &due, &low) == (low != b.drive) && due == 5417);
}

static bool foreign_high(uint32_t data, unsigned bits, unsigned slot) {
    if (slot >= 2 * (bits + 1)) return true;
    bool one = slot < 2 || ((data >> (bits - slot / 2)) & 1u);
    return one == (slot % 2 != 0);
}

static void quantized_frame(unsigned span, unsigned half_ns, unsigned phase, uint32_t data, unsigned bits) {
    Board b;
    AppClock clock;
    board_init(&b, 0, true, 1);
    clock_init(&clock);
    clock_rebase(&clock, 0, span);
    bool high = true;
    for (unsigned slot = 0; slot <= 2 * (bits + 1); ++slot) {
        bool next = foreign_high(data, bits, slot);
        if (next == high) continue;
        uint64_t numerator = ((uint64_t)5000000 + slot * (uint64_t)half_ns) * span;
        uint32_t tick = (numerator + REFERENCE_INTERVAL_NS - 1) / REFERENCE_INTERVAL_NS + phase;
        tick = ((tick + 15) / 16 + 5) * 16;
        board_rx_edge(&b, clock_us(&clock, tick), next);
        high = next;
    }
    board_rx_idle(&b, b.edge_at + FRAME_STOP_US);
    assert(b.frames == 1 && b.rx.last.data == data && b.rx.last.bits == bits && !b.rx.errors);
}

static uint32_t play_foreign(Board *b, uint32_t start, uint32_t data, unsigned bits);

static void missing_edge_resync(void) {
    Board b;
    board_init(&b, 0, true, 1);
    board_rx_edge(&b, 5000, false);
    assert(b.rx.active);
    assert(!board_reconcile_level(&b, 5417, true));
    assert(board_deadline(&b, 5417) - 5417 <= 32);
    assert(!board_reconcile_level(&b, 5429, false));
    assert(b.rx.active && !b.tx.faults);
    assert(!board_reconcile_level(&b, 7500, true));
    assert(board_reconcile_level(&b, 7532, true));
    assert(!b.rx.active && b.high && b.raw && b.edge_at == 7532 && b.tx.faults == 1);
    uint32_t last = play_foreign(&b, 11000, 0x123456, 24);
    board_rx_idle(&b, last + FRAME_STOP_US);
    assert(b.frames == 1 && b.rx.last.data == 0x123456);
}

static uint32_t play_foreign(Board *b, uint32_t start, uint32_t data, unsigned bits) {
    bool high = true;
    uint32_t at = start, last = start;
    for (unsigned slot = 0; slot <= 2 * (bits + 1); ++slot, at += FOREIGN_HALF_US) {
        if (foreign_high(data, bits, slot) == high) continue;
        high = !high;
        last = at;
        board_rx_edge(b, at, high);
        board_run(b, at, high);
        assert(!b->drive);
    }
    return last;
}

static void retry_after(Board *b, uint32_t last_edge) {
    uint32_t now = last_edge + FRAME_STOP_US;
    board_rx_idle(b, now);
    for (; !b->drive; now += STEP) board_run(b, now, true);
    assert(now - last_edge >= SETTLE_MIN_US && b->tx.state == TX_BITS && b->pending == 1);
}

static void frame_during_arm(unsigned offset, uint32_t data, unsigned bits) {
    Board b;
    board_init(&b, 0, true, 1);
    b.pending = 1;
    b.tx.settle = SETTLE_MIN_US;
    board_run(&b, SETTLE_MIN_US, true);
    assert(b.tx.state == TX_ARM && !b.drive);
    uint32_t last = play_foreign(&b, SETTLE_MIN_US + offset, data, bits);
    assert(b.tx.state == TX_IDLE && b.tx.attempts == 0);
    retry_after(&b, last);
    assert(b.frames == 1 && b.rx.last.data == data && b.rx.last.bits == bits && b.tx.attempts == 1);
}

static void frame_during_recovery(uint32_t data, unsigned bits) {
    Board b;
    board_init(&b, BREAK_RELEASE_AT, true, 1);
    b.pending = b.tx.attempts = 1;
    b.tx.settle = SETTLE_MIN_US;
    b.tx.state = TX_RECOVERY;
    board_run(&b, BREAK_RELEASE_AT + RECOVERY_FRAME_AFTER_US, true);
    assert(b.tx.state == TX_RECOVERY);
    uint32_t last = play_foreign(&b, BREAK_RELEASE_AT + RECOVERY_FRAME_AFTER_US, data, bits);
    assert(b.tx.state == TX_IDLE && b.tx.recovered == 0);
    retry_after(&b, last);
    assert(b.frames == 1 && b.rx.last.data == data && b.rx.last.bits == bits && b.tx.recovered == 0);
}

static void frames_during_recharge(void) {
    Board b;
    board_init(&b, BREAK_RELEASE_AT, true, 1);
    b.pending = b.tx.attempts = 1;
    b.tx.settle = SETTLE_MIN_US;
    b.tx.state = TX_RECOVERY;
    uint32_t at = BREAK_RELEASE_AT + RECOVERY_FRAME_AFTER_US;
    assert(!store_apply(&b, true, RECHARGE_MV, STORE_AGE_US, at));
    assert(b.tx.state == TX_RECHARGE);
    uint32_t last = play_foreign(&b, at, 0x01a0, 16);
    last = play_foreign(&b, last + FRAME_STOP_US + FOREIGN_HALF_US, 0x123456, 24);
    assert(b.tx.state == TX_RECHARGE && b.frames == 1);
    board_rx_idle(&b, last + FRAME_STOP_US);
    assert(b.frames == 2 && b.rx.last.data == 0x123456 && b.rx.last.bits == 24);
    assert(store_apply(&b, true, RECHARGED_MV, STORE_AGE_US, last + FRAME_STOP_US));
    assert(b.tx.state == TX_IDLE);
    retry_after(&b, last);
    assert(b.tx.attempts == 2);
}

int main(void) {
    for (unsigned phase = 0; phase < STEP; phase += 2) {
        for (unsigned half = 336; half <= 496; half += 8) {
            forward_capture(8, half, phase, 0x55);
            forward_capture(16, half, phase, 0x01a0);
            forward_capture(24, half, phase, 0x008C02);
            forward_capture(32, half, phase, UINT32_C(0x80010001));
        }
    }
    rejects_injected_noise();
    stop_boundary();
    for (unsigned fall = 8; fall <= 24; fall += STEP) {
        for (unsigned rise = 8; rise <= 16; rise += STEP) keys_wait_for_master(fall, rise);
    }
    collision_retry(false, false);
    collision_retry(true, false);
    collision_retry(false, true);
    two_masters_share_a_bus(0);
    two_masters_share_a_bus(3);
    power_and_clock();
    timer_wrap();
    capture_history_and_resync();
    scheduled_power_gate();
    adaptive_release();
    recharge_before_retry();
    recharge_arbitration();
    for (unsigned offset = 0; offset < ARM_US; offset += STEP) {
        frame_during_arm(offset, 0x01a0, 16);
        frame_during_arm(offset, 0x123456, 24);
    }
    frame_during_recovery(0x01a0, 16);
    frame_during_recovery(0x123456, 24);
    frames_during_recharge();
    store_during_frame();
    monitor_and_clock();
    expired_reference_stays_expired();
    timer_echo_reference();
    early_keys();
    missing_edge_resync();
    for (unsigned phase = 0; phase < 16; ++phase) {
        for (unsigned span = 7400; span <= 8800; span += 100) {
            quantized_frame(span, 333334, phase, 0x01a0, 16);
            quantized_frame(span, 333334, phase, 0x123456, 24);
            quantized_frame(span, 500000, phase, 0x01a0, 16);
            quantized_frame(span, 500000, phase, 0x123456, 24);
        }
    }
    for (unsigned key = 0; key < KEY_COUNT_ALL; ++key) {
        plan_follows_wire(key);
        for (unsigned delay = 0; delay <= ECHO_DELAYS_US; ++delay) fast_schedule_matches_wire(key, delay);
    }
    destroyed_active_start_bit();
    fast_rejects_without_echo();
    compare_ahead_of_counter();
    sync_hands_frame_back();
    puts("PASS capture, noise rejection, four simultaneous keys, busy peer, two simultaneous masters, collision recovery, 16- and 24-bit frames at 332 us half bits during arming, recovery and the recharge wait, echo fault, power, timer wrap, event-driven capture history and the compare-driven transmit plan");
}
