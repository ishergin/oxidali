#include "wire.h"
#include "fast_tx.h"
#include <assert.h>
#include <stddef.h>
#include <stdio.h>

enum { STEP_US = 8, HALF_US = 417, TEST_GAP = 18000, KEY_PERIOD_US = 4000, QUIET_PASSED_US = 120000 };
enum { LONG_STOP_EVENT = 12, INFORMATION_MASK = 0x3ff };
typedef struct {
    Board unit, observer;
    uint32_t now, start_reply, last_query_edge;
} Fixture;

static void start(Board *b, bool calibrated, uint32_t seed) {
    static const ButtonIdentity identity = {.gtin = {1, 2, 3, 4, 5, 6}, .firmware = {1, 0},
                                            .serial = {1}, .hardware = {1, 0}};
    board_init(b, 0, calibrated, seed);
    button_start(&b->core, &identity, NULL, NULL, 0, seed);
}

static void init(Fixture *f) {
    *f = (Fixture){0};
    start(&f->unit, true, 0x123456);
    start(&f->observer, false, 1);
}

static bool master_high(uint32_t offset, uint32_t data) {
    if (offset >= 50 * HALF_US) return true;
    unsigned slot = offset / HALF_US;
    bool one = slot < 2 || ((data >> (24 - slot / 2)) & 1);
    return one == (slot % 2 != 0);
}

static void tick(Fixture *f, bool external_high, unsigned keys) {
    Board *b = &f->unit;
    bool high = external_high && !b->drive;
    board_rx_edge(b, f->now, high);
    board_rx_idle(b, f->now);
    board_rx_edge(&f->observer, f->now, high);
    board_rx_idle(&f->observer, f->now);
    if (f->now % KEY_PERIOD_US == 0) board_keys(b, f->now, keys);
    bool replying = b->replying;
    board_run(b, f->now, high);
    if (!replying && b->replying) f->start_reply = f->now;
    f->now += STEP_US;
}

static void idle(Fixture *f, uint32_t us, unsigned keys) {
    uint32_t end = f->now + us;
    for (; f->now < end;) tick(f, true, keys);
}

static uint32_t send_query(Fixture *f, uint32_t data) {
    idle(f, TEST_GAP, 0);
    uint32_t began = f->now;
    bool previous = true;
    for (; f->now - began < 50 * HALF_US;) {
        bool high = master_high(f->now - began, data);
        if (high != previous) f->last_query_edge = f->now;
        previous = high;
        tick(f, high, 0);
    }
    return f->last_query_edge;
}

static void send_twice(Fixture *f, uint32_t data) {
    send_query(f, data);
    send_query(f, data);
}

static void replies_in_window(void) {
    Fixture f;
    init(&f);
    uint32_t edge = send_query(&f, 0xfffe35);
    idle(&f, 25000, 0);
    assert(f.start_reply - edge >= 5500 && f.start_reply - edge <= 10500);
    assert(f.observer.frames == 2 && f.observer.rx.last.bits == 8 && f.observer.rx.last.data == 4);
    assert(f.unit.replies == 1 && f.unit.tx.sent == 0 && f.unit.tx.collisions == 0);
    send_query(&f, 0xff008b);
    idle(&f, 25000, 0);
    assert(f.observer.frames == 4 && f.observer.rx.last.bits == 8 && f.observer.rx.last.data == 0);
    send_query(&f, 0x0ffe35);
    idle(&f, 25000, 0);
    assert(f.observer.frames == 5 && f.unit.replies == 2);
}

static void power_cancels_reply(void) {
    Fixture f;
    init(&f);
    send_query(&f, 0xfffe35);
    idle(&f, 3000, 0);
    assert(f.unit.reply_pending);
    board_supply(&f.unit, true, false);
    idle(&f, 25000, 0);
    assert(!f.unit.reply_pending && f.unit.replies == 0 && f.unit.replies_dropped == 1);
    assert(f.observer.frames == 1 && !f.unit.drive);
}

static void commission_address(Fixture *f) {
    send_query(f, 0xc13007);
    send_twice(f, 0xfffe14);
    idle(f, 5000, 0);
    send_query(f, 0xc13002);
    send_twice(f, 0x0f0067);
    idle(f, 5000, 0);
    assert(button_address(&f->unit.core) == 7);
    send_query(f, 0x0f008b);
    idle(f, 25000, 0);
    assert(f->observer.rx.last.bits == 8 && f->observer.rx.last.data == 2);
}

static void receive_pair(bool clock_ok) {
    Fixture f;
    init(&f);
    send_query(&f, 0xc13007);
    send_query(&f, 0xfffe14);
    idle(&f, 3000, 0);
    board_supply(&f.unit, clock_ok, false);
    idle(&f, 1000, 0);
    board_supply(&f.unit, true, true);
    send_query(&f, 0xfffe14);
    idle(&f, 3000, 0);
    assert((button_address(&f.unit.core) == 7) == clock_ok);
    assert(!f.unit.replies && !f.unit.drive);
}

static void address_then_key(void) {
    Fixture f;
    init(&f);
    idle(&f, 80000, 1);
    idle(&f, 80000, 0);
    assert(f.unit.tx.sent == 0 && f.observer.frames == 0);
    commission_address(&f);
    idle(&f, 80000, 1);
    idle(&f, 100000, 0);
    assert(f.unit.tx.sent == 1 && f.observer.rx.last.data == UINT32_C(0x0e8002));
    assert(f.observer.rx.last.bits == 24);
    idle(&f, 730000, 1);
    idle(&f, 100000, 0);
    assert(f.unit.tx.sent == 4 && f.observer.rx.last.data == UINT32_C(0x0e800c));
}

