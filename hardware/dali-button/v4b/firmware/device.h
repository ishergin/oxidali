#ifndef DB4B_DEVICE_H
#define DB4B_DEVICE_H

#include <stdbool.h>
#include <stdint.h>

enum { DEVICE_BUTTONS = 4, DEVICE_NO_REPLY = -1, DEVICE_MASK = 255, DEVICE_NO_EVENT = -1 };
typedef enum { DEVICE_DISABLED, DEVICE_ENABLED, DEVICE_WITHDRAWN } Initialisation;
typedef enum {
    BUTTON_RELEASED = 0, BUTTON_PRESSED = 1, BUTTON_SHORT = 2,
    BUTTON_DOUBLE = 5, BUTTON_LONG_START = 9, BUTTON_LONG_REPEAT = 11,
    BUTTON_LONG_STOP = 12, BUTTON_FREE = 14, BUTTON_STUCK = 15
} ButtonEvent;

typedef struct {
    uint8_t groups[3], filter, priority, scheme, short_time, double_time, repeat_time, stuck_time;
    bool active;
} ButtonConfig;

typedef struct {
    uint32_t changed, short_at, repeat_at, stuck_at, double_at;
    bool raw, stable, sampled, armed, tracking, long_press, double_press, waiting_double, stuck;
} ButtonState;

typedef struct {
    ButtonConfig config[DEVICE_BUTTONS];
    ButtonState button[DEVICE_BUTTONS];
    uint32_t random_address, search_address, initialised_at, quiescent_at, groups;
    uint32_t previous_frame, previous_end, revision, save_requests;
    uint16_t mixed_answers;
    uint8_t address, dtr[3];
    Initialisation initialisation;
    bool previous_valid, quiescent, power_cycle_seen;
} Device;

enum { DEVICE_NV_WORDS = 13 };
typedef struct { uint32_t words[DEVICE_NV_WORDS]; } DeviceNv;

void device_nv_snapshot(const volatile Device *d, DeviceNv *image);
bool device_nv_restore(Device *d, const DeviceNv *image);
void device_init(Device *d);
void device_expire(Device *d, uint32_t now);
void device_interrupt(Device *d);
void device_cancel_keys(Device *d);
int device_command(Device *d, uint32_t word, unsigned bits, uint32_t start, uint32_t end, uint32_t entropy);
uint32_t device_event_frame(const Device *d, unsigned key, unsigned event);
bool device_event_enabled(const Device *d, unsigned key, unsigned event);
int device_key(Device *d, unsigned key, uint32_t now, bool pressed);

#endif
