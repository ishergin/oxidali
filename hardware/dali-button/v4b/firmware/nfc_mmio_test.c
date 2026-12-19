#include <assert.h>
#include <stdio.h>
#include <stdint.h>

enum {
    PCLK_HZ = 4194304, NS_PER_S = 1000000000, PRESC_SHIFT = 28, SCLDEL_SHIFT = 20, SCLH_SHIFT = 8,
    FIELD4 = 0x0f, FIELD8 = 0xff, LOW_MIN_NS = 4700, HIGH_MIN_NS = 4000, DATA_SETUP_MIN_NS = 250,
    SCL_PERIOD_MIN_NS = 18000, SCL_PERIOD_MAX_NS = 21000
};

static volatile uint32_t rcc[0x54 / 4], gpio[0x28 / 4], i2c[0x2c / 4];

static volatile uint32_t *sim_register(uint32_t base, unsigned offset) {
    if (base == 0x40021000) return &rcc[offset / 4];
    if (base == 0x50000400) return &gpio[offset / 4];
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
    nfc_bus_init();
    assert((gpio[0] & 0x0001fc00) == 0x0001fc00);
    assert(gpio[0x18 / 4] == 0x01000000);
    assert(gpio[0x20 / 4] == 0x11000000);
    nfc_bus_power(true);
    assert((gpio[0] & 0x0001fc00) == 0x0001ac00);
    assert(gpio[0x18 / 4] == 0x100);
    assert(rcc[0x38 / 4] & 0x00200000);
    assert(i2c[0] == 1);
    check_timing(i2c[0x10 / 4]);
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

int main(void) {
    check_power();
    random_read();
    write_and_error();
    puts("NFC STM32 I2C1 register sequencing passed");
    return 0;
}
