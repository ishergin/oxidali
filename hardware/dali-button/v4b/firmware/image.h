#ifndef DB4B_IMAGE_H
#define DB4B_IMAGE_H

#include "boot.h"

#ifndef DB4B_HARDWARE_MAJOR
#define DB4B_HARDWARE_MAJOR 4
#endif
#ifndef DB4B_HARDWARE_MINOR
#define DB4B_HARDWARE_MINOR 1
#endif

typedef enum {
    IMAGE_INTACT, IMAGE_BAD_HEADER, IMAGE_WRONG_LENGTH, IMAGE_WRONG_HARDWARE, IMAGE_BAD_CRC
} ImageResult;

ImageResult image_check(const uint32_t *image, uint32_t pages);

#endif
