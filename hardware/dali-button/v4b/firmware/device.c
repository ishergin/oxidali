#include "device.h"

enum {
    DEVICE_ADDRESS_MAX = 63, RANDOM_MASK = 0xffffff, GROUP_MAX = 31, INSTANCE_TYPE = 1,
    SEND_TWICE_MIN_US = 2400, SEND_TWICE_MAX_US = 94000, MODE_TIMEOUT_US = 900000000,
    DEFAULT_FILTER = 0xf4, DEFAULT_PRIORITY = 3, DEFAULT_SHORT = 25, DEFAULT_REPEAT = 8,
    DEFAULT_STUCK = 20, MIN_SHORT = 10, MIN_DOUBLE = 10, MIN_REPEAT = 5, MIN_STUCK = 5,
    MAX_DOUBLE = 100, MAX_REPEAT = 100, TIMER_UNIT_US = 20000, STUCK_UNIT_US = 1000000,
    DEBOUNCE_TIME_US = 20000, YES = 255, SPECIAL = 0xc1, DEVICE = 0xfe, ALL_INSTANCES = 0xff,
    BROADCAST = 0xff, BROADCAST_UNADDRESSED = 0xfd, INITIALISE_UNADDRESSED = 0x7f
};

static bool reached(uint32_t now, uint32_t deadline) {
    return now - deadline < UINT32_C(0x80000000);
}

static ButtonConfig defaults(void) {
    return (ButtonConfig){.groups = {DEVICE_MASK, DEVICE_MASK, DEVICE_MASK}, .filter = DEFAULT_FILTER,
                          .priority = DEFAULT_PRIORITY, .short_time = DEFAULT_SHORT,
                          .repeat_time = DEFAULT_REPEAT, .stuck_time = DEFAULT_STUCK, .active = true};
}

void device_init(Device *d) {
    *d = (Device){.address = DEVICE_MASK, .random_address = RANDOM_MASK, .search_address = RANDOM_MASK,
                  .power_cycle_seen = true};
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) d->config[i] = defaults();
}

void device_expire(Device *d, uint32_t now) {
    if (d->initialisation != DEVICE_DISABLED && now - d->initialised_at >= MODE_TIMEOUT_US)
        d->initialisation = DEVICE_DISABLED;
    if (d->quiescent && now - d->quiescent_at >= MODE_TIMEOUT_US) d->quiescent = false;
}

void device_interrupt(Device *d) {
    d->previous_valid = false;
}

void device_cancel_keys(Device *d) {
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) {
        ButtonState *b = &d->button[i];
        b->armed = !b->stable && !b->raw;
        b->tracking = false;
        b->waiting_double = false;
        b->long_press = false;
        b->double_press = false;
        b->stuck = false;
    }
}

static bool valid_address(unsigned value) {
    return value <= DEVICE_ADDRESS_MAX || value == DEVICE_MASK;
}

static void validate_scheme(Device *d, unsigned key) {
    ButtonConfig *c = &d->config[key];
    if (((c->scheme == 1 || c->scheme == 2) && d->address == DEVICE_MASK) ||
        (c->scheme == 3 && !d->groups) || (c->scheme == 4 && c->groups[0] == DEVICE_MASK))
        c->scheme = 0;
}

static void validate_schemes(Device *d) {
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) validate_scheme(d, i);
}

static void set_address(Device *d, unsigned value) {
    if (!valid_address(value) || value == d->address) return;
    d->address = value;
    validate_schemes(d);
    ++d->revision;
}

enum { KEY_NV_BYTES = 11, NV_DEVICE_WORDS = 2 };
_Static_assert(NV_DEVICE_WORDS * 4 + DEVICE_BUTTONS * KEY_NV_BYTES == DEVICE_NV_WORDS * 4, "NV format");

static void pack_byte(DeviceNv *image, unsigned offset, uint8_t byte) {
    image->words[offset / 4] |= (uint32_t)byte << ((offset % 4) * 8);
}

static uint8_t unpack_byte(const DeviceNv *image, unsigned offset) {
    return image->words[offset / 4] >> ((offset % 4) * 8);
}

static void pack_key(DeviceNv *image, unsigned key, const volatile ButtonConfig *c) {
    uint8_t fields[KEY_NV_BYTES] = {c->groups[0], c->groups[1], c->groups[2], c->filter, c->priority,
                                    c->scheme, c->short_time, c->double_time, c->repeat_time, c->stuck_time,
                                    c->active};
    unsigned offset = NV_DEVICE_WORDS * 4 + key * KEY_NV_BYTES;
    for (unsigned i = 0; i < KEY_NV_BYTES; ++i) pack_byte(image, offset + i, fields[i]);
}

