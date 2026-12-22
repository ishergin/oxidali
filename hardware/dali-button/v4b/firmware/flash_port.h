#ifndef DB4B_FLASH_PORT_H
#define DB4B_FLASH_PORT_H

#include <stdbool.h>
#include <stdint.h>

typedef enum { FLASH_BUSY, FLASH_DONE, FLASH_ERROR } FlashIo;

bool flash_begin_erase(uint32_t page);
bool flash_begin_half(uint32_t page, unsigned half, const uint32_t *words);
bool flash_begin_state(unsigned index, uint32_t value);
FlashIo flash_poll(void);
bool flash_page_matches(uint32_t page, const uint32_t *words);
unsigned flash_running_slot(void);

#endif
