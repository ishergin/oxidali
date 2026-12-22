#ifndef DB4B_BUTTON_H
#define DB4B_BUTTON_H

#include <stdbool.h>
#include <stdint.h>

enum {
    BUTTON_CORE_WORDS = 320, BUTTON_VARIABLE_WORDS = 13, BUTTON_SETTING_WORDS = 30, BUTTON_LIGHTS = 4,
    BUTTON_NO_REPLY = -1, BUTTON_VIOLATION = 256,
    BUTTON_SETTINGS_BYTES = 116, BUTTON_PAGE_WORDS = 32, BUTTON_DIGEST_BYTES = 32,
    BUTTON_UID_WORDS = 3, BUTTON_SERIAL_BYTES = 8,
    BUTTON_KEEP_RUNNING = 0, BUTTON_RESTART_SAME = 1, BUTTON_RESTART_NEW = 2,
    BUTTON_UPDATE_NONE = 0, BUTTON_UPDATE_RECEIVING = 1, BUTTON_UPDATE_STORING = 2,
    BUTTON_UPDATE_CHECKING = 3, BUTTON_UPDATE_READY = 4,
    BUTTON_UNSAVED_VARIABLES = 1, BUTTON_UNSAVED_SETTINGS = 2, BUTTON_SAVE_NOW = 4
};

typedef struct { uint32_t words[BUTTON_CORE_WORDS]; } ButtonCore;
typedef struct { uint32_t data; uint8_t bits, priority; bool expects_answer; } ButtonTransmit;
typedef struct { uint8_t gtin[6], firmware[2], serial[BUTTON_SERIAL_BYTES], hardware[2]; } ButtonIdentity;

void button_start(ButtonCore *core, const ButtonIdentity *identity, const uint32_t *variables,
                  const uint32_t *settings, uint32_t now, uint32_t entropy);
void button_power_cycle(ButtonCore *core, uint32_t now, uint32_t entropy);
void button_bus_down(ButtonCore *core);
void button_reception_interrupted(ButtonCore *core);
int32_t button_receive(ButtonCore *core, uint32_t data, uint32_t bits, uint32_t start, uint32_t end, uint32_t entropy);
void button_inputs(ButtonCore *core, uint32_t now, uint32_t pressed);
bool button_next(ButtonCore *core, uint32_t now, ButtonTransmit *out);
void button_transmitted(ButtonCore *core, uint32_t now, bool sent, int32_t answer);
void button_supply(ButtonCore *core, uint32_t store_mv);
void button_lights(ButtonCore *core, uint32_t now, uint8_t duty[BUTTON_LIGHTS]);
uint32_t button_unsaved(ButtonCore *core);
void button_saved(ButtonCore *core, uint32_t flags);
void button_variables(ButtonCore *core, uint32_t record[BUTTON_VARIABLE_WORDS]);
void button_settings(ButtonCore *core, uint32_t record[BUTTON_SETTING_WORDS]);
uint32_t button_address(ButtonCore *core);
bool button_has_encoder(ButtonCore *core);
bool button_offer_settings(ButtonCore *core, const uint8_t bytes[BUTTON_SETTINGS_BYTES], uint32_t now);
bool button_offer_block(ButtonCore *core, uint32_t number, const uint8_t *bytes, uint32_t length);
bool button_install(ButtonCore *core);
uint32_t button_update_progress(ButtonCore *core);
bool button_page(ButtonCore *core, uint32_t *index, uint32_t data[BUTTON_PAGE_WORDS]);
void button_page_done(ButtonCore *core, uint32_t index, bool written);
uint32_t button_pages_to_check(ButtonCore *core);
void button_checked(ButtonCore *core, bool authentic);
uint32_t button_restart(ButtonCore *core);
void button_sha256(const uint8_t *message, uint32_t length, uint8_t digest[BUTTON_DIGEST_BYTES]);
void button_serial(const uint32_t uid[BUTTON_UID_WORDS], uint8_t serial[BUTTON_SERIAL_BYTES]);

#endif
