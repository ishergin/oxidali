#include "nfc.h"
#include "nfc_port.h"

#define BIT(n) (UINT32_C(1) << (n))
#ifndef REG
#define REG(base, offset) (*(volatile uint32_t *)((base) + (offset)))
#endif
#define RCC(offset) REG(UINT32_C(0x40021000), offset)
#define GPIOB(offset) REG(UINT32_C(0x50000400), offset)
#define I2C1(offset) REG(UINT32_C(0x40005400), offset)
#define SYSCFG(offset) REG(UINT32_C(0x40010000), offset)
#define EXTI(offset) REG(UINT32_C(0x40010400), offset)

enum {
    IOPENR = 0x2c, APB1RSTR = 0x28, APB2ENR = 0x34, APB1ENR = 0x38, CCIPR = 0x4c, SYSCFG_ENABLE = 1,
    GPIOB_ENABLE = BIT(1), I2C1_ENABLE = BIT(21), I2C1SEL = 3 << 12,
    MODER = 0, OTYPER = 4, OSPEEDR = 8, PUPDR = 0x0c, BSRR = 0x18, AFRL = 0x20,
    SCL = BIT(6), SDA = BIT(7), POWER = BIT(8),
    BUS_MODES = 0x0fu << 12, BUS_AF = 0x0au << 12, GPO_MODE = 3 << 10, GPO_PULL_UP = 1 << 10,
    EXTICR2 = 0x0c, GPO_PORT_MASK = 0x0f << 4, GPO_PORT_B = 1 << 4,
    IMR = 0, FTSR = 0x0c, PENDING = 0x14, GPO_LINE = BIT(5),
    POWER_MODE = 3 << 16, POWER_OUTPUT = 1 << 16,
    CR1 = 0, CR2 = 0x04, TIMINGR = 0x10, ISR = 0x18, ICR = 0x1c,
    RXDR = 0x24, TXDR = 0x28, PE = 1, TXIS = BIT(1), RXNE = BIT(2), NACKF = BIT(4),
    STOPF = BIT(5), TC = BIT(6), BERR = BIT(8), ARLO = BIT(9), OVR = BIT(10),
    BUSY = BIT(15), READ = BIT(10), START = BIT(13), AUTOEND = BIT(25),
    CLEAR = NACKF | STOPF | BERR | ARLO | OVR, ERRORS = NACKF | BERR | ARLO | OVR,
    USER_SELECT = 0x53 << 1, SYSTEM_SELECT = 0x57 << 1, COUNT_SHIFT = 16, ADDRESS_BYTES = 2,
    I2C_TIMING = (1u << 28) | (4u << 20) | (17u << 8) | 21u
};

static NfcIo transfer;
static uint8_t sent, received;
static bool reading;
static volatile bool arrived;

static void latch_arrivals(void) {
    uint32_t clocks = RCC(APB2ENR);
    RCC(APB2ENR) = clocks | SYSCFG_ENABLE;
    (void)RCC(APB2ENR);
    SYSCFG(EXTICR2) = (SYSCFG(EXTICR2) & ~(uint32_t)GPO_PORT_MASK) | GPO_PORT_B;
    (void)SYSCFG(EXTICR2);
    RCC(APB2ENR) = clocks;
    EXTI(IMR) |= GPO_LINE;
    EXTI(FTSR) |= GPO_LINE;
    EXTI(PENDING) = GPO_LINE;
    arrived = false;
}

void nfc_arrival_irq(void) {
    if (!(EXTI(PENDING) & GPO_LINE)) return;
    EXTI(PENDING) = GPO_LINE;
    arrived = true;
}

bool nfc_bus_event(void) {
    nfc_arrival_irq();
    if (!arrived) return false;
    arrived = false;
    return true;
}

