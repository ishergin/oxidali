#include "image.h"
#include "button.h"
#include "uECC.h"

const uint8_t image_public_key[IMAGE_KEY_BYTES] = {DB4B_PUBLIC_KEY};

static bool key_present(const uint8_t key[IMAGE_KEY_BYTES]) {
    uint8_t any = 0;
    for (unsigned at = 0; at < IMAGE_KEY_BYTES; ++at) any |= key[at];
    return any != 0;
}

static unsigned version(const uint8_t bytes[2]) {
    return (unsigned)bytes[0] << 8 | bytes[1];
}

static bool hardware_fits(const ImageHeader *header) {
    static const uint8_t own[2] = {DB4B_HARDWARE_MAJOR, DB4B_HARDWARE_MINOR};
    return version(header->hardware_min) <= version(own) && version(own) <= version(header->hardware_max);
}

static bool signature_valid(const uint8_t *slot, uint32_t length, const uint8_t key[IMAGE_KEY_BYTES]) {
    uint8_t digest[BUTTON_DIGEST_BYTES];
    button_sha256(slot, length, digest);
    return uECC_verify(key, digest, sizeof(digest), slot + length, uECC_secp256r1()) == 1;
}

ImageResult image_check(const uint8_t *slot, uint32_t pages, const uint8_t public_key[IMAGE_KEY_BYTES]) {
    const uint32_t *image = (const uint32_t *)(const void *)slot;
    const ImageHeader *header = image_header(image);
    if (!key_present(public_key)) return IMAGE_UPDATES_REFUSED;
    if (!image_header_valid(image)) return IMAGE_BAD_HEADER;
    if (header->length / IMAGE_PAGE_BYTES + IMAGE_SIGNATURE_PAGES != pages) return IMAGE_WRONG_LENGTH;
    if (!hardware_fits(header)) return IMAGE_WRONG_HARDWARE;
    if (!image_intact(image)) return IMAGE_BAD_CRC;
    return signature_valid(slot, header->length, public_key) ? IMAGE_AUTHENTIC : IMAGE_BAD_SIGNATURE;
}
