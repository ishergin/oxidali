#include <assert.h>
#include <stdio.h>
#include <stdint.h>

enum {
    PCLK_HZ = 4194304, NS_PER_S = 1000000000, PRESC_SHIFT = 28, SCLDEL_SHIFT = 20, SCLH_SHIFT = 8,
    FIELD4 = 0x0f, FIELD8 = 0xff, LOW_MIN_NS = 4700, HIGH_MIN_NS = 4000, DATA_SETUP_MIN_NS = 250,
    SCL_PERIOD_MIN_NS = 18000, SCL_PERIOD_MAX_NS = 21000
};

static volatile uint32_t rcc[0x54 / 4], gpio[0x28 / 4], i2c[0x2c / 4], syscfg[0x18 / 4], exti[0x18 / 4];

static volatile uint32_t *sim_register(uint32_t base, unsigned offset) {
    if (base == 0x40021000) return &rcc[offset / 4];
    if (base == 0x50000400) return &gpio[offset / 4];
    if (base == 0x40010000) return &syscfg[offset / 4];
    if (base == 0x40010400) return &exti[offset / 4];
    assert(base == 0x40005400);
    return &i2c[offset / 4];
}

#define REG(base, offset) (*sim_register((base), (offset)))
#include "nfc_stm32.c"

static unsigned scaled_ns(uint32_t prescaler, uint32_t count) {
    return (unsigned)((uint64_t)(prescaler + 1) * (count + 1) * NS_PER_S / PCLK_HZ);
}

static void check_timing(uint32_t timing) {
    uint32_t prescaler = timing >> PRESC_SHIFT & FIELD4;
    unsigned low = scaled_ns(prescaler, timing & FIELD8);
    unsigned high = scaled_ns(prescaler, timing >> SCLH_SHIFT & FIELD8);
    unsigned setup = scaled_ns(prescaler, timing >> SCLDEL_SHIFT & FIELD4);
    assert(low >= LOW_MIN_NS && high >= HIGH_MIN_NS && setup >= DATA_SETUP_MIN_NS);
    assert(low + high >= SCL_PERIOD_MIN_NS && low + high <= SCL_PERIOD_MAX_NS);
}

static void check_power(void) {
    gpio[0] = UINT32_MAX;
    gpio[0x0c / 4] = 0x55000c00;
    syscfg[0x0c / 4] = 0xffff;
    nfc_bus_init();
    assert(gpio[0] == 0xfffdf3ff);
    assert(gpio[0x0c / 4] == 0x55000400);
    assert(gpio[0x18 / 4] == 0x01000000);
    assert(gpio[0x20 / 4] == 0x11000000);
    nfc_bus_power(true);
    assert(gpio[0] == 0xfffda3ff);
    assert(gpio[0x18 / 4] == 0x100);
    assert(rcc[0x38 / 4] & 0x00200000);
    assert(i2c[0] == 1);
    check_timing(i2c[0x10 / 4]);
}

static void arrival_latch(void) {
    assert((rcc[0x34 / 4] & 1) == 0);
    assert(syscfg[0x0c / 4] == 0xff1f);
    assert(exti[0] == 0x20 && exti[0x0c / 4] == 0x20 && exti[4 / 4] == 0 && exti[8 / 4] == 0);
    exti[0x14 / 4] = 0;
    assert(!nfc_bus_event() && exti[0x14 / 4] == 0);
    exti[0x14 / 4] = 0x10020;
    assert(nfc_bus_event() && exti[0x14 / 4] == 0x20);
    exti[0x14 / 4] = 0x10000;
    assert(!nfc_bus_event() && exti[0x14 / 4] == 0x10000);
}

static void shared_interrupt(void) {
    exti[0x14 / 4] = 0xf000;
    nfc_arrival_irq();
    assert(exti[0x14 / 4] == 0xf000 && !nfc_bus_event());
    exti[0x14 / 4] = 0xf020;
    nfc_arrival_irq();
    assert(exti[0x14 / 4] == 0x20);
    exti[0x14 / 4] = 0;
    nfc_arrival_irq();
    assert(nfc_bus_event() && !nfc_bus_event());
    exti[0x14 / 4] = 0x20;
    nfc_arrival_irq();
    exti[0x14 / 4] = 0;
    nfc_bus_init();
    exti[0x14 / 4] = 0;
    assert(!nfc_bus_event());
}

