#ifndef DB4B_IMAGE_H
#define DB4B_IMAGE_H

#include "boot.h"

#ifndef DB4B_HARDWARE_MAJOR
#define DB4B_HARDWARE_MAJOR 4
#endif
#ifndef DB4B_HARDWARE_MINOR
#define DB4B_HARDWARE_MINOR 1
#endif
#ifndef DB4B_PUBLIC_KEY
#define DB4B_PUBLIC_KEY 0
#endif

enum { IMAGE_KEY_BYTES = 64, IMAGE_SIGNATURE_BYTES = 64 };

typedef enum {
    IMAGE_AUTHENTIC, IMAGE_UPDATES_REFUSED, IMAGE_BAD_HEADER, IMAGE_WRONG_LENGTH, IMAGE_WRONG_HARDWARE,
    IMAGE_BAD_CRC, IMAGE_BAD_SIGNATURE
} ImageResult;

extern const uint8_t image_public_key[IMAGE_KEY_BYTES];

ImageResult image_check(const uint8_t *slot, uint32_t pages, const uint8_t public_key[IMAGE_KEY_BYTES]);

#endif
