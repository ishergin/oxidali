#include "nv.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

enum {
    RECORD = BUTTON_VARIABLE_WORDS + 2, STEPS = 200, STEP_US = 1000,
    SAVE_LIMIT_US = 300000, SAMPLE_US = 16000, OPERATION_US = 7880
};

static uint32_t storage[NV_BANKS][NV_BANK_WORDS];
static uint32_t write_value;
static unsigned write_index, writes;
static bool busy, error_next;

bool nv_port_init(void) { return true; }
uint32_t nv_port_read(NvBank bank, unsigned index) { assert(!busy); return storage[bank][index]; }
bool nv_port_begin(unsigned index, uint32_t value) {
    assert(!busy && index < NV_JOURNAL_WORDS);
    busy = true; write_index = index; write_value = value; ++writes;
    return true;
}
NvIo nv_port_poll(void) {
    if (busy) return NV_IO_BUSY;
    if (error_next) { error_next = false; return NV_IO_ERROR; }
    return NV_IO_DONE;
}

static void complete(void) {
    if (!busy) return;
    storage[NV_WRITE_BANK][write_index] = write_value;
    busy = false;
}

static void blank(void) {
    memset(storage, 0, sizeof storage);
    busy = error_next = false;
    writes = 0;
}

static void fill(uint32_t *words, unsigned count, uint32_t seed) {
    for (unsigned i = 0; i < count; ++i) words[i] = seed * UINT32_C(0x01000193) + i;
}

static void request(NvStore *n, NvKind kind, uint32_t seed, uint32_t now, bool force) {
    uint32_t words[BUTTON_SETTING_WORDS];
    fill(words, BUTTON_SETTING_WORDS, seed);
    nv_request(n, kind, words, now, force);
}

static void drain(NvStore *n, uint32_t now) {
    for (unsigned i = 0; i < STEPS && nv_pending(n); ++i) {
        complete();
        nv_service(n, now + i * STEP_US, true);
    }
    complete();
    assert(!nv_pending(n));
}

static void commit(NvStore *n, NvKind kind, uint32_t seed, uint32_t now) {
    request(n, kind, seed, now, true);
    drain(n, now);
}

static void holds(const NvStore *n, NvKind kind, uint32_t seed) {
    uint32_t words[BUTTON_SETTING_WORDS];
    unsigned count = kind == NV_VARIABLES ? BUTTON_VARIABLE_WORDS : BUTTON_SETTING_WORDS;
    fill(words, count, seed);
    assert(nv_stored(n, kind) && !memcmp(nv_stored(n, kind), words, count * sizeof *words));
}

static void restored(NvKind kind, uint32_t seed) {
    NvStore n;
    assert(nv_boot(&n));
    holds(&n, kind, seed);
}

static void blank_chip_has_nothing(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n) && !nv_stored(&n, NV_VARIABLES) && !nv_stored(&n, NV_SETTINGS) && !nv_pending(&n));
}

static void power_cuts(NvKind kind, unsigned slots, unsigned record, bool recycled) {
    NvStore n;
    blank();
    assert(nv_boot(&n));
    for (unsigned i = 0; recycled && i < slots - 1; ++i) commit(&n, kind, i + 10, i * 100000);
    commit(&n, kind, 7, 0);
    restored(kind, 7);
    uint32_t initial[NV_BANKS][NV_BANK_WORDS];
    memcpy(initial, storage, sizeof initial);
    for (unsigned cut = 0; cut <= record + 1; ++cut) {
        memcpy(storage, initial, sizeof initial);
        busy = false; writes = 0;
        assert(nv_boot(&n));
        request(&n, kind, 8, 0, true);
        for (unsigned i = 0; i < STEPS && nv_pending(&n) && writes <= cut; ++i) {
            complete();
            nv_service(&n, i * STEP_US, true);
        }
        if (busy) storage[NV_WRITE_BANK][write_index] = write_value ^ UINT32_C(0x43216789);
        busy = false;
        restored(kind, nv_pending(&n) ? 7 : 8);
    }
}

static void wear_and_fallback(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n));
    commit(&n, NV_VARIABLES, 7, 0);
    unsigned count = writes;
    commit(&n, NV_VARIABLES, 7, 100000);
    assert(writes == count);
    commit(&n, NV_VARIABLES, 8, 200000);
    assert(n.journals[NV_VARIABLES].latest == 1);
    storage[NV_WRITE_BANK][n.journals[NV_VARIABLES].latest * NV_VARIABLE_STRIDE + 2] ^= 1;
    restored(NV_VARIABLES, 7);
}

static void swapped_banks_keep_the_newest(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n));
    commit(&n, NV_VARIABLES, 7, 0);
    commit(&n, NV_SETTINGS, 5, 0);
    for (unsigned swap = 0; swap < 3; ++swap) {
        uint32_t held[NV_BANK_WORDS];
        memcpy(held, storage[0], sizeof held);
        memcpy(storage[0], storage[1], sizeof held);
        memcpy(storage[1], held, sizeof held);
        assert(nv_boot(&n));
        holds(&n, NV_SETTINGS, 5);
        holds(&n, NV_VARIABLES, 7 + swap);
        commit(&n, NV_VARIABLES, 8 + swap, 0);
        restored(NV_VARIABLES, 8 + swap);
    }
}

