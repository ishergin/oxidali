#include <stddef.h>
#include "boot_app.h"
#include "button_nfc.h"
#include "image.h"
#include "store.h"

#define NFC_STORAGE static _Thread_local
#define NFC_PROVISION 0
#include "nfc.c"

static _Thread_local uint32_t service_time;

static bool slot_valid(unsigned slot) {
    return image_intact(sim_memory(slot == BOOT_SECOND_SLOT ? BOOT_OTHER_ADDRESS : BOOT_IMAGE_ADDRESS));
}

unsigned sim_choose_slot(void) {
    bool trial;
    return boot_choose(slot_valid, &trial);
}

bool sim_try_other_slot(void) { return boot_app_try_other(); }
bool app_port_on_trial(void) { return boot_app_on_trial(); }
bool app_port_confirm(void) { return boot_app_confirm(); }

size_t sim_board_bytes(void) { return sizeof(Board); }
size_t sim_app_bytes(void) { return sizeof(ButtonApp) + sizeof(NfcTag); }

void sim_boot(Board *b, ButtonApp *app, const ButtonIdentity *identity, uint32_t now, uint32_t entropy, bool high) {
    board_init(b, now, false, entropy);
    b->high = b->raw = high;
    button_app_boot(app, b, identity, now, entropy);
    nfc_init();
    *(NfcTag *)(app + 1) = tag;
}

void sim_edge(Board *b, uint32_t at, bool high) { board_rx_edge(b, at, high); }

void sim_run(Board *b, uint32_t now, bool high) {
    if (high == b->high) board_rx_idle(b, now);
    board_run(b, now, high);
}

void sim_keys(Board *b, uint32_t now, unsigned pressed) { board_keys(b, now, pressed); }

void sim_supply(Board *b, bool clock_ok, uint16_t store_mv, uint32_t now) {
    (void)store_apply(b, clock_ok, store_mv, 0, now);
}

uint32_t sim_deadline(const Board *b, uint32_t now) { return board_deadline(b, now); }
bool sim_drives(const Board *b) { return b->drive; }
bool sim_hears_high(const Board *b) { return b->high; }

uint32_t sim_service(ButtonApp *app, Board *b, const AppPower *power, uint32_t next) {
    service_time = power->now;
    tag = *(NfcTag *)(app + 1);
    next = button_nfc_service(app, b, power, button_app_service(app, b, power, next));
    *(NfcTag *)(app + 1) = tag;
    return next;
}

AppImage app_port_check_image(uint32_t pages) {
    if (!pages) return APP_IMAGE_REFUSED;
    return image_check(sim_memory(BOOT_OTHER_ADDRESS), pages) == IMAGE_INTACT ? APP_IMAGE_INTACT : APP_IMAGE_REFUSED;
}

uint32_t app_port_now(void) { return service_time; }

bool app_port_reserve(Board *b, uint32_t now) {
    bool permitted = board_line_free(b, now);
    if (permitted) b->persistence_busy = true;
    return permitted;
}

void app_port_release(Board *b) { b->persistence_busy = false; }
bool app_port_hold_core(const Board *b) { return !board_transmitting(b); }
void app_port_release_core(void) {}
