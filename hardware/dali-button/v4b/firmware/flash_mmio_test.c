#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "app_hw.h"
#include "boot.h"

static volatile uint32_t *sim_register(uintptr_t base, uint32_t offset);
static const BootRecord *sim_records(uint32_t address);
static void load_half(volatile uint32_t *to, const uint32_t *from);

#undef REG
#define REG(base, offset) (*sim_register((base), (offset)))
#define BOOT_RECORDS_AT(address) sim_records(address)
#include "flash_stm32.c"
#include "boot_store.c"

enum {
    PAGE_WORDS = IMAGE_PAGE_BYTES / 4, SLOT_WORDS = IMAGE_SLOT_PAGES * PAGE_WORDS, BUSY_POLLS = 3,
    WRITE_PROTECTED = BIT(8), NOT_ZERO = BIT(16), FLAGS = ERRORS | EOP, NO_WORD = -1,
    ERASING = OPTLOCK | PROG | ERASE, HALF_PAGE = OPTLOCK | PROG | FPRG, STATE_WORD = PRGLOCK | OPTLOCK
};

typedef struct { uint32_t cell, first, second, lock, needs; unsigned taken; } KeyRegister;

static uint32_t slot[SLOT_WORDS], slot_seen[SLOT_WORDS], state_low[BOOT_STATE_WORDS], state_high[BOOT_STATE_WORDS];
static uint32_t control, control_cell, status, status_cell, clocks, config;
static KeyRegister keys[2];
static int touched_slot, touched_state;
static unsigned busy, half_loads, erases, state_writes;
static uint32_t raise, worn_words;
static bool jammed;

static void reset_chip(void) {
    control = control_cell = LOCKED;
    status = status_cell = busy = raise = worn_words = half_loads = erases = state_writes = 0;
    keys[0] = (KeyRegister){0, FLASH_PEKEY1, FLASH_PEKEY2, PELOCK, 0, 0};
    keys[1] = (KeyRegister){0, FLASH_PRGKEY1, FLASH_PRGKEY2, PRGLOCK, PELOCK, 0};
    touched_slot = touched_state = NO_WORD;
    jammed = false;
    for (unsigned i = 0; i < SLOT_WORDS; ++i) slot[i] = slot_seen[i] = i + 1;
    memset(state_low, 0, sizeof(state_low));
    memset(state_high, 0, sizeof(state_high));
}

static void start_operation(void) {
    assert(!busy);
    busy = BUSY_POLLS;
    status |= BSY;
}

static void take_key(KeyRegister *key) {
    if (!key->cell) return;
    assert((control & key->lock) && key->cell == (key->taken ? key->second : key->first));
    key->cell = 0;
    key->taken = !key->taken;
    if (!key->taken && !jammed && !(control & key->needs)) control &= ~key->lock;
    control_cell = control;
}

static void take_control(void) {
    if (control_cell == control) return;
    assert(!(control & PELOCK) && !busy && !keys[0].taken && !keys[1].taken);
    control = control_cell | (control & LOCKED);
    if (control & PELOCK) control = LOCKED;
}

static void take_slot_write(void) {
    if (touched_slot == NO_WORD) return;
    if (control == ERASING) {
        unsigned first = (unsigned)touched_slot / PAGE_WORDS * PAGE_WORDS;
        assert((unsigned)touched_slot == first && slot[first] == 0);
        if (!raise) memset(&slot[first], 0, IMAGE_PAGE_BYTES);
        else slot[first] = slot_seen[first];
        memcpy(&slot_seen[first], &slot[first], IMAGE_PAGE_BYTES);
        ++erases;
        start_operation();
    }
    assert(!memcmp(slot, slot_seen, sizeof(slot)));
    touched_slot = NO_WORD;
}

static void take_state_write(void) {
    if (touched_state == NO_WORD) return;
    assert(control == STATE_WORD);
    if (worn_words >> touched_state & 1) state_high[touched_state] ^= 1;
    touched_state = NO_WORD;
    ++state_writes;
    start_operation();
}

static void react(void) {
    take_key(&keys[0]);
    take_key(&keys[1]);
    take_control();
    if (status_cell != status) status &= ~(status_cell & FLAGS);
    take_slot_write();
    take_state_write();
}

static volatile uint32_t *status_register(void) {
    if (busy && !--busy) {
        status = (status & ~(uint32_t)BSY) | (raise ? raise : EOP);
        raise = 0;
    }
    status_cell = status;
    return &status_cell;
}

static volatile uint32_t *flash_register(uint32_t offset) {
    if (offset == FLASH_PEKEYR) return &keys[0].cell;
    if (offset == FLASH_PRGKEYR) return &keys[1].cell;
    if (offset == FLASH_SR) return status_register();
    assert(offset == FLASH_PECR);
    control_cell = control;
    return &control_cell;
}

static volatile uint32_t *sim_register(uintptr_t base, uint32_t offset) {
    react();
    if (base == 0x40022000) return flash_register(offset);
    if (base == 0x40021000 && offset == 0x34) return &clocks;
    if (base == 0x40010000 && offset == 0) return &config;
    if (base == BOOT_OTHER_ADDRESS) return &slot[touched_slot = (int)(offset / 4)];
    assert(base == BOOT_STATE_HIGH_ADDRESS);
    return &state_high[touched_state = (int)(offset / 4)];
}

static const BootRecord *sim_records(uint32_t address) {
    react();
    assert(!busy && (address == BOOT_STATE_LOW_ADDRESS || address == BOOT_STATE_HIGH_ADDRESS));
    return (const BootRecord *)(address == BOOT_STATE_LOW_ADDRESS ? state_low : state_high);
}

