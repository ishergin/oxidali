#include <assert.h>
#include <stdio.h>
#include "boot.h"
#include "crc.h"

enum {
    IMAGE_PAGES = 3, IMAGE_BYTES = IMAGE_PAGES * IMAGE_PAGE_BYTES, IMAGE_WORDS = IMAGE_BYTES / 4,
    STACK_TOP = 0x20005000, SLOTS = 2
};

static bool valid_slots[SLOTS + 1];
static unsigned checks;

static bool slot_valid(unsigned slot) {
    ++checks;
    assert(slot == BOOT_FIRST_SLOT || slot == BOOT_SECOND_SLOT);
    return valid_slots[slot];
}

static BootPlan decide(BootState now, bool first, bool second) {
    valid_slots[BOOT_FIRST_SLOT] = first;
    valid_slots[BOOT_SECOND_SLOT] = second;
    checks = 0;
    return boot_decide(now, slot_valid);
}

static BootState active(uint32_t sequence, unsigned slot) {
    return (BootState){.sequence = sequence, .slot = (uint8_t)slot};
}

static BootState trial(uint32_t sequence, unsigned slot, unsigned attempts) {
    return (BootState){.sequence = sequence, .slot = (uint8_t)slot, .attempts = (uint8_t)attempts, .trial = true};
}

typedef struct { BootRecord low[BOOT_RECORDS], high[BOOT_RECORDS]; } Eeprom;

static BootState newest(const Eeprom *e) { return boot_state_newest(e->low, e->high); }

static void test_crc_matches_the_common_one(void) {
    const uint32_t words[] = {UINT32_C(0x34333231), UINT32_C(0xdeadbeef), UINT32_C(0x38373635)};
    assert(boot_crc32(words, 3, 1) == UINT32_C(0x9ae0daaf));
    assert(boot_crc32(words, 3, 3) != boot_crc32(words, 3, 1));
}

static void test_a_fresh_chip_starts_the_first_slot(void) {
    static const Eeprom erased;
    assert(boot_state_same(newest(&erased), active(0, BOOT_FIRST_SLOT)));
    BootPlan plan = decide(newest(&erased), true, true);
    assert(plan.state.slot == BOOT_FIRST_SLOT && !plan.state.trial && !plan.store);
    assert(checks == 1);
}

static void test_a_trial_counts_down_and_returns(void) {
    BootState now = boot_state_trial(active(7, BOOT_FIRST_SLOT), BOOT_SECOND_SLOT);
    assert(boot_state_same(now, trial(8, BOOT_SECOND_SLOT, BOOT_ATTEMPTS)));
    for (unsigned left = BOOT_ATTEMPTS; left--;) {
        BootPlan plan = decide(now, true, true);
        assert(plan.store && boot_state_same(plan.state, trial(now.sequence + 1, BOOT_SECOND_SLOT, left)));
        now = plan.state;
    }
    BootPlan plan = decide(now, true, true);
    assert(plan.store && boot_state_same(plan.state, active(now.sequence + 1, BOOT_FIRST_SLOT)));
    plan = decide(plan.state, true, true);
    assert(!plan.store && plan.state.slot == BOOT_FIRST_SLOT);
}

static void test_a_confirmed_trial_stays(void) {
    BootState now = boot_state_confirmed(trial(9, BOOT_SECOND_SLOT, 1), BOOT_SECOND_SLOT);
    assert(boot_state_same(now, active(10, BOOT_SECOND_SLOT)));
    BootPlan plan = decide(now, true, true);
    assert(!plan.store && plan.state.slot == BOOT_SECOND_SLOT && !plan.state.trial);
}

static void test_an_invalid_slot_gives_way_to_the_other(void) {
    BootPlan plan = decide(active(3, BOOT_SECOND_SLOT), true, false);
    assert(plan.store && boot_state_same(plan.state, active(4, BOOT_FIRST_SLOT)));
    plan = decide(trial(3, BOOT_FIRST_SLOT, 2), false, true);
    assert(plan.store && boot_state_same(plan.state, active(4, BOOT_SECOND_SLOT)));
}

static void test_an_exhausted_trial_without_another_image_runs_on(void) {
    BootPlan plan = decide(trial(5, BOOT_SECOND_SLOT, 0), false, true);
    assert(plan.store && boot_state_same(plan.state, active(6, BOOT_SECOND_SLOT)));
}