void device_nv_snapshot(const volatile Device *d, DeviceNv *image) {
    *image = (DeviceNv){0};
    image->words[0] = ((uint32_t)d->address << 24) | d->random_address;
    image->words[1] = d->groups;
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) pack_key(image, i, &d->config[i]);
}

static bool valid_group(unsigned value) {
    return value <= GROUP_MAX || value == DEVICE_MASK;
}

static bool valid_button(const uint8_t f[KEY_NV_BYTES], unsigned address, uint32_t groups) {
    if (!valid_group(f[0]) || !valid_group(f[1]) || !valid_group(f[2])) return false;
    if (f[4] < 2 || f[4] > 5 || f[5] > 4 || f[6] < MIN_SHORT || f[10] > 1) return false;
    if (f[7] && (f[7] < MIN_DOUBLE || f[7] > MAX_DOUBLE)) return false;
    if (f[8] < MIN_REPEAT || f[8] > MAX_REPEAT || f[9] < MIN_STUCK) return false;
    return !(((f[5] == 1 || f[5] == 2) && address == DEVICE_MASK) ||
             (f[5] == 3 && !groups) || (f[5] == 4 && f[0] == DEVICE_MASK));
}

static bool unpack_key(const DeviceNv *image, unsigned key, ButtonConfig *c) {
    uint8_t f[KEY_NV_BYTES];
    unsigned offset = NV_DEVICE_WORDS * 4 + key * KEY_NV_BYTES;
    for (unsigned i = 0; i < KEY_NV_BYTES; ++i) f[i] = unpack_byte(image, offset + i);
    if (!valid_button(f, image->words[0] >> 24, image->words[1])) return false;
    *c = (ButtonConfig){.groups = {f[0], f[1], f[2]}, .filter = f[3], .priority = f[4], .scheme = f[5],
                        .short_time = f[6], .double_time = f[7], .repeat_time = f[8], .stuck_time = f[9],
                        .active = f[10]};
    return true;
}

bool device_nv_restore(Device *d, const DeviceNv *image) {
    unsigned address = image->words[0] >> 24;
    if (!valid_address(address)) return false;
    ButtonConfig config[DEVICE_BUTTONS];
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i)
        if (!unpack_key(image, i, &config[i])) return false;
    d->address = address;
    d->random_address = image->words[0] & RANDOM_MASK;
    d->groups = image->words[1];
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) d->config[i] = config[i];
    return true;
}

static bool initialisation_match(const Device *d, unsigned value) {
    return value == DEVICE_MASK || (value == INITIALISE_UNADDRESSED && d->address == DEVICE_MASK)
        || (value <= DEVICE_ADDRESS_MAX && value == d->address);
}

static int initialisation_command(Device *d, unsigned op, unsigned value, bool twice, uint32_t now, uint32_t entropy) {
    if (op == 0 && !value) d->initialisation = DEVICE_DISABLED;
    if (op == 1 && twice && initialisation_match(d, value)) {
        if (d->initialisation == DEVICE_DISABLED) d->initialisation = DEVICE_ENABLED;
        d->initialised_at = now;
    }
    if (d->initialisation == DEVICE_DISABLED) return DEVICE_NO_REPLY;
    if (op == 2 && !value && twice) {
        uint32_t random = entropy & RANDOM_MASK;
        if (random == RANDOM_MASK) --random;
        if (random != d->random_address) { d->random_address = random; ++d->revision; }
    }
    if (op == 3 && !value && d->initialisation == DEVICE_ENABLED && d->random_address <= d->search_address)
        return YES;
    if (op == 4 && !value && d->initialisation == DEVICE_ENABLED && d->random_address == d->search_address)
        d->initialisation = DEVICE_WITHDRAWN;
    if (op >= 5 && op <= 7) {
        unsigned shift = (7 - op) * 8;
        d->search_address = (d->search_address & ~(UINT32_C(0xff) << shift)) | ((uint32_t)value << shift);
    }
    if (op == 9 && valid_address(value) && d->address == value) return YES;
    if (d->random_address == d->search_address) {
        if (op == 8) set_address(d, value);
        if (op == 10 && !value) return d->address;
    }
    return DEVICE_NO_REPLY;
}

static int special_command(Device *d, unsigned op, unsigned value, bool twice, uint32_t now, uint32_t entropy) {
    if (op >= 0x30 && op <= 0x32) d->dtr[op - 0x30] = value;
    if (op <= 0x0a) return initialisation_command(d, op, value, twice, now, entropy);
    return DEVICE_NO_REPLY;
}