void nfc_bus_init(void) {
    RCC(IOPENR) |= GPIOB_ENABLE;
    (void)RCC(IOPENR);
    GPIOB(BSRR) = POWER << 16;
    GPIOB(OTYPER) = (GPIOB(OTYPER) & ~(uint32_t)POWER) | SCL | SDA;
    GPIOB(OSPEEDR) &= ~(uint32_t)(BUS_MODES | POWER_MODE);
    GPIOB(PUPDR) = (GPIOB(PUPDR) & ~(uint32_t)(GPO_MODE | BUS_MODES | POWER_MODE)) | GPO_PULL_UP;
    GPIOB(AFRL) = (GPIOB(AFRL) & ~UINT32_C(0xff000000)) | UINT32_C(0x11000000);
    GPIOB(MODER) = (GPIOB(MODER) & ~(uint32_t)(POWER_MODE | GPO_MODE)) | BUS_MODES | POWER_OUTPUT;
    latch_arrivals();
}

static void i2c_enable(void) {
    RCC(APB1ENR) |= I2C1_ENABLE;
    (void)RCC(APB1ENR);
    RCC(CCIPR) &= ~(uint32_t)I2C1SEL;
    RCC(APB1RSTR) |= I2C1_ENABLE;
    RCC(APB1RSTR) &= ~(uint32_t)I2C1_ENABLE;
    I2C1(TIMINGR) = I2C_TIMING;
    I2C1(CR1) = PE;
}

void nfc_bus_power(bool on) {
    if (on) {
        GPIOB(BSRR) = POWER;
        GPIOB(MODER) = (GPIOB(MODER) & ~(uint32_t)BUS_MODES) | BUS_AF;
        i2c_enable();
    } else {
        if (RCC(APB1ENR) & I2C1_ENABLE) I2C1(CR1) = 0;
        GPIOB(MODER) |= BUS_MODES;
        GPIOB(BSRR) = POWER << 16;
        RCC(APB1ENR) &= ~(uint32_t)I2C1_ENABLE;
    }
}

void nfc_bus_cancel(void) {
    i2c_enable();
}

static void begin(uint8_t count, uint32_t flags) {
    uint32_t select = transfer.address & NFC_SYSTEM_AREA ? SYSTEM_SELECT : USER_SELECT;
    I2C1(CR2) = select | ((uint32_t)count << COUNT_SHIFT) | flags | START;
}

static uint8_t octets_to_send(void) {
    if (!transfer.count) return 0;
    return (uint8_t)(ADDRESS_BYTES + (transfer.read ? 0 : transfer.count));
}

bool nfc_bus_start(const NfcIo *io) {
    if ((I2C1(ISR) & BUSY) || io->count > UINT8_MAX - ADDRESS_BYTES) return false;
    transfer = *io;
    sent = received = 0;
    reading = false;
    I2C1(ICR) = CLEAR;
    begin(octets_to_send(), io->read ? 0 : AUTOEND);
    return true;
}

static uint8_t transmit_octet(void) {
    uint8_t index = sent++;
    if (index == 0) return (uint8_t)((transfer.address & ~NFC_SYSTEM_AREA) >> 8);
    if (index == 1) return (uint8_t)transfer.address;
    return transfer.data[index - ADDRESS_BYTES];
}

static NfcIoResult stopped(void) {
    I2C1(ICR) = STOPF;
    if (sent != octets_to_send() || (transfer.read && received != transfer.count)) return NFC_IO_FAILED;
    return NFC_IO_OK;
}

NfcIoResult nfc_bus_step(void) {
    uint32_t flags = I2C1(ISR);
    if (flags & ERRORS) {
        I2C1(ICR) = flags & CLEAR;
        return NFC_IO_FAILED;
    }
    if (flags & RXNE) {
        if (!reading || received >= transfer.count) return NFC_IO_FAILED;
        transfer.data[received++] = (uint8_t)I2C1(RXDR);
    }
    if (flags & TXIS) I2C1(TXDR) = transmit_octet();
    if ((flags & TC) && transfer.read && !reading) {
        reading = true;
        begin(transfer.count, READ | AUTOEND);
    }
    return (flags & STOPF) ? stopped() : NFC_IO_BUSY;
}
