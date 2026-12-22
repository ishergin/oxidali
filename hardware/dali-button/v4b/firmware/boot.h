#ifndef DB4B_BOOT_H
#define DB4B_BOOT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define BOOT_IMAGE_ADDRESS UINT32_C(0x08001000)
#define BOOT_OTHER_ADDRESS UINT32_C(0x08019000)
#define BOOT_STATE_LOW_ADDRESS UINT32_C(0x08080b80)
#define BOOT_STATE_HIGH_ADDRESS UINT32_C(0x08081780)
#define IMAGE_MAGIC UINT32_C(0x42344244)
#define IMAGE_HEADER_RESERVED { .magic = IMAGE_MAGIC }

enum {
    IMAGE_PAGE_BYTES = 128, IMAGE_SLOT_PAGES = 736, IMAGE_SIGNATURE_PAGES = 1,
    IMAGE_VECTOR_WORDS = 48, IMAGE_HEADER_OFFSET = IMAGE_VECTOR_WORDS * 4, IMAGE_CRC_WORD = IMAGE_VECTOR_WORDS + 4,
    IMAGE_BYTES_MAX = (IMAGE_SLOT_PAGES - IMAGE_SIGNATURE_PAGES) * IMAGE_PAGE_BYTES,
    BOOT_NO_SLOT = 0, BOOT_FIRST_SLOT = 1, BOOT_SECOND_SLOT = 2, BOOT_ATTEMPTS = 3,
    BOOT_STATE_WORDS = 32, BOOT_RECORD_WORDS = 3, BOOT_RECORDS = BOOT_STATE_WORDS / BOOT_RECORD_WORDS
};

typedef struct {
    uint32_t magic, length;
    uint8_t firmware[2], hardware_min[2], hardware_max[2], reserved[2];
    uint32_t crc;
} ImageHeader;

typedef struct { uint32_t sequence; uint8_t slot, attempts; bool trial; } BootState;
typedef struct { uint32_t words[BOOT_RECORD_WORDS]; } BootRecord;
typedef struct { BootState state; bool store; } BootPlan;
typedef bool (*BootSlotValid)(unsigned slot);

const ImageHeader *image_header(const uint32_t *image);
bool image_header_valid(const uint32_t *image);
bool image_intact(const uint32_t *image);

BootRecord boot_record(BootState state);
BootState boot_state_newest(const BootRecord low[BOOT_RECORDS], const BootRecord high[BOOT_RECORDS]);
unsigned boot_state_place(const BootRecord written[BOOT_RECORDS], unsigned retry);
bool boot_state_same(BootState a, BootState b);
BootState boot_state_trial(BootState now, unsigned slot);
BootState boot_state_confirmed(BootState now, unsigned running);

BootPlan boot_decide(BootState now, BootSlotValid valid);
BootPlan boot_decide_unstored(BootPlan plan, BootSlotValid valid);

#endif
