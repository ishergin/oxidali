#include "boot_store.h"
#include "flash_port.h"

#ifndef BOOT_RECORDS_AT
#define BOOT_RECORDS_AT(address) ((const BootRecord *)(uintptr_t)(address))
#endif

enum { STORE_PLACES = 3 };

BootState boot_stored(void) {
    return boot_state_newest(BOOT_RECORDS_AT(BOOT_STATE_LOW_ADDRESS), BOOT_RECORDS_AT(BOOT_STATE_HIGH_ADDRESS));
}

static bool write_word(unsigned index, uint32_t value) {
    if (!flash_begin_state(index, value)) return false;
    FlashIo io;
    do io = flash_poll(); while (io == FLASH_BUSY);
    return io == FLASH_DONE;
}

static bool write_record(unsigned place, const BootRecord *record) {
    for (unsigned at = 0; at < BOOT_RECORD_WORDS; ++at)
        if (!write_word(place * BOOT_RECORD_WORDS + at, record->words[at])) return false;
    return true;
}

bool boot_store(BootState next) {
    const BootRecord record = boot_record(next);
    for (unsigned retry = 0; retry < STORE_PLACES; ++retry) {
        unsigned place = boot_state_place(BOOT_RECORDS_AT(BOOT_STATE_HIGH_ADDRESS), retry);
        if (write_record(place, &record) && boot_state_same(boot_stored(), next)) return true;
    }
    return false;
}
