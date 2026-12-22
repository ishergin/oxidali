#include "app_hw.h"

enum { REF_PERIOD_US = 1000000,
       REF_RETRY_US = 100000, REF_MEASURE_US = 4000 };

static uint32_t scale(uint32_t value, uint32_t factor) {
    return (value >> 16) * factor + (value & 65535u) * (factor >> 16)
         + (((value & 65535u) * (factor & 65535u)) >> 16);
}

uint32_t clock_us(const AppClock *c, uint32_t raw) {
    if (due_at(raw, c->raw)) return c->us + scale(raw - c->raw, c->us_per_tick);
    return c->us - scale(c->raw - raw, c->us_per_tick);
}

uint32_t clock_raw(const AppClock *c, uint32_t us) {
    return c->raw + scale(us - c->us, c->ticks_per_us);
}

uint16_t clock_ticks(const AppClock *c, uint32_t us) {
    return (uint16_t)scale(us, c->ticks_per_us);
}

void clock_rebase(AppClock *c, uint32_t raw, unsigned span) {
    c->us = clock_us(c, raw);
    c->raw = raw;
    if (!span) return;
    c->us_per_tick = (128000000u + span / 2u) / span;
    c->ticks_per_us = (span * 137439u + 2048u) / 4096u;
}

void clock_init(AppClock *c) {
    *c = (AppClock){0};
    clock_rebase(c, 0, MSI_NOMINAL_SPAN);
}

void reference_expire(Reference *r, uint32_t now) {
    if (r->span && now - r->last >= CLOCK_STALE_US) r->span = 0;
}

#if !DB4B_EMULATION
enum {
    RCC_CSR = 0x50, DBP = BIT(8), LSE_ON = BIT(8), LSE_READY = BIT(9), LSE_DRIVE_MEDIUM_HIGH = 2 << 11,
    TIMER_OPTION = 0x50, TIM21_LSE_TI1 = 4 << 2, IC1_TI1_DIV8 = 0x0d, CC1E = 1,
    REF_SAMPLES = 9, MIN_SPAN = 7400, MAX_SPAN = 8800
};

static volatile struct { uint16_t first, last; unsigned samples; bool overrun; } sampled;

void reference_irq(void) {
    uint32_t sr = TIME_REF(SR);
    uint16_t capture = TIME_REF(CCR1);
    if ((sr | TIME_REF(SR)) & CC1OF) {
        sampled.overrun = true;
        TIME_REF(DIER) = 0;
        return;
    }
    if (!(sr & CC1IF)) return;
    if (!sampled.samples) sampled.first = capture;
    sampled.last = capture;
    if (++sampled.samples == REF_SAMPLES) TIME_REF(DIER) = 0;
}

void reference_init(Reference *r) {
    *r = (Reference){0};
    PWR(PWR_CR) |= DBP;
    (void)PWR(PWR_CR);
    RCC(RCC_CSR) |= LSE_DRIVE_MEDIUM_HIGH;
    RCC(RCC_CSR) |= LSE_ON;
    PWR(PWR_CR) &= ~(uint32_t)DBP;
    set_irq_priority(TIM21_IRQ, PRIORITY_REFERENCE);
    REG((uintptr_t)NVIC_ISER, 0) = BIT(TIM21_IRQ);
}

static void start_reference(Reference *r, uint32_t now) {
    if (!(RCC(RCC_CSR) & LSE_READY)) {
        r->due = now + REF_RETRY_US;
        return;
    }
    RCC(RCC_APB2ENR) |= TIM21_ENABLE;
    (void)RCC(RCC_APB2ENR);
    sampled.samples = 0;
    sampled.overrun = false;
    TIME_REF(TIMER_OPTION) = TIM21_LSE_TI1;
    TIME_REF(CCMR1) = IC1_TI1_DIV8;
    TIME_REF(ARR) = UINT16_MAX;
    TIME_REF(SR) = 0;
    TIME_REF(DIER) = CC1IE;
    TIME_REF(CCER) = CC1E;
    TIME_REF(CR1) = CEN;
    r->phase = 1;
    r->due = now + REF_MEASURE_US;
}

static void stop_reference(Reference *r, uint32_t now, unsigned span) {
    TIME_REF(CR1) = 0;
    TIME_REF(DIER) = 0;
    TIME_REF(CCER) = 0;
    RCC(RCC_APB2ENR) &= ~(uint32_t)TIM21_ENABLE;
    r->phase = 0;
    bool valid = span >= MIN_SPAN && span <= MAX_SPAN;
    r->due = now + (valid ? REF_PERIOD_US : REF_RETRY_US);
    if (valid) {
        r->span = span;
        r->last = now;
    }
}

void reference_service(Reference *r, uint32_t now) {
    if (!due_at(now, r->due)) return;
    if (!r->phase) {
        start_reference(r, now);
        return;
    }
    bool complete = sampled.samples == REF_SAMPLES && !sampled.overrun;
    stop_reference(r, now, complete ? (uint16_t)(sampled.last - sampled.first) : 0);
}
#endif