static void clock_tx(uint8_t expected) {
    i2c[0x18 / 4] = 2;
    assert(nfc_bus_step() == NFC_IO_BUSY);
    assert(i2c[0x28 / 4] == expected);
}

static void random_read(void) {
    uint8_t value = 0;
    const NfcIo request = {0x2002, 1, true, &value};
    assert(nfc_bus_start(&request));
    assert(i2c[1] == 0x000220a6);
    clock_tx(0x20);
    clock_tx(0x02);
    i2c[0x18 / 4] = 0x40;
    assert(nfc_bus_step() == NFC_IO_BUSY);
    assert(i2c[1] == 0x020124a6);
    i2c[0x24 / 4] = 8;
    i2c[0x18 / 4] = 0x24;
    assert(nfc_bus_step() == NFC_IO_OK && value == 8);
    assert(i2c[0x1c / 4] == 0x20);
}

static void write_and_error(void) {
    uint8_t bytes[] = {0xd1, 1};
    const NfcIo request = {6, 2, false, bytes};
    i2c[0x18 / 4] = 0;
    assert(nfc_bus_start(&request) && i2c[1] == 0x020420a6);
    clock_tx(0);
    clock_tx(6);
    clock_tx(0xd1);
    clock_tx(1);
    i2c[0x18 / 4] = 0x20;
    assert(nfc_bus_step() == NFC_IO_OK);
    assert(nfc_bus_start(&request));
    i2c[0x18 / 4] = 0x30;
    assert(nfc_bus_step() == NFC_IO_FAILED && i2c[0x1c / 4] == 0x30);
    nfc_bus_cancel();
    nfc_bus_power(false);
    assert(i2c[0] == 0 && !(rcc[0x38 / 4] & 0x00200000));
    assert(gpio[0x18 / 4] == 0x01000000);
}

static void system_area(void) {
    uint8_t value = 1;
    const NfcIo lock = {NFC_SYSTEM_AREA | 0x000f, 1, false, &value};
    i2c[0x18 / 4] = 0;
    assert(nfc_bus_start(&lock) && i2c[1] == 0x020320ae);
    clock_tx(0);
    clock_tx(0x0f);
    clock_tx(1);
    i2c[0x18 / 4] = 0x20;
    assert(nfc_bus_step() == NFC_IO_OK);
    const NfcIo registers = {NFC_SYSTEM_AREA | 0x0109, 1, true, &value};
    assert(nfc_bus_start(&registers) && i2c[1] == 0x000220ae);
    clock_tx(1);
    clock_tx(9);
    i2c[0x18 / 4] = 0x40;
    assert(nfc_bus_step() == NFC_IO_BUSY && i2c[1] == 0x020124ae);
    i2c[0x24 / 4] = 7;
    i2c[0x18 / 4] = 0x24;
    assert(nfc_bus_step() == NFC_IO_OK && value == 7);
}

static void acknowledge_poll(void) {
    const NfcIo poll = {0x2008, 0, false, 0};
    i2c[0x18 / 4] = 0;
    assert(nfc_bus_start(&poll) && i2c[1] == 0x020020a6);
    assert(nfc_bus_step() == NFC_IO_BUSY);
    i2c[0x18 / 4] = 0x20;
    assert(nfc_bus_step() == NFC_IO_OK);
    assert(nfc_bus_start(&poll));
    i2c[0x18 / 4] = 0x10;
    assert(nfc_bus_step() == NFC_IO_FAILED);
    nfc_bus_cancel();
}

static void full_message(void) {
    static uint8_t bytes[149];
    const NfcIo message = {0x2008, sizeof bytes, true, bytes};
    i2c[0x18 / 4] = 0;
    assert(nfc_bus_start(&message));
    clock_tx(0x20);
    clock_tx(0x08);
    i2c[0x18 / 4] = 0x40;
    assert(nfc_bus_step() == NFC_IO_BUSY && i2c[1] == 0x029524a6);
    for (unsigned i = 0; i < sizeof bytes; ++i) {
        i2c[0x24 / 4] = i;
        i2c[0x18 / 4] = 4;
        assert(nfc_bus_step() == NFC_IO_BUSY);
    }
    i2c[0x18 / 4] = 0x20;
    assert(nfc_bus_step() == NFC_IO_OK && bytes[148] == 148);
}

int main(void) {
    check_power();
    arrival_latch();
    shared_interrupt();
    system_area();
    acknowledge_poll();
    full_message();
    random_read();
    write_and_error();
    puts("NFC STM32 I2C1 register sequencing passed");
    return 0;
}