static bool addressed(const Device *d, unsigned address) {
    if (!(address & 1)) return false;
    if (address == BROADCAST) return true;
    if (address == BROADCAST_UNADDRESSED) return d->address == DEVICE_MASK;
    if (address < 0x80) return (address >> 1) == d->address;
    return address < SPECIAL && (d->groups & (UINT32_C(1) << ((address >> 1) & GROUP_MAX)));
}

static bool instance_addressed(const ButtonConfig *c, unsigned key, unsigned address) {
    if (address < 32) return address == key;
    if (address == ALL_INSTANCES || address == (0xc0 | INSTANCE_TYPE)) return true;
    if (address < 0x80 || address >= 0xa0) return false;
    unsigned group = address & GROUP_MAX;
    return group == c->groups[0] || group == c->groups[1] || group == c->groups[2];
}

static bool instance_error(const Device *d, unsigned key) {
    return d->button[key].stuck && (d->config[key].filter & 0x80);
}

static bool reset_state(const Device *d) {
    if (d->groups || d->random_address != RANDOM_MASK) return false;
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) {
        const ButtonConfig *c = &d->config[i];
        if (c->groups[0] != DEVICE_MASK || c->groups[1] != DEVICE_MASK || c->groups[2] != DEVICE_MASK ||
            c->filter != DEFAULT_FILTER || c->priority != DEFAULT_PRIORITY || c->scheme ||
            c->short_time != DEFAULT_SHORT || c->double_time || c->repeat_time != DEFAULT_REPEAT ||
            c->stuck_time != DEFAULT_STUCK) return false;
    }
    return true;
}

static int device_query(const Device *d, unsigned op) {
    bool error = false;
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) error |= instance_error(d, i);
    switch (op) {
    case 0x30: return error | (d->quiescent << 1) | ((d->address == DEVICE_MASK) << 2) |
                      (d->power_cycle_seen << 5) | (reset_state(d) << 6);
    case 0x32: return error ? YES : DEVICE_NO_REPLY;
    case 0x33: return d->address == DEVICE_MASK ? YES : DEVICE_NO_REPLY;
    case 0x35: return DEVICE_BUTTONS;
    case 0x36: case 0x37: case 0x38: return d->dtr[op - 0x36];
    case 0x39: case 0x3a: case 0x3b: return (d->random_address >> ((0x3b - op) * 8)) & 0xff;
    case 0x3e: return 0;
    case 0x40: return d->quiescent ? YES : DEVICE_NO_REPLY;
    case 0x41: case 0x42: case 0x43: case 0x44: return (d->groups >> ((op - 0x41) * 8)) & 0xff;
    case 0x46: return 2;
    case 0x48: return reset_state(d) ? YES : DEVICE_NO_REPLY;
    case 0x8e: return 0xfe;
    default: return DEVICE_NO_REPLY;
    }
}

static void reset_device(Device *d) {
    d->groups = 0;
    d->random_address = d->search_address = RANDOM_MASK;
    d->quiescent = false;
    d->initialisation = DEVICE_DISABLED;
    for (unsigned i = 0; i < DEVICE_BUTTONS; ++i) {
        bool enabled = d->config[i].active;
        d->config[i] = defaults();
        d->config[i].active = enabled;
    }
    ++d->revision;
}

static void device_configure(Device *d, unsigned op, uint32_t now) {
    uint32_t group_mask = ((uint32_t)d->dtr[1] | ((uint32_t)d->dtr[2] << 8));
    switch (op) {
    case 0x01: d->power_cycle_seen = false; return;
    case 0x10: reset_device(d); return;
    case 0x14: set_address(d, d->dtr[0]); return;
    case 0x19: d->groups |= group_mask; break;
    case 0x1a: d->groups |= group_mask << 16; break;
    case 0x1b: d->groups &= ~group_mask; break;
    case 0x1c: d->groups &= ~(group_mask << 16); break;
    case 0x1d: d->quiescent = true; d->quiescent_at = now; break;
    case 0x1e: d->quiescent = false; break;
    case 0x21: ++d->save_requests; return;
    default: return;
    }
    validate_schemes(d);
    ++d->revision;
}