static void power_gate_and_retry(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n));
    commit(&n, NV_VARIABLES, 7, 0);
    request(&n, NV_VARIABLES, 8, 0, true);
    unsigned count = writes;
    nv_service(&n, 0, false);
    assert(writes == count);
    nv_service(&n, 1, true);
    nv_service(&n, 2, true);
    assert(busy);
    complete();
    error_next = true;
    nv_service(&n, 3, false);
    assert(n.errors == 1 && writes == count + 1 && !n.awaiting);
    restored(NV_VARIABLES, 7);
    drain(&n, NV_RETRY_US + 10);
    assert(n.commits == 2);
    restored(NV_VARIABLES, 8);
}

static void generation_wrap(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n));
    n.journals[NV_VARIABLES].generation = UINT32_MAX - 1;
    commit(&n, NV_VARIABLES, 7, 0);
    assert(n.journals[NV_VARIABLES].generation == UINT32_MAX);
    commit(&n, NV_VARIABLES, 8, 100000);
    assert(n.journals[NV_VARIABLES].generation == 0);
    restored(NV_VARIABLES, 8);
}

static void changes_wait_and_a_forced_save_does_not(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n));
    request(&n, NV_VARIABLES, 7, 10000, false);
    nv_service(&n, 10000 + NV_COALESCE_US - 1, true);
    assert(!n.active && !writes);
    request(&n, NV_VARIABLES, 7, 20000, true);
    nv_service(&n, 20000, true);
    assert(n.active);
    assert(nv_power_ready(true, NV_START_MV, NV_SAMPLE_MAX_US - 1));
    assert(!nv_power_ready(true, NV_START_MV - 1, 0));
    assert(!nv_power_ready(true, NV_START_MV, NV_SAMPLE_MAX_US));
    assert(!nv_power_ready(false, NV_START_MV, 0));
}

static uint32_t timed_drain(NvStore *n) {
    unsigned sample_used = 0;
    uint32_t completion = 0, now = 0;
    for (; now <= SAVE_LIMIT_US && nv_pending(n); now += NV_POLL_US) {
        if (busy && now >= completion) complete();
        unsigned sample = now / SAMPLE_US, count = writes;
        nv_service(n, now, !busy && sample != sample_used);
        if (writes == count) continue;
        sample_used = sample;
        completion = now + OPERATION_US;
    }
    return now;
}

static void a_forced_save_meets_the_limit_even_with_settings_waiting(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n));
    for (unsigned i = 0; i < NV_VARIABLE_SLOTS; ++i) commit(&n, NV_VARIABLES, i + 10, i * 100000);
    unsigned prior = writes;
    request(&n, NV_VARIABLES, 7, 0, true);
    uint32_t took = timed_drain(&n);
    assert(took <= SAVE_LIMIT_US && !nv_pending(&n) && writes - prior == RECORD + 1);
    printf("PASS forced save: %u changed word operations in %lu us with 16 ms samples and 7.88 ms busy\n",
           writes - prior, (unsigned long)took);
    request(&n, NV_SETTINGS, 3, 0, false);
    nv_service(&n, NV_COALESCE_US, true);
    assert(n.active && n.kind == NV_SETTINGS);
    request(&n, NV_VARIABLES, 9, NV_COALESCE_US, true);
    complete();
    nv_service(&n, NV_COALESCE_US + 1, true);
    assert(n.active && n.kind == NV_VARIABLES);
    drain(&n, NV_COALESCE_US + 2);
    restored(NV_VARIABLES, 9);
    restored(NV_SETTINGS, 3);
}

static void a_forced_save_supersedes_an_older_snapshot(void) {
    blank();
    NvStore n;
    assert(nv_boot(&n));
    commit(&n, NV_VARIABLES, 7, 0);
    request(&n, NV_VARIABLES, 8, 0, true);
    nv_service(&n, 0, true);
    nv_service(&n, 500, true);
    assert(n.active && busy);
    request(&n, NV_VARIABLES, 9, 1000, true);
    complete();
    drain(&n, 1000);
    assert(n.commits == 2);
    restored(NV_VARIABLES, 9);
}

int main(void) {
    blank_chip_has_nothing();
    for (unsigned recycled = 0; recycled < 2; ++recycled) {
        power_cuts(NV_VARIABLES, NV_VARIABLE_SLOTS, RECORD, recycled);
        power_cuts(NV_SETTINGS, NV_SETTING_SLOTS, NV_RECORD_MAX, recycled);
    }
    wear_and_fallback();
    swapped_banks_keep_the_newest();
    power_gate_and_retry();
    generation_wrap();
    changes_wait_and_a_forced_save_does_not();
    a_forced_save_meets_the_limit_even_with_settings_waiting();
    a_forced_save_supersedes_an_older_snapshot();
    puts("PASS EEPROM journals: power cuts, swapped banks, wear, retry and the 300 ms save");
}