static void test_no_valid_image_starts_nothing(void) {
    BootState states[] = {active(1, 1), active(1, 2), trial(1, 1, 3), trial(1, 2, 0)};
    for (unsigned i = 0; i < sizeof(states) / sizeof(*states); ++i) {
        BootPlan plan = decide(states[i], false, false);
        assert(plan.state.slot == BOOT_NO_SLOT && !plan.store && !plan.state.trial);
    }
}

static void test_an_unrecorded_trial_falls_back_to_the_other_image(void) {
    BootPlan plan = decide(trial(5, BOOT_SECOND_SLOT, 2), true, true);
    BootPlan without = boot_decide_unstored(plan, slot_valid);
    assert(without.state.slot == BOOT_FIRST_SLOT && !without.state.trial && !without.store);
    plan = decide(trial(5, BOOT_SECOND_SLOT, 2), false, true);
    without = boot_decide_unstored(plan, slot_valid);
    assert(without.state.slot == BOOT_SECOND_SLOT && without.state.trial);
    plan = decide(active(5, BOOT_SECOND_SLOT), true, false);
    without = boot_decide_unstored(plan, slot_valid);
    assert(without.state.slot == BOOT_FIRST_SLOT);
}

static void test_the_newest_record_of_both_banks_wins(void) {
    Eeprom e = {0};
    e.low[0] = boot_record(active(4, BOOT_SECOND_SLOT));
    e.high[3] = boot_record(trial(5, BOOT_FIRST_SLOT, 3));
    assert(boot_state_same(newest(&e), trial(5, BOOT_FIRST_SLOT, 3)));
    e.low[1] = boot_record(trial(6, BOOT_FIRST_SLOT, 2));
    assert(boot_state_same(newest(&e), trial(6, BOOT_FIRST_SLOT, 2)));
}

static void test_the_sequence_wraps(void) {
    Eeprom e = {0};
    e.low[2] = boot_record(active(UINT32_MAX, BOOT_FIRST_SLOT));
    BootState next = boot_state_trial(newest(&e), BOOT_SECOND_SLOT);
    assert(next.sequence == 0);
    e.high[0] = boot_record(next);
    assert(boot_state_same(newest(&e), next));
}

static void test_a_damaged_record_is_no_record(void) {
    const BootRecord good = boot_record(trial(6, BOOT_SECOND_SLOT, 3));
    for (unsigned bit = 0; bit < sizeof(good) * 8; ++bit) {
        Eeprom e = {0};
        e.low[0] = boot_record(active(5, BOOT_FIRST_SLOT));
        e.high[0] = good;
        e.high[0].words[bit / 32] ^= UINT32_C(1) << bit % 32;
        assert(boot_state_same(newest(&e), active(5, BOOT_FIRST_SLOT)));
    }
}

static void test_a_sealed_but_impossible_record_is_refused(void) {
    const uint32_t choices[] = {0, 3, 1u | 2u << 8, 1u | 1u << 8 | 4u << 16, 1u | 1u << 16, 1u | 1u << 24};
    for (unsigned i = 0; i < sizeof(choices) / sizeof(*choices); ++i) {
        Eeprom e = {0};
        BootRecord *record = &e.high[0];
        record->words[0] = 9;
        record->words[1] = choices[i];
        record->words[2] = boot_crc32(record->words, 2, 2);
        assert(boot_state_same(newest(&e), active(0, BOOT_FIRST_SLOT)));
    }
}

static void check_torn(Eeprom *e, BootRecord *place, BootState next) {
    const BootState kept = newest(e);
    const BootRecord whole = boot_record(next);
    for (unsigned words = 0; words < BOOT_RECORD_WORDS; ++words) {
        const uint32_t old = place->words[words];
        place->words[words] = 0;
        assert(boot_state_same(newest(e), kept));
        place->words[words] = old;
        assert(boot_state_same(newest(e), kept));
        place->words[words] = whole.words[words];
    }
    assert(boot_state_same(newest(e), next));
}

static void test_a_torn_write_never_loses_the_newest_state(void) {
    Eeprom e = {0};
    BootState now = newest(&e);
    for (unsigned round = 0; round < 5 * BOOT_RECORDS; ++round) {
        BootRecord *bank = round / 7 % 2 ? e.low : e.high;
        BootState next = round % 3 ? boot_state_trial(now, 1 + round % 2) : boot_state_confirmed(now, now.slot);
        check_torn(&e, &bank[boot_state_place(bank, 0)], next);
        now = next;
    }
}