static void lose_bus(Fixture *f, unsigned keys) {
    uint32_t began = f->now;
    for (; f->now - began < 850000;) tick(f, false, keys);
    assert(f->unit.power_lost && !board_has_work(&f->unit));
}

static void system_failure_discards_events(void) {
    Fixture f;
    init(&f);
    commission_address(&f);
    lose_bus(&f, 1);
    idle(&f, 25000, 1);
    idle(&f, QUIET_PASSED_US, 0);
    assert(!board_has_work(&f.unit) && f.unit.tx.sent == 0);
    idle(&f, 80000, 1);
    idle(&f, 100000, 0);
    assert(f.unit.tx.sent == 1 && f.observer.rx.last.data == UINT32_C(0x0e8002));
}

static void congest(Fixture *f) {
    const uint32_t period = 50 * HALF_US + 14000;
    uint32_t began = f->now;
    for (; f->now - began < 1800000;) {
        unsigned keys = f->now - began < 1400000 ? 15 : 0;
        tick(f, master_high((f->now - began) % period, 0x116600), keys);
    }
    assert(f->unit.tx.sent == 0 && board_has_work(&f->unit));
}

static void congestion_preserves_each_last_event(void) {
    Fixture f;
    init(&f);
    commission_address(&f);
    congest(&f);
    unsigned seen = 0, before = f.observer.frames;
    uint32_t end = f.now + 500000;
    for (; f.now < end;) {
        tick(&f, true, 0);
        if (before == f.observer.frames) continue;
        before = f.observer.frames;
        Frame last = f.observer.rx.last;
        if (last.bits == 24 && (last.data & INFORMATION_MASK) == LONG_STOP_EVENT)
            seen |= 1u << ((last.data >> 10) & 3);
    }
    assert(seen == 15 && f.unit.tx.sent == QUEUE_SIZE && !board_has_work(&f.unit));
}

static void reply_compensation(void) {
    FastTiming t = {417, 834, 64, 29, 3, 26};
    FastTx f = {.plan = {.halves = {1, 2}, .count = 3}};
    fast_tx_load(&f, &t);
    fast_tx_begin(&f, 65530);
    assert(fast_reply_next(&f) == 411);
    assert(!fast_reply_adjust(&f, 60, 63));
    assert(!fast_reply_adjust(&f, 49, 310));
    assert(fast_reply_adjust(&f, 49, 64));
    assert(f.next == 437);
    assert(!fast_reply_adjust(&f, 50, 65));
    assert(fast_tx_fired(&f));
    assert(fast_reply_next(&f) == 1245);
}

static void released_in_time(Fixture *f) {
    send_query(f, 0xfffe35);
    idle(f, 3000, 0);
    assert(f->unit.reply_pending);
    f->unit.persistence_busy = true;
    idle(f, 6000, 0);
    assert(f->unit.reply_pending && !f->unit.replies && !f->unit.drive);
    f->unit.persistence_busy = false;
    idle(f, 20000, 0);
    assert(!f->unit.reply_pending && f->unit.replies_dropped == 0 && f->unit.replies == 1);
}

static void programming_holds_transmission(void) {
    Fixture f;
    init(&f);
    released_in_time(&f);
    send_query(&f, 0xfffe35);
    idle(&f, 3000, 0);
    f.unit.persistence_busy = true;
    idle(&f, 10000, 0);
    assert(!f.unit.drive);
    f.unit.persistence_busy = false;
    idle(&f, 20000, 0);
    assert(f.unit.replies == 1 && f.unit.replies_dropped == 1);
}

static void a_waiting_frame_lets_the_rest_run(bool clock_ok, bool supply_good) {
    Fixture f;
    init(&f);
    commission_address(&f);
    board_supply(&f.unit, clock_ok, supply_good);
    idle(&f, 80000, 1);
    idle(&f, 100000, 0);
    assert(board_has_work(&f.unit) && f.unit.tx.sent == 0);
    assert(board_deadline(&f.unit, f.now) != f.now);
    send_query(&f, 0x0ffe35);
    idle(&f, 20000, 0);
    assert(board_deadline(&f.unit, f.now) != f.now);
    board_supply(&f.unit, true, true);
    idle(&f, 100000, 0);
    assert(f.unit.tx.sent == 1);
}

static void a_silent_line_stays_free(void) {
    enum { MINUTE_US = 60000000 };
    Fixture f;
    init(&f);
    send_query(&f, 0x116600);
    idle(&f, 20000, 0);
    uint32_t edge = f.unit.edge_at;
    assert(!board_line_free(&f.unit, edge + 100) && !board_line_free(&f.unit, edge - 100));
    for (uint32_t minute = 0; minute < 71; ++minute)
        assert(board_line_free(&f.unit, edge + 20000 + minute * MINUTE_US));
}

int main(void) {
    reply_compensation();
    replies_in_window();
    power_cancels_reply();
    receive_pair(true);
    receive_pair(false);
    address_then_key();
    system_failure_discards_events();
    congestion_preserves_each_last_event();
    programming_holds_transmission();
    a_waiting_frame_lets_the_rest_run(true, false);
    a_waiting_frame_lets_the_rest_run(false, true);
    a_silent_line_stays_free();
    puts("PASS received Part 103 query/reply timing, zero vs silence, commissioning and button wire delivery, power fail-closed");
}
