#include "boot.h"
#include "crc.h"

#define RAM_ADDRESS UINT32_C(0x20000000)
#define RAM_END UINT32_C(0x20005000)

enum {
    STACK_ALIGNMENT = 8, THUMB = 1, IMAGE_CODE_OFFSET = IMAGE_HEADER_OFFSET + sizeof(ImageHeader),
    RECORD_SEQUENCE = 0, RECORD_CHOICE = 1, RECORD_CHECK = 2,
    CHOICE_TRIAL_SHIFT = 8, CHOICE_ATTEMPTS_SHIFT = 16, CHOICE_FIELD = 0xff
};

_Static_assert(sizeof(ImageHeader) == 20, "the packaging tool writes these fields by offset");
_Static_assert(IMAGE_CRC_WORD * 4 == IMAGE_HEADER_OFFSET + offsetof(ImageHeader, crc), "the CRC leaves itself out");
_Static_assert(sizeof(BootRecord) * BOOT_RECORDS <= BOOT_STATE_WORDS * 4, "the reserved end of a data EEPROM bank");

const ImageHeader *image_header(const uint32_t *image) {
    return (const ImageHeader *)(const void *)(image + IMAGE_VECTOR_WORDS);
}

static bool vectors_valid(const uint32_t *image, uint32_t length) {
    uint32_t stack = image[0], entry = image[1] - BOOT_IMAGE_ADDRESS;
    return stack > RAM_ADDRESS && stack <= RAM_END && stack % STACK_ALIGNMENT == 0 &&
           (entry & THUMB) && entry >= IMAGE_CODE_OFFSET && entry < length;
}

bool image_header_valid(const uint32_t *image) {
    const ImageHeader *header = image_header(image);
    uint32_t length = header->length;
    return header->magic == IMAGE_MAGIC && length >= 2 * IMAGE_PAGE_BYTES && length <= IMAGE_BYTES_MAX &&
           length % IMAGE_PAGE_BYTES == 0 && vectors_valid(image, length);
}

bool image_intact(const uint32_t *image) {
    if (!image_header_valid(image)) return false;
    const ImageHeader *header = image_header(image);
    return boot_crc32(image, header->length / sizeof(uint32_t), IMAGE_CRC_WORD) == header->crc;
}

static uint32_t record_check(const BootRecord *record) {
    return boot_crc32(record->words, RECORD_CHECK, RECORD_CHECK);
}

BootRecord boot_record(BootState state) {
    BootRecord record;
    record.words[RECORD_SEQUENCE] = state.sequence;
    record.words[RECORD_CHOICE] = (uint32_t)state.slot | (uint32_t)state.trial << CHOICE_TRIAL_SHIFT |
                                  (uint32_t)state.attempts << CHOICE_ATTEMPTS_SHIFT;
    record.words[RECORD_CHECK] = record_check(&record);
    return record;
}

static bool state_possible(BootState state) {
    return (state.slot == BOOT_FIRST_SLOT || state.slot == BOOT_SECOND_SLOT) &&
           state.attempts <= (state.trial ? BOOT_ATTEMPTS : 0);
}

static bool record_read(const BootRecord *record, BootState *state) {
    uint32_t choice = record->words[RECORD_CHOICE];
    state->sequence = record->words[RECORD_SEQUENCE];
    state->slot = (uint8_t)(choice & CHOICE_FIELD);
    state->trial = (choice >> CHOICE_TRIAL_SHIFT & CHOICE_FIELD) != 0;
    state->attempts = (uint8_t)(choice >> CHOICE_ATTEMPTS_SHIFT & CHOICE_FIELD);
    return record->words[RECORD_CHECK] == record_check(record) && state_possible(*state) &&
           boot_record(*state).words[RECORD_CHOICE] == choice;
}

static bool newer(uint32_t a, uint32_t b) {
    return (int32_t)(a - b) > 0;
}

static unsigned newest_place(const BootRecord *bank, BootState *newest) {
    unsigned place = BOOT_RECORDS;
    for (unsigned at = 0; at < BOOT_RECORDS; ++at) {
        BootState state;
        if (!record_read(&bank[at], &state)) continue;
        if (place < BOOT_RECORDS && !newer(state.sequence, newest->sequence)) continue;
        place = at;
        *newest = state;
    }
    return place;
}

BootState boot_state_newest(const BootRecord low[BOOT_RECORDS], const BootRecord high[BOOT_RECORDS]) {
    BootState a, b;
    bool in_low = newest_place(low, &a) < BOOT_RECORDS, in_high = newest_place(high, &b) < BOOT_RECORDS;
    if (in_low && (!in_high || newer(a.sequence, b.sequence))) return a;
    return in_high ? b : (BootState){.slot = BOOT_FIRST_SLOT};
}

unsigned boot_state_place(const BootRecord written[BOOT_RECORDS], unsigned retry) {
    BootState newest;
    unsigned place = newest_place(written, &newest);
    unsigned next = (place < BOOT_RECORDS ? place + 1 : 0) + retry;
    return next < BOOT_RECORDS ? next : next - BOOT_RECORDS;
}

bool boot_state_same(BootState a, BootState b) {
    return a.sequence == b.sequence && a.slot == b.slot && a.attempts == b.attempts && a.trial == b.trial;
}

BootState boot_state_trial(BootState now, unsigned slot) {
    return (BootState){.sequence = now.sequence + 1, .slot = (uint8_t)slot, .attempts = BOOT_ATTEMPTS, .trial = true};
}

BootState boot_state_confirmed(BootState now, unsigned running) {
    return (BootState){.sequence = now.sequence + 1, .slot = (uint8_t)running};
}

static BootPlan attempt(BootState now) {
    ++now.sequence;
    --now.attempts;
    return (BootPlan){.state = now, .store = true};
}

BootPlan boot_decide(BootState now, BootSlotValid valid) {
    unsigned other = BOOT_FIRST_SLOT + BOOT_SECOND_SLOT - now.slot;
    bool exhausted = now.trial && !now.attempts;
    if (!exhausted && valid(now.slot)) return now.trial ? attempt(now) : (BootPlan){.state = now};
    if (valid(other)) return (BootPlan){.state = boot_state_confirmed(now, other), .store = true};
    if (exhausted && valid(now.slot)) return (BootPlan){.state = boot_state_confirmed(now, now.slot), .store = true};
    return (BootPlan){.state = {.sequence = now.sequence, .slot = BOOT_NO_SLOT}};
}

BootPlan boot_decide_unstored(BootPlan plan, BootSlotValid valid) {
    unsigned other = BOOT_FIRST_SLOT + BOOT_SECOND_SLOT - plan.state.slot;
    plan.store = false;
    if (plan.state.trial && valid(other)) plan.state = boot_state_confirmed(plan.state, other);
    return plan;
}
