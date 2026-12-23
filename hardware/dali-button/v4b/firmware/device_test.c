#include "device.h"
#include <assert.h>
#include <stdio.h>

enum { COMMAND_GAP = 17000, LONG_FRAME_US = 21000 };
static uint32_t when;
static int command(Device *d, uint32_t word) {
    uint32_t start = when + COMMAND_GAP;
    when = start + LONG_FRAME_US;
    return device_command(d, word, 24, start, when, UINT32_C(0x123456));
}

static void twice(Device *d, uint32_t word) {
    assert(command(d, word) == DEVICE_NO_REPLY);
    assert(command(d, word) == DEVICE_NO_REPLY);
}

static void commissioning(void) {
    Device d;
    device_init(&d);
    assert(command(&d, 0xfffe33) == 0xff);
    assert(command(&d, 0x0ffe35) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc1017f) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10300) == DEVICE_NO_REPLY);
    twice(&d, 0xc1017f);
    twice(&d, 0xc10200);
    assert(command(&d, 0xc10512) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10634) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10755) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10300) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10756) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10300) == 0xff);
    assert(command(&d, 0xc10840) == DEVICE_NO_REPLY);
    assert(d.address == 0xff);
    assert(command(&d, 0xc10807) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10a00) == 7);
    assert(command(&d, 0xc10907) == 0xff);
    assert(command(&d, 0xc10400) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10300) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10a00) == 7);
    assert(command(&d, 0xc10000) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc10a00) == DEVICE_NO_REPLY);
    assert(command(&d, 0x0ffe35) == 4);
    assert(command(&d, 0x0f0080) == 1);
    assert(command(&d, 0x0f0480) == DEVICE_NO_REPLY);
    assert(command(&d, 0xfdfe35) == DEVICE_NO_REPLY);
}

static void send_twice_and_timeout(void) {
    Device d;
    device_init(&d);
    when = UINT32_MAX - 20000;
    assert(command(&d, 0xc101ff) == DEVICE_NO_REPLY);
    when += 100000;
    assert(command(&d, 0xc101ff) == DEVICE_NO_REPLY);
    assert(d.initialisation == DEVICE_DISABLED);
    device_interrupt(&d);
    assert(command(&d, 0xc101ff) == DEVICE_NO_REPLY);
    assert(d.initialisation == DEVICE_DISABLED);
    assert(command(&d, 0xc101ff) == DEVICE_NO_REPLY);
    assert(d.initialisation == DEVICE_ENABLED);
    device_expire(&d, when + 900000000u);
    assert(d.initialisation == DEVICE_DISABLED);
}

static void config_and_events(void) {
    Device d;
    device_init(&d);
    assert(device_event_frame(&d, 3, BUTTON_SHORT) == UINT32_C(0x828c02));
    assert(command(&d, 0xff0384) == 3);
    assert(command(&d, 0xff0390) == 0xf4);
    assert(command(&d, 0xff030a) == 25);
    assert(command(&d, 0xff030e) == 8);
    assert(command(&d, 0xff030f) == 20);
    assert(command(&d, 0xc13002) == DEVICE_NO_REPLY);
    twice(&d, 0xff0367);
    assert(command(&d, 0xff038b) == 0);
    assert(command(&d, 0xc13007) == DEVICE_NO_REPLY);
    twice(&d, 0xfffe14);
    assert(command(&d, 0xc13002) == DEVICE_NO_REPLY);
    twice(&d, 0x0f0367);
    assert(device_event_frame(&d, 3, BUTTON_SHORT) == UINT32_C(0x0e8c02));
    assert(command(&d, 0xc13005) == DEVICE_NO_REPLY);
    twice(&d, 0x0f0361);
    assert(command(&d, 0x0f0384) == 5 && command(&d, 0x0f0284) == 3);
    twice(&d, 0x0f0363);
    assert(!device_event_enabled(&d, 3, BUTTON_SHORT));
    twice(&d, 0x0f0362);
    assert(device_event_enabled(&d, 3, BUTTON_SHORT));
    twice(&d, 0x0ffe1d);
    assert(!device_event_enabled(&d, 3, BUTTON_SHORT));
    twice(&d, 0x0ffe1e);
    assert(device_event_enabled(&d, 3, BUTTON_SHORT));
    assert(command(&d, 0xc1300a) == DEVICE_NO_REPLY);
    twice(&d, 0x0f0300);
    assert(command(&d, 0x0f030a) == 10);
    assert(command(&d, 0x0ffe21) == DEVICE_NO_REPLY && !d.save_requests);
    assert(command(&d, 0x0ffe21) == DEVICE_NO_REPLY && d.save_requests == 1);
}

static void groups_and_filter(void) {
    Device d;
    device_init(&d);
    assert(command(&d, 0xc13104) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc13200) == DEVICE_NO_REPLY);
    twice(&d, 0xfffe19);
    assert(command(&d, 0x85fe35) == 4);
    assert(command(&d, 0x87fe35) == DEVICE_NO_REPLY);
    assert(command(&d, 0xc13003) == DEVICE_NO_REPLY);
    twice(&d, 0x850064);
    assert(command(&d, 0x858388) == 3);
    assert(command(&d, 0xc13004) == DEVICE_NO_REPLY);
    twice(&d, 0x858367);
    assert(device_event_frame(&d, 0, BUTTON_SHORT) == UINT32_C(0xc60402));
    assert(command(&d, 0xc13007) == DEVICE_NO_REPLY);
    twice(&d, 0x858368);
    assert(device_event_enabled(&d, 0, BUTTON_SHORT));
    assert(!device_event_enabled(&d, 0, BUTTON_LONG_START));
    assert(device_event_enabled(&d, 1, BUTTON_LONG_START));
}

static int sample_press(Device *d, uint32_t at, bool pressed) {
    assert(device_key(d, 0, at, pressed) == DEVICE_NO_EVENT);
    return device_key(d, 0, at + 20000, pressed);
}

static void timed_buttons(void) {
    Device d;
    device_init(&d);
    assert(device_key(&d, 0, 0, false) == DEVICE_NO_EVENT);
    assert(sample_press(&d, 4000, true) == BUTTON_PRESSED);
    assert(device_key(&d, 0, 524000, true) == BUTTON_LONG_START);
    assert(device_key(&d, 0, 684000, true) == BUTTON_LONG_REPEAT);
    assert(device_key(&d, 0, 20024000, true) == BUTTON_STUCK);
    assert(device_key(&d, 0, 20040000, true) == DEVICE_NO_EVENT);
    assert(sample_press(&d, 20044000, false) == BUTTON_FREE);
    d.config[0].filter |= 8;
    d.config[0].double_time = 10;
    assert(sample_press(&d, 20100000, true) == BUTTON_PRESSED);
    assert(sample_press(&d, 20150000, false) == BUTTON_RELEASED);
    assert(sample_press(&d, 20200000, true) == BUTTON_DOUBLE);
    assert(sample_press(&d, 20250000, false) == BUTTON_RELEASED);
    assert(sample_press(&d, 20300000, true) == BUTTON_PRESSED);
    assert(sample_press(&d, 20350000, false) == BUTTON_RELEASED);
    assert(device_key(&d, 0, 20570000, false) == BUTTON_SHORT);
}

int main(void) {
    commissioning();
    send_twice_and_timeout();
    config_and_events();
    groups_and_filter();
    timed_buttons();
    puts("PASS Part 103 commissioning, guarded send-twice, addressing and Part 301 configuration");
}
