#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "button.h"
#include "crc.h"
#include "image.h"

enum {
    SLOT_WORDS = IMAGE_SLOT_PAGES * BUTTON_PAGE_WORDS,
    LINE_MAX_BYTES = 512, LINE_DATA_AT = 7, SEPARATOR_LENGTH = 20, LENGTH_WORD = IMAGE_VECTOR_WORDS + 1
};

static const ButtonIdentity identity = {
    .gtin = {0x03, 0xa6, 0x32, 0x70, 0x5c, 0x35}, .firmware = {1, 1}, .serial = {1},
    .hardware = {DB4B_HARDWARE_MAJOR, DB4B_HARDWARE_MINOR}
};
static uint32_t good[SLOT_WORDS], slot[SLOT_WORDS];
static uint32_t pages;

static size_t load(const char *directory, const char *name, void *to, size_t room) {
    char path[1024];
    snprintf(path, sizeof(path), "%s/%s", directory, name);
    FILE *file = fopen(path, "rb");
    assert(file);
    size_t bytes = fread(to, 1, room, file);
    fclose(file);
    return bytes;
}

static ImageResult check(const uint32_t *image, uint32_t count) {
    return image_check(image, count);
}

static ImageResult check_flipped(uint32_t byte, unsigned bit) {
    memcpy(slot, good, sizeof(slot));
    ((uint8_t *)slot)[byte] ^= (uint8_t)(1u << bit);
    return check(slot, pages);
}

static void reseal(uint32_t *image) {
    image[IMAGE_CRC_WORD] = boot_crc32(image, image[LENGTH_WORD] / 4, IMAGE_CRC_WORD);
}

static void test_the_packed_image_is_intact(void) {
    assert(check(good, pages) == IMAGE_INTACT);
}

static void test_a_flipped_bit_is_noticed(void) {
    const uint32_t length = image_header(good)->length;
    for (uint32_t byte = sizeof(ImageHeader) + IMAGE_HEADER_OFFSET; byte < length; byte += 97)
        assert(check_flipped(byte, byte % 8) == IMAGE_BAD_CRC);
    assert(check_flipped(IMAGE_HEADER_OFFSET, 0) == IMAGE_BAD_HEADER);
}

static void test_a_wrong_length_is_refused(void) {
    assert(check(good, pages - 1) == IMAGE_WRONG_LENGTH && check(good, pages + 1) == IMAGE_WRONG_LENGTH);
    memcpy(slot, good, sizeof(slot));
    slot[LENGTH_WORD] += IMAGE_PAGE_BYTES;
    reseal(slot);
    assert(check(slot, pages) == IMAGE_WRONG_LENGTH);
}

static void test_other_hardware_is_refused(const char *directory) {
    size_t bytes = load(directory, "other-hardware.bin", slot, sizeof(slot));
    assert(check(slot, (uint32_t)bytes / IMAGE_PAGE_BYTES) == IMAGE_WRONG_HARDWARE);
}

static uint32_t line_bytes(const char *line, uint8_t *bytes) {
    uint32_t count = 0;
    for (unsigned value; sscanf(line + LINE_DATA_AT + 2 * count, "%2x", &value) == 1; ++count) bytes[count] = (uint8_t)value;
    return count;
}

static void program_waiting_page(ButtonCore *core) {
    uint32_t index, data[BUTTON_PAGE_WORDS];
    if (!button_page(core, &index, data)) return;
    assert(index < IMAGE_SLOT_PAGES);
    memcpy(&slot[index * BUTTON_PAGE_WORDS], data, sizeof(data));
    button_page_done(core, index, true);
}

static uint32_t receive_blocks(ButtonCore *core, FILE *file) {
    char line[LINE_MAX_BYTES];
    do assert(fgets(line, sizeof(line), file)); while (strspn(line, "-") != SEPARATOR_LENGTH);
    uint32_t number = 0;
    for (; fgets(line, sizeof(line), file); ++number) {
        uint8_t bytes[LINE_MAX_BYTES];
        assert(strtoul(line, 0, 16) == number);
        assert(button_offer_block(core, number, bytes, line_bytes(line, bytes)));
        program_waiting_page(core);
    }
    return number;
}

static void test_the_package_passes_the_receiver(const char *directory) {
    static ButtonCore core;
    char path[1024];
    snprintf(path, sizeof(path), "%s/update.txt", directory);
    FILE *file = fopen(path, "rb");
    assert(file);
    memset(slot, 0, sizeof(slot));
    button_start(&core, &identity, 0, 0, 0, 1);
    assert(receive_blocks(&core, file) == pages + 1);
    fclose(file);
    assert(button_install(&core) && button_restart(&core) == BUTTON_KEEP_RUNNING);
    assert(button_pages_to_check(&core) == pages && !memcmp(slot, good, sizeof(slot)));
    button_checked(&core, check(slot, button_pages_to_check(&core)) == IMAGE_INTACT);
    assert(button_restart(&core) == BUTTON_RESTART_NEW);
}

int main(int count, char **arguments) {
    assert(count == 2);
    const char *directory = arguments[1];
    pages = (uint32_t)load(directory, "image.bin", good, sizeof(good)) / IMAGE_PAGE_BYTES;
    test_the_packed_image_is_intact();
    test_a_flipped_bit_is_noticed();
    test_a_wrong_length_is_refused();
    test_other_hardware_is_refused(directory);
    test_the_package_passes_the_receiver(directory);
    puts("image checks and the package transfer passed");
    return 0;
}