static void test_retries_visit_other_places(void) {
    BootRecord bank[BOOT_RECORDS] = {0};
    bank[BOOT_RECORDS - 1] = boot_record(active(2, BOOT_FIRST_SLOT));
    for (unsigned retry = 0; retry < BOOT_RECORDS - 1; ++retry) assert(boot_state_place(bank, retry) == retry);
}

static void seal(uint32_t *image) {
    image[IMAGE_CRC_WORD] = boot_crc32(image, image_header(image)->length / 4, IMAGE_CRC_WORD);
}

static void fill(uint32_t *image) {
    for (unsigned i = 0; i < IMAGE_WORDS; ++i) image[i] = i * UINT32_C(0x01010101);
    image[0] = STACK_TOP;
    image[1] = BOOT_IMAGE_ADDRESS + IMAGE_HEADER_OFFSET + sizeof(ImageHeader) + 1;
    image[IMAGE_VECTOR_WORDS] = IMAGE_MAGIC;
    image[IMAGE_VECTOR_WORDS + 1] = IMAGE_BYTES;
    image[IMAGE_VECTOR_WORDS + 3] = 0;
    seal(image);
}

static bool intact_with(unsigned word, uint32_t value) {
    static uint32_t image[IMAGE_WORDS];
    fill(image);
    image[word] = value;
    if (image_header(image)->length <= IMAGE_BYTES) seal(image);
    return image_intact(image);
}

static void test_the_image_check(void) {
    uint32_t image[IMAGE_WORDS];
    fill(image);
    assert(image_intact(image));
    for (unsigned word = 0; word < IMAGE_WORDS; ++word) {
        image[word] ^= UINT32_C(1) << word % 32;
        assert(!image_intact(image));
        image[word] ^= UINT32_C(1) << word % 32;
    }
    const uint32_t erased[IMAGE_WORDS] = {0};
    assert(!image_intact(erased));
}

static void test_implausible_headers_are_refused_despite_a_good_crc(void) {
    const unsigned length_word = IMAGE_VECTOR_WORDS + 1;
    assert(intact_with(0, STACK_TOP - 8) && intact_with(1, BOOT_IMAGE_ADDRESS + IMAGE_BYTES - 1));
    assert(!intact_with(0, STACK_TOP + 8) && !intact_with(0, 0x20000000) && !intact_with(0, STACK_TOP - 4));
    assert(!intact_with(1, BOOT_IMAGE_ADDRESS + IMAGE_BYTES + 1) && !intact_with(1, 0x080000c1));
    assert(!intact_with(1, BOOT_IMAGE_ADDRESS + IMAGE_HEADER_OFFSET + sizeof(ImageHeader)));
    assert(!intact_with(IMAGE_VECTOR_WORDS, IMAGE_MAGIC + 1));
    assert(!intact_with(length_word, IMAGE_BYTES - 4) && !intact_with(length_word, 0));
    assert(!intact_with(length_word, IMAGE_BYTES_MAX + IMAGE_PAGE_BYTES));
    assert(!intact_with(length_word, UINT32_MAX - IMAGE_PAGE_BYTES + 1));
}

static void test_states_differ_by_any_field(void) {
    const BootState state = {.sequence = 5, .slot = BOOT_SECOND_SLOT, .attempts = 2, .trial = true};
    BootState other[] = {state, state, state, state};
    ++other[0].sequence;
    other[1].slot = BOOT_FIRST_SLOT;
    --other[2].attempts;
    other[3].trial = false;
    assert(boot_state_same(state, state));
    for (unsigned i = 0; i < sizeof(other) / sizeof(other[0]); ++i) assert(!boot_state_same(state, other[i]));
}

int main(void) {
    test_crc_matches_the_common_one();
    test_a_fresh_chip_starts_the_first_slot();
    test_a_trial_counts_down_and_returns();
    test_a_confirmed_trial_stays();
    test_an_invalid_slot_gives_way_to_the_other();
    test_an_exhausted_trial_without_another_image_runs_on();
    test_no_valid_image_starts_nothing();
    test_an_unrecorded_trial_falls_back_to_the_other_image();
    test_the_newest_record_of_both_banks_wins();
    test_the_sequence_wraps();
    test_a_damaged_record_is_no_record();
    test_a_sealed_but_impossible_record_is_refused();
    test_a_torn_write_never_loses_the_newest_state();
    test_retries_visit_other_places();
    test_the_image_check();
    test_implausible_headers_are_refused_despite_a_good_crc();
    test_states_differ_by_any_field();
    puts("boot decisions, state records and image checks passed");
    return 0;
}