static void load_half(volatile uint32_t *to, const uint32_t *from) {
    unsigned at = (unsigned)(to - slot);
    touched_slot = NO_WORD;
    react();
    assert(control == HALF_PAGE && at % HALF_PAGE_WORDS == 0 && !(status & FLAGS));
    for (unsigned i = 0; i < HALF_PAGE_WORDS; ++i)
        if (slot[at + i]) raise = NOT_ZERO;
    if (!raise) memcpy(&slot[at], from, HALF_PAGE_WORDS * sizeof(*from));
    memcpy(&slot_seen[at], &slot[at], HALF_PAGE_WORDS * sizeof(*from));
    ++half_loads;
    start_operation();
}

static FlashIo finish(void) {
    unsigned polls = 0;
    FlashIo io;
    while ((io = flash_poll()) == FLASH_BUSY) assert(++polls < 2 * BUSY_POLLS);
    react();
    assert(control == LOCKED && !(status & FLAGS));
    return io;
}

static void test_a_page_is_erased_and_programmed(void) {
    reset_chip();
    uint32_t words[PAGE_WORDS];
    for (unsigned i = 0; i < PAGE_WORDS; ++i) words[i] = UINT32_C(0xa5000000) + i;
    const unsigned page = IMAGE_SLOT_PAGES - 1, first = page * PAGE_WORDS;
    assert(flash_begin_erase(page) && flash_poll() == FLASH_BUSY && finish() == FLASH_DONE);
    for (unsigned i = 0; i < PAGE_WORDS; ++i) assert(slot[first + i] == 0);
    assert(slot[first - 1] == first && !flash_page_matches(page, words));
    assert(flash_begin_half(page, 0, words) && finish() == FLASH_DONE && !flash_page_matches(page, words));
    assert(flash_begin_half(page, 1, words + HALF_PAGE_WORDS) && finish() == FLASH_DONE);
    assert(flash_page_matches(page, words) && erases == 1 && half_loads == 2);
    words[PAGE_WORDS - 1] ^= 1;
    assert(!flash_page_matches(page, words));
}

static void test_errors_are_reported_and_leave_the_flash_locked(void) {
    const uint32_t words[HALF_PAGE_WORDS] = {1};
    reset_chip();
    assert(flash_begin_half(3, 0, words) && finish() == FLASH_ERROR);
    assert(slot[3 * PAGE_WORDS] == 3 * PAGE_WORDS + 1);
    raise = WRITE_PROTECTED;
    assert(flash_begin_erase(3) && finish() == FLASH_ERROR);
    raise = WRITE_PROTECTED | EOP;
    assert(flash_begin_erase(3) && finish() == FLASH_ERROR);
    assert(flash_begin_erase(3) && finish() == FLASH_DONE);
    jammed = true;
    assert(!flash_begin_erase(4) && !flash_begin_state(0, 1) && erases == 3);
}

static void test_nothing_starts_out_of_range_or_over_another_operation(void) {
    const uint32_t words[HALF_PAGE_WORDS] = {1};
    reset_chip();
    assert(!flash_begin_erase(IMAGE_SLOT_PAGES) && !flash_begin_half(IMAGE_SLOT_PAGES, 0, words));
    assert(!flash_begin_half(0, HALF_PAGES, words) && !flash_begin_state(BOOT_STATE_WORDS, 0));
    assert(!flash_page_matches(IMAGE_SLOT_PAGES, words));
    assert(control == LOCKED);
    assert(flash_begin_erase(0) && !flash_begin_erase(1) && !flash_begin_half(1, 0, words) && !flash_begin_state(0, 1));
    assert(finish() == FLASH_DONE && erases == 1);
    start_operation();
    assert(!flash_begin_erase(1) && !flash_begin_state(0, 1) && control == LOCKED);
    assert(finish() == FLASH_DONE);
    control = control_cell = STATE_WORD;
    assert(!flash_begin_erase(1) && !flash_begin_state(0, 1));
}

static void test_the_boot_state_is_stored_beside_the_newest(void) {
    reset_chip();
    BootState now = boot_stored();
    for (unsigned round = 0; round < 2 * BOOT_RECORDS; ++round) {
        now = round % 2 ? boot_state_confirmed(now, BOOT_SECOND_SLOT) : boot_state_trial(now, BOOT_SECOND_SLOT);
        assert(boot_store(now) && boot_state_same(boot_stored(), now));
    }
    assert(state_writes == 2 * BOOT_RECORDS * BOOT_RECORD_WORDS && !erases && !half_loads);
}

static void test_a_worn_record_is_stepped_over(void) {
    reset_chip();
    BootState first = boot_state_trial(boot_stored(), BOOT_SECOND_SLOT);
    worn_words = BIT(1) | BIT(5);
    assert(boot_store(first) && state_writes == 3 * BOOT_RECORD_WORDS);
    worn_words = UINT32_MAX;
    assert(!boot_store(boot_state_confirmed(first, BOOT_SECOND_SLOT)));
    assert(boot_state_same(boot_stored(), first));
}

static void test_the_running_slot_is_read_with_its_clock_on(void) {
    config = 0;
    assert(flash_running_slot() == BOOT_FIRST_SLOT && (clocks & SYSCFG_ENABLE));
    config = UFB;
    assert(flash_running_slot() == BOOT_SECOND_SLOT);
}

int main(void) {
    test_a_page_is_erased_and_programmed();
    test_errors_are_reported_and_leave_the_flash_locked();
    test_nothing_starts_out_of_range_or_over_another_operation();
    test_the_boot_state_is_stored_beside_the_newest();
    test_a_worn_record_is_stepped_over();
    test_the_running_slot_is_read_with_its_clock_on();
    puts("STM32 flash and boot state sequencing passed");
    return 0;
}
