#ifndef DB4B_APP_HW_H
#define DB4B_APP_HW_H

#include <stdbool.h>
#include <stdint.h>

#define BIT(n) (UINT32_C(1) << (n))
#define REG(base, offset) (*(volatile uint32_t *)((base) + (offset)))
#define RCC(offset) REG(UINT32_C(0x40021000), offset)
#define PWR(offset) REG(UINT32_C(0x40007000), offset)
#define GPIOA(offset) REG(UINT32_C(0x50000000), offset)
#define GPIOB(offset) REG(UINT32_C(0x50000400), offset)
#define TIMER(offset) REG(UINT32_C(0x40000000), offset)
#define TIME_REF(offset) REG(UINT32_C(0x40010800), offset)

enum {
    RCC_IOPENR = 0x2c, RCC_APB1ENR = 0x38, RCC_APB2ENR = 0x34, RCC_APB1SMENR = 0x48,
    GPIO_A_ENABLE = BIT(0), GPIO_B_ENABLE = BIT(1), TIM2_ENABLE = BIT(0), PWR_ENABLE = BIT(28),
    TIM21_ENABLE = BIT(2), PWR_CR = 0, PWR_CSR = 4, VOS_MASK = 3 << 11, VOS_LOW = 3 << 11,
    VOS_BUSY = BIT(4), PIN_MODE = 0, PIN_PULL = 0x0c, PIN_IN = 0x10, PIN_SET = 0x18, PIN_AF = 0x20,
    CR1 = 0, DIER = 0x0c, SR = 0x10, EGR = 0x14, CCMR1 = 0x18, CCER = 0x20, CNT = 0x24,
    PSC = 0x28, ARR = 0x2c, CCR1 = 0x34, CCR2 = 0x38, CCR3 = 0x3c, CCR4 = 0x40,
    CEN = 1, UG = 1, UIF = BIT(0), CC1IF = BIT(1), CC2IF = BIT(2), CC3IF = BIT(3),
    CC4IF = BIT(4), CC1OF = BIT(9), TIMER_WRAP = UINT16_MAX + 1u,
    NVIC_ISER = 0xe000e100, NVIC_ISPR = 0xe000e200, TIM2_IRQ = 15
};

typedef struct { uint32_t raw, us, us_per_tick, ticks_per_us; } AppClock;

static inline bool due_at(uint32_t now, uint32_t deadline) {
    return now - deadline < UINT32_C(0x80000000);
}

void clock_init(AppClock *clock);
void clock_rebase(AppClock *clock, uint32_t raw, unsigned span);
uint32_t clock_us(const AppClock *clock, uint32_t raw);
uint32_t clock_raw(const AppClock *clock, uint32_t us);

typedef struct { uint32_t due, last, start; unsigned span, phase; uint16_t first; } Reference;
void reference_init(Reference *ref);
void reference_service(Reference *ref, uint32_t now);

typedef struct { uint32_t due, start; unsigned phase; uint16_t rail; } StoreAdc;
void store_init(StoreAdc *adc);
bool store_service(StoreAdc *adc, uint32_t now, uint16_t *mv);

#endif