static bool configure_timer(ButtonConfig *c, unsigned op, unsigned value) {
    switch (op) {
    case 0: if (value >= MIN_SHORT) { c->short_time = value; return true; } break;
    case 1: if (!value || (value >= MIN_DOUBLE && value <= MAX_DOUBLE)) { c->double_time = value; return true; } break;
    case 2: if (value >= MIN_REPEAT && value <= MAX_REPEAT) { c->repeat_time = value; return true; } break;
    case 3: if (value >= MIN_STUCK) { c->stuck_time = value; return true; } break;
    }
    return false;
}

static void instance_configure(Device *d, unsigned key, unsigned op) {
    ButtonConfig *c = &d->config[key];
    unsigned value = d->dtr[0];
    if (op <= 3) {
        if (configure_timer(c, op, value)) ++d->revision;
        return;
    }
    switch (op) {
    case 0x61: if (value < 2 || value > 5) return; c->priority = value; break;
    case 0x62: c->active = true; break;
    case 0x63: c->active = false; break;
    case 0x64: case 0x65: case 0x66:
        if (value > GROUP_MAX && value != DEVICE_MASK) return;
        c->groups[op - 0x64] = value; break;
    case 0x67: if (value > 4) return; c->scheme = value; break;
    case 0x68: c->filter = value; break;
    default: return;
    }
    validate_scheme(d, key);
    ++d->revision;
}

static int instance_query(const Device *d, unsigned key, unsigned op) {
    const ButtonConfig *c = &d->config[key];
    switch (op) {
    case 0x0a: return c->short_time;
    case 0x0b: return MIN_SHORT;
    case 0x0c: return c->double_time;
    case 0x0d: return MIN_DOUBLE;
    case 0x0e: return c->repeat_time;
    case 0x0f: return c->stuck_time;
    case 0x80: case 0x81: return 1;
    case 0x82: return instance_error(d, key) ? 1 : DEVICE_NO_REPLY;
    case 0x83: return instance_error(d, key) | (c->active << 1);
    case 0x84: return c->priority;
    case 0x86: return c->active ? YES : DEVICE_NO_REPLY;
    case 0x88: case 0x89: case 0x8a: return c->groups[op - 0x88];
    case 0x8b: return c->scheme;
    case 0x8c: return d->button[key].stable ? 255 : 0;
    case 0x8e: return 0xfe;
    case 0x90: return c->filter;
    default: return DEVICE_NO_REPLY;
    }
}

static int instances(Device *d, unsigned address, unsigned op, bool twice) {
    int answer = DEVICE_NO_REPLY;
    for (unsigned key = 0; key < DEVICE_BUTTONS; ++key) {
        if (!instance_addressed(&d->config[key], key, address)) continue;
        if (twice) instance_configure(d, key, op);
        int value = instance_query(d, key, op);
        if (value == DEVICE_NO_REPLY) continue;
        if (answer != DEVICE_NO_REPLY && answer != value) {
            ++d->mixed_answers;
            return DEVICE_NO_REPLY;
        }
        answer = value;
    }
    return answer;
}

int device_command(Device *d, uint32_t word, unsigned bits, uint32_t start, uint32_t end, uint32_t entropy) {
    device_expire(d, end);
    uint32_t gap = start - d->previous_end;
    bool twice = d->previous_valid && d->previous_frame == word && gap >= SEND_TWICE_MIN_US && gap <= SEND_TWICE_MAX_US;
    d->previous_valid = bits == 24 && !twice;
    d->previous_frame = word;
    d->previous_end = end;
    if (bits != 24) return DEVICE_NO_REPLY;
    unsigned address = word >> 16, instance = (word >> 8) & 0xff, op = word & 0xff;
    if (address == SPECIAL) return special_command(d, instance, op, twice, end, entropy);
    if (address == 0xc7) { d->dtr[1] = instance; d->dtr[0] = op; return DEVICE_NO_REPLY; }
    if (address == 0xc9) { d->dtr[2] = instance; d->dtr[1] = op; return DEVICE_NO_REPLY; }
    if (!addressed(d, address)) return DEVICE_NO_REPLY;
    if (instance == DEVICE) {
        if (twice) device_configure(d, op, end);
        return device_query(d, op);
    }
    return instances(d, instance, op, twice);
}

static unsigned lowest_group(uint32_t groups) {
    if (!groups) return 0;
    unsigned bit = 0;
    while (!(groups & 1u)) { groups >>= 1; ++bit; }
    return bit;
}

