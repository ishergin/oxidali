#ifndef DB4B_CRC_H
#define DB4B_CRC_H

#include <stdint.h>

uint32_t boot_crc32(const uint32_t *words, uint32_t count, uint32_t left_out);

#endif
