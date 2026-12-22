#include "image.h"

static unsigned version(const uint8_t bytes[2]) {
    return (unsigned)bytes[0] << 8 | bytes[1];
}

static bool hardware_fits(const ImageHeader *header) {
    static const uint8_t own[2] = {DB4B_HARDWARE_MAJOR, DB4B_HARDWARE_MINOR};
    return version(header->hardware_min) <= version(own) && version(own) <= version(header->hardware_max);
}

ImageResult image_check(const uint32_t *image, uint32_t pages) {
    const ImageHeader *header = image_header(image);
    if (!image_header_valid(image)) return IMAGE_BAD_HEADER;
    if (header->length / IMAGE_PAGE_BYTES != pages) return IMAGE_WRONG_LENGTH;
    if (!hardware_fits(header)) return IMAGE_WRONG_HARDWARE;
    return image_intact(image) ? IMAGE_INTACT : IMAGE_BAD_CRC;
}
