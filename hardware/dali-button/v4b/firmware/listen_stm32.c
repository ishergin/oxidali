#include "capture.h"

#define BIT(n) (UINT32_C(1) << (n))
#define REG(base, off) (*(volatile uint32_t *)((base) + (off)))
#define RCC(off) REG(UINT32_C(0x40021000), off)
#define PWR(off) REG(UINT32_C(0x40007000), off)
#define GPIOA(off) REG(UINT32_C(0x50000000), off)
#define TIM(off) REG(UINT32_C(0x40000000), off)

enum {
    IOPENR = 0x2c, APB1ENR = 0x38, APB1SMENR = 0x48, GPIOA_EN = BIT(0),
    TIM2_EN = BIT(0), PWREN = BIT(28), PWR_CR = 0, PWR_CSR = 4,
    VOS_MASK = 3 << 11, VOS_LOW = 3 << 11, VOS_BUSY = BIT(4),
    MODER = 0, PUPDR = 0x0c, IDR = 0x10, BSRR = 0x18, AFRL = 0x20,
    PA0 = BIT(0), PA01_MODES = 0xf, RX_AF_MODE = 2, RX_AF = 2,
    PA1_CLEAR = BIT(17), CR1 = 0, DIER = 0x0c, SR = 0x10, EGR = 0x14,
    CCMR1 = 0x18, CCER = 0x20, CNT = 0x24, PSC = 0x28, ARR = 0x2c,
    CCR1 = 0x34, CCR2 = 0x38, CCR3 = 0x3c, CEN = 1, UG = 1,
    UIF = BIT(0), CC1IF = BIT(1), CC2IF = BIT(2), CC3IF = BIT(3),
    OVERCAPTURE = BIT(9) | BIT(10), CAPTURES = CC1IF | CC2IF,
    CC1_DIRECT = 1, CC2_INDIRECT = 2 << 8, IC_FILTER = (8u << 4) | (8u << 12),
    CC1_RISE = BIT(0), CC2_FALL = BIT(4) | BIT(5),
    TIMER_DIV_TWO = 1, TIMER_WRAP = UINT16_MAX + 1, TIM2_IRQ = 15, NVIC_ISER = 0xe000e100
};

Listener db4b_listen;
static uint32_t epoch;
void reset(void);
void clear_bss(void);
static void timer_irq(void);
extern const uint32_t stack_top;

static void sleep(void) {
    for (;;) __asm volatile("wfi");
}

__attribute__((section(".vectors"), used))
const uintptr_t vectors[48] = {
    (uintptr_t)&stack_top, (uintptr_t)reset, [2 ... 30] = (uintptr_t)sleep,
    [31] = (uintptr_t)timer_irq, [32 ... 47] = (uintptr_t)sleep
};

static bool pad_high(void) {
    return (GPIOA(IDR) & PA0) != 0;
}

static uint32_t timer_now(void) {
    uint16_t counter = TIM(CNT);
    if (TIM(SR) & UIF) {
        TIM(SR) = ~(uint32_t)UIF;
        epoch += TIMER_WRAP;
        counter = TIM(CNT);
    }
    return epoch + counter;
}

static uint32_t capture_at(uint32_t now, uint16_t value) {
    return now - (uint16_t)(now - value);
}

static void schedule_stop(uint32_t at) {
    TIM(CCR3) = (uint16_t)(at + CAPTURE_STOP_TICKS);
    TIM(SR) = ~(uint32_t)CC3IF;
    TIM(DIER) |= CC3IF;
}

static void deliver(uint32_t status, uint32_t now, uint16_t rise, uint16_t fall) {
    uint32_t high_at = capture_at(now, rise), low_at = capture_at(now, fall);
    if ((status & CAPTURES) == CAPTURES) {
        bool rising_first = now - high_at > now - low_at;
        listener_edge(&db4b_listen, rising_first ? high_at : low_at, rising_first);
        listener_edge(&db4b_listen, rising_first ? low_at : high_at, !rising_first);
        schedule_stop(rising_first ? low_at : high_at);
    } else {
        bool high = (status & CC1IF) != 0;
        uint32_t at = high ? high_at : low_at;
        listener_edge(&db4b_listen, at, high);
        schedule_stop(at);
    }
}

static void timer_irq(void) {
    uint32_t status = TIM(SR);
    uint16_t rise = status & CC1IF ? TIM(CCR1) : 0;
    uint16_t fall = status & CC2IF ? TIM(CCR2) : 0;
    uint32_t now = timer_now();
    if ((status | TIM(SR)) & OVERCAPTURE) {
        (void)TIM(CCR1);
        (void)TIM(CCR2);
        TIM(SR) = ~(uint32_t)OVERCAPTURE;
        listener_overrun(&db4b_listen, now, pad_high());
        schedule_stop(now);
    } else if (status & CAPTURES) {
        deliver(status, now, rise, fall);
    } else if (status & CC3IF) {
        TIM(DIER) &= ~(uint32_t)CC3IF;
        TIM(SR) = ~(uint32_t)CC3IF;
        listener_idle(&db4b_listen, capture_at(now, TIM(CCR3)));
    }
}

static void gpio_setup(void) {
    RCC(IOPENR) |= GPIOA_EN;
    (void)RCC(IOPENR);
    GPIOA(BSRR) = PA1_CLEAR;
    GPIOA(PUPDR) &= ~(uint32_t)PA01_MODES;
    GPIOA(AFRL) = (GPIOA(AFRL) & ~UINT32_C(0xf)) | RX_AF;
    GPIOA(MODER) = (GPIOA(MODER) & ~(uint32_t)PA01_MODES) | RX_AF_MODE;
}

static void timer_setup(void) {
    RCC(APB1ENR) |= TIM2_EN | PWREN;
    RCC(APB1SMENR) |= TIM2_EN;
    (void)RCC(APB1ENR);
    PWR(PWR_CR) = (PWR(PWR_CR) & ~(uint32_t)VOS_MASK) | VOS_LOW;
    while (PWR(PWR_CSR) & VOS_BUSY) {}
    TIM(PSC) = TIMER_DIV_TWO;
    TIM(ARR) = UINT16_MAX;
    TIM(EGR) = UG;
    TIM(SR) = 0;
    TIM(CCMR1) = CC1_DIRECT | CC2_INDIRECT | IC_FILTER;
    TIM(CCER) = CC1_RISE | CC2_FALL;
    TIM(DIER) = UIF | CAPTURES;
    REG((uintptr_t)NVIC_ISER, 0) = BIT(TIM2_IRQ);
    TIM(CR1) = CEN;
}

void reset(void) {
    clear_bss();
    gpio_setup();
    epoch = 0;
    listener_init(&db4b_listen, pad_high());
    timer_setup();
    sleep();
}
