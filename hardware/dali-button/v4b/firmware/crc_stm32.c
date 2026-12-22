#include "app_hw.h"
#include "crc.h"

#define CRC(offset) REG(UINT32_C(0x40023000), offset)

enum {
    RCC_AHBENR = 0x30, CRC_ENABLE = BIT(12), CRC_DR = 0x00, CRC_CR = 0x08,
    CRC_RESET = BIT(0), CRC_REVERSE_IN_WORD = 3 << 5, CRC_REVERSE_OUT = BIT(7)
};

uint32_t boot_crc32(const uint32_t *words, uint32_t count, uint32_t left_out) {
    RCC(RCC_AHBENR) |= CRC_ENABLE;
    (void)RCC(RCC_AHBENR);
    CRC(CRC_CR) = CRC_REVERSE_OUT | CRC_REVERSE_IN_WORD | CRC_RESET;
    for (uint32_t at = 0; at < count; ++at)
        if (at != left_out) CRC(CRC_DR) = words[at];
    uint32_t crc = ~CRC(CRC_DR);
    RCC(RCC_AHBENR) &= ~(uint32_t)CRC_ENABLE;
    return crc;
}
