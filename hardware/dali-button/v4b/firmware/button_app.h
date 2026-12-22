#ifndef DB4B_BUTTON_APP_H
#define DB4B_BUTTON_APP_H

#include "flash_port.h"
#include "nv.h"
#include "wire.h"

typedef enum { APP_IMAGE_BUSY, APP_IMAGE_AUTHENTIC, APP_IMAGE_REFUSED } AppImage;
typedef enum { APP_PAGE_OPEN, APP_PAGE_WRITTEN, APP_PAGE_FAILED } AppPage;

typedef struct {
    uint32_t now, store_at;
    uint16_t store_mv;
    bool clock_ok;
} AppPower;

typedef struct {
    NvStore nv;
    uint32_t page[BUTTON_PAGE_WORDS];
    uint32_t page_index, sample_used, io_at, restart_at, lights_at, trial_until;
    uint8_t duty[BUTTON_LIGHTS], page_step, page_failures;
    AppPage page_result;
    AppImage verdict;
    bool page_loaded, flash_busy, discarding, checking, restarting, confirmed, visited, settings_storing;
} ButtonApp;

static inline bool reached(uint32_t now, uint32_t at) {
    return now - at < UINT32_C(0x80000000);
}

static inline uint32_t sooner(uint32_t now, uint32_t a, uint32_t b) {
    if (reached(now, a) || reached(now, b)) return now;
    return a - now < b - now ? a : b;
}

void button_app_boot(ButtonApp *app, Board *b, const ButtonIdentity *identity, uint32_t now, uint32_t entropy);
uint32_t button_app_service(ButtonApp *app, Board *b, const AppPower *power, uint32_t next);

bool app_port_hold_core(const Board *b);
void app_port_release_core(void);
bool app_port_reserve(Board *b, uint32_t now);
void app_port_release(Board *b);
void app_port_lights(const uint8_t duty[BUTTON_LIGHTS]);
AppImage app_port_check_image(uint32_t pages);
bool app_port_on_trial(void);
bool app_port_confirm(void);
void app_port_restart(bool new_image);

#endif
