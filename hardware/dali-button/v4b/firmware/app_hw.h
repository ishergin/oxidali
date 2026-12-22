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
    RCC_CR = 0, RCC_ICSCR = 4, MSI_READY = BIT(9),
    MSI_RANGE_MASK = 7 << 13, MSI_RANGE_4MHZ = 6 << 13, MSI_SETTLE_CYCLES = 16,
    MSI_NOMINAL_SPAN = 8192, CLOCK_STALE_US = 1600000,
    RCC_IOPENR = 0x2c, RCC_APB1ENR = 0x38, RCC_APB2ENR = 0x34, RCC_APB1SMENR = 0x48,
    GPIO_A_ENABLE = BIT(0), GPIO_B_ENABLE = BIT(1), TIM2_ENABLE = BIT(0), PWR_ENABLE = BIT(28),
    TIM21_ENABLE = BIT(2), PWR_CR = 0, PWR_CSR = 4, VOS_MASK = 3 << 11, VOS_RANGE2 = 2 << 11,
    VOS_BUSY = BIT(4), PIN_MODE = 0, PIN_PULL = 0x0c, PIN_IN = 0x10, PIN_SET = 0x18, PIN_AF = 0x20,
    CR1 = 0, DIER = 0x0c, SR = 0x10, EGR = 0x14, CCMR1 = 0x18, CCER = 0x20, CNT = 0x24,
    PSC = 0x28, ARR = 0x2c, CCR1 = 0x34, CCR2 = 0x38, CCR3 = 0x3c, CCR4 = 0x40,
    CEN = 1, UG = 1, UIF = BIT(0), CC1IF = BIT(1), CC2IF = BIT(2), CC3IF = BIT(3),
    CC4IF = BIT(4), CC1OF = BIT(9), TIMER_WRAP = UINT16_MAX + 1u,
    CC1IE = CC1IF,
    NVIC_ISER = 0xe000e100, NVIC_ISPR = 0xe000e200, NVIC_ICPR = 0xe000e280, NVIC_IPR = 0xe000e400, TIM2_IRQ = 15, TIM21_IRQ = 20,
    SCB_ICSR = 0xe000ed04, SCB_SHPR3 = 0xe000ed20, PENDSV_SET = BIT(28), PENDSV_PRIORITY_SHIFT = 16,
    PRIORITY_BITS_SHIFT = 6, PRIORITY_FIELD_BITS = 8, PRIORITY_FIELD_MASK = 0xff, PRIORITIES_PER_WORD = 4,
    PRIORITY_EDGES = 0, PRIORITY_REFERENCE = 1, PRIORITY_WIRE = 2, PRIORITY_SERVICE = 3
};

static inline void set_irq_priority(unsigned irq, unsigned priority) {
    volatile uint32_t *word = &REG((uintptr_t)NVIC_IPR, irq / PRIORITIES_PER_WORD * sizeof(uint32_t));
    unsigned shift = irq % PRIORITIES_PER_WORD * PRIORITY_FIELD_BITS;
    *word = (*word & ~((uint32_t)PRIORITY_FIELD_MASK << shift)) | (uint32_t)(priority << PRIORITY_BITS_SHIFT) << shift;
}

static inline void irq_off(void) { __asm volatile("cpsid i" ::: "memory"); }
static inline void irq_on(void) { __asm volatile("cpsie i" ::: "memory"); }

typedef struct { uint32_t raw, us, us_per_tick, ticks_per_us; } AppClock;

static inline bool due_at(uint32_t now, uint32_t deadline) {
    return now - deadline < UINT32_C(0x80000000);
}

void clock_init(AppClock *clock);
void clock_rebase(AppClock *clock, uint32_t raw, unsigned span);
uint32_t clock_us(const AppClock *clock, uint32_t raw);
uint32_t clock_raw(const AppClock *clock, uint32_t us);
uint16_t clock_ticks(const AppClock *clock, uint32_t us);

enum { CAPTURE_FILTER_MIDPOINT_TICKS = 88, ECHO_ANALOG_REFERENCE_US = 8 };

static inline uint16_t clock_echo_reference(const AppClock *clock) {
    return CAPTURE_FILTER_MIDPOINT_TICKS + clock_ticks(clock, ECHO_ANALOG_REFERENCE_US);
}

typedef struct { uint32_t due, last; unsigned span, phase; } Reference;
void reference_expire(Reference *ref, uint32_t now);
void reference_init(Reference *ref);
void reference_service(Reference *ref, uint32_t now);
void reference_irq(void);

typedef struct { uint32_t due, start, moved; unsigned phase; uint16_t rail; } StoreAdc;
void store_init(StoreAdc *adc);
bool store_service(StoreAdc *adc, uint32_t now, uint16_t *mv);

#endif
