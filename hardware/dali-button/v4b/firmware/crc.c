#include "crc.h"

#define CRC32_REFLECTED UINT32_C(0xedb88320)

enum { WORD_BITS = 32 };

static uint32_t crc_word(uint32_t crc, uint32_t word) {
    crc ^= word;
    for (unsigned bit = 0; bit < WORD_BITS; ++bit) crc = crc >> 1 ^ (crc & 1 ? CRC32_REFLECTED : 0);
    return crc;
}

uint32_t boot_crc32(const uint32_t *words, uint32_t count, uint32_t left_out) {
    uint32_t crc = UINT32_MAX;
    for (uint32_t at = 0; at < count; ++at)
        if (at != left_out) crc = crc_word(crc, words[at]);
    return ~crc;
}