uint32_t device_event_frame(const Device *d, unsigned key, unsigned event) {
    const ButtonConfig *c = &d->config[key];
    uint32_t source = 0x820000 | 0x8000 | (key << 10);
    switch (c->scheme) {
    case 1: source = ((uint32_t)d->address << 17) | (INSTANCE_TYPE << 10); break;
    case 2: source = ((uint32_t)d->address << 17) | 0x8000 | (key << 10); break;
    case 3: source = 0x800000 | (lowest_group(d->groups) << 17) | (INSTANCE_TYPE << 10); break;
    case 4: source = 0xc00000 | ((uint32_t)c->groups[0] << 17) | (INSTANCE_TYPE << 10); break;
    }
    return source | event;
}

static unsigned event_filter_bit(unsigned event) {
    switch (event) {
    case BUTTON_RELEASED: return 0;
    case BUTTON_PRESSED: return 1;
    case BUTTON_SHORT: return 2;
    case BUTTON_DOUBLE: return 3;
    case BUTTON_LONG_START: return 4;
    case BUTTON_LONG_REPEAT: return 5;
    case BUTTON_LONG_STOP: return 6;
    default: return 7;
    }
}

static bool enabled(const ButtonConfig *c, unsigned event) {
    return (c->filter & (1u << event_filter_bit(event))) != 0;
}

bool device_event_enabled(const Device *d, unsigned key, unsigned event) {
    return !d->quiescent && d->config[key].active && enabled(&d->config[key], event);
}

static unsigned double_duration(const ButtonConfig *c) {
    unsigned multiplier = c->double_time;
    if (enabled(c, BUTTON_DOUBLE) && multiplier < MIN_DOUBLE) multiplier = MIN_DOUBLE;
    return multiplier * TIMER_UNIT_US;
}

static int press(ButtonState *b, const ButtonConfig *c, uint32_t now) {
    if (!b->armed) return DEVICE_NO_EVENT;
    b->tracking = true;
    b->short_at = now + c->short_time * TIMER_UNIT_US;
    b->stuck_at = now + c->stuck_time * STUCK_UNIT_US;
    b->long_press = false;
    b->double_press = b->waiting_double && !reached(now, b->double_at) && enabled(c, BUTTON_DOUBLE);
    if (b->double_press) {
        b->waiting_double = false;
        return BUTTON_DOUBLE;
    }
    return BUTTON_PRESSED;
}

static int release(ButtonState *b, const ButtonConfig *c, uint32_t now) {
    bool tracking = b->tracking;
    b->tracking = false;
    b->armed = true;
    if (!tracking) return DEVICE_NO_EVENT;
    if (b->stuck) { b->stuck = false; return enabled(c, BUTTON_FREE) ? BUTTON_FREE : BUTTON_RELEASED; }
    if (b->double_press) return BUTTON_RELEASED;
    if (b->long_press) return enabled(c, BUTTON_LONG_STOP) ? BUTTON_LONG_STOP : BUTTON_RELEASED;
    unsigned duration = double_duration(c);
    if (!duration) return enabled(c, BUTTON_SHORT) ? BUTTON_SHORT : BUTTON_RELEASED;
    b->waiting_double = true;
    b->double_at = now + duration;
    return BUTTON_RELEASED;
}

static int held(ButtonState *b, const ButtonConfig *c, uint32_t now) {
    if (!b->tracking || b->stuck) return DEVICE_NO_EVENT;
    if (reached(now, b->stuck_at)) { b->stuck = true; return BUTTON_STUCK; }
    if (b->double_press) return DEVICE_NO_EVENT;
    if (!b->long_press && reached(now, b->short_at)) {
        b->long_press = true;
        b->repeat_at = b->short_at + c->repeat_time * TIMER_UNIT_US;
        return BUTTON_LONG_START;
    }
    if (b->long_press && reached(now, b->repeat_at)) {
        b->repeat_at += c->repeat_time * TIMER_UNIT_US;
        return BUTTON_LONG_REPEAT;
    }
    return DEVICE_NO_EVENT;
}

int device_key(Device *d, unsigned key, uint32_t now, bool pressed) {
    ButtonState *b = &d->button[key];
    ButtonConfig *c = &d->config[key];
    if (!b->sampled) {
        *b = (ButtonState){.raw = pressed, .stable = pressed, .sampled = true, .armed = !pressed, .changed = now};
        return DEVICE_NO_EVENT;
    }
    if (b->raw != pressed) { b->raw = pressed; b->changed = now; }
    if (b->waiting_double && reached(now, b->double_at)) {
        b->waiting_double = false;
        return BUTTON_SHORT;
    }
    if (b->stable != pressed && now - b->changed >= DEBOUNCE_TIME_US) {
        b->stable = pressed;
        return pressed ? press(b, c, now) : release(b, c, now);
    }
    return b->stable ? held(b, c, now) : DEVICE_NO_EVENT;
}
