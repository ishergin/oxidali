#include "nv.h"
#include "app_hw.h"

#define FLASH(offset) REG(UINT32_C(0x40022000), offset)

enum {
    FLASH_PECR = 0x04, FLASH_PEKEYR = 0x0c, FLASH_SR = 0x18,
    EEPROM_BASE = 0x08080000, EEPROM_BANK_BYTES = 0xc00,
    PELOCK = BIT(0), PRGLOCK = BIT(1), OPTLOCK = BIT(2), BSY = BIT(0), EOP = BIT(1),
    ERRORS = BIT(8) | BIT(9) | BIT(10) | BIT(11) | BIT(13) | BIT(16) | BIT(17),
    FLASH_PEKEY1 = UINT32_C(0x89abcdef), FLASH_PEKEY2 = UINT32_C(0x02030405)
};

_Static_assert(NV_BANK_WORDS * 4 == EEPROM_BANK_BYTES, "one data EEPROM bank");

bool nv_port_init(void) {
    return !(FLASH(FLASH_SR) & BSY);
}

static uintptr_t bank_address(NvBank bank) {
    return (uintptr_t)EEPROM_BASE + (bank == NV_WRITE_BANK ? EEPROM_BANK_BYTES : 0u);
}

uint32_t nv_port_read(NvBank bank, unsigned index) {
    return REG(bank_address(bank), index * sizeof(uint32_t));
}

static bool unlocked(void) {
    if (!(FLASH(FLASH_PECR) & PELOCK)) return true;
    FLASH(FLASH_PEKEYR) = FLASH_PEKEY1;
    FLASH(FLASH_PEKEYR) = FLASH_PEKEY2;
    return !(FLASH(FLASH_PECR) & PELOCK);
}

bool nv_port_begin(unsigned index, uint32_t value) {
    if (index >= NV_BANK_WORDS || (FLASH(FLASH_SR) & BSY)) return false;
    if (!unlocked()) return false;
    FLASH(FLASH_PECR) = PRGLOCK | OPTLOCK;
    FLASH(FLASH_SR) = ERRORS | EOP;
    REG(bank_address(NV_WRITE_BANK), index * sizeof(uint32_t)) = value;
    return true;
}

NvIo nv_port_poll(void) {
    uint32_t status = FLASH(FLASH_SR);
    if (status & BSY) return NV_IO_BUSY;
    FLASH(FLASH_PECR) = PELOCK | PRGLOCK | OPTLOCK;
    FLASH(FLASH_SR) = ERRORS | EOP;
    return status & ERRORS ? NV_IO_ERROR : NV_IO_DONE;
}
