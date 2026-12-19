#include "app_hw.h"
#include "capture.h"
#include "store.h"
#if DB4B_NFC
#include "nfc.h"
#endif

enum {
    RX_PIN = BIT(0), TX_PIN = BIT(1), TX_RELEASE_MASK = BIT(17), KEY_PIN = 12, KEY_MASK = 15,
    PA012_MODES = 0x3f, PA012_CONFIG = 0x3a, PA01_AF = 0x22, PB_KEYS_MODES = 0xffu << 24,
    PB_KEYS_PULL = 0x55u << 24, CC1_BOTH = BIT(0) | BIT(1) | BIT(3), CC2_ENABLE = BIT(4),
    CC1_DIRECT = 1, CAPTURE_FILTER = 8 << 4, OC_SHIFT = 12, OC_MASK = 7 << OC_SHIFT,
    OC_TOGGLE = 3, OC_FORCE_LOW = 4, OC_FORCE_HIGH = 5, MIN_LEAD_TICKS = 14, MAX_COMPARE_TICKS = 30000,
    KEY_POLL_US = 4000, CLOCK_STALE_US = 1600000, NFC_SETTLE_US = 1000000, UID_BASE = 0x1ff80050, UID_LAST = 0x14
};

typedef struct {
    uint32_t clock_span, clock_at, store_at, key_at;
    unsigned key_bits;
    uint16_t store_mv;
} AppInputs;

typedef struct {
    uint32_t compare_misses, clock_span, store_mv, store_permitted;
    uint32_t timer_irqs, nfc_requests, nfc_result;
} AppStatus;

Listener db4b_app;
volatile AppStatus db4b_status;
static volatile AppInputs inputs;
static AppClock app_clock;
static uint32_t epoch, consumed_key_at, used_reference_at;
static bool driver, compare_on;
static uint16_t compare_raw;
static bool compare_low;
static uint32_t compare_us;
void reset(void);
void clear_bss(void);
static void timer_irq(void);
extern const uint32_t stack_top;

static inline void irq_off(void) { __asm volatile("cpsid i" ::: "memory"); }
static inline void irq_on(void) { __asm volatile("cpsie i" ::: "memory"); }

static void oc_mode(unsigned mode) {
    TIMER(CCMR1) = (TIMER(CCMR1) & ~(uint32_t)OC_MASK) | (mode << OC_SHIFT);
}

static void fail_safe(void) {
    GPIOA(PIN_SET) = TX_RELEASE_MASK;
    GPIOA(PIN_MODE) &= ~(UINT32_C(3) << 2);
    for (;;) __asm volatile("wfi");
}

__attribute__((section(".vectors"), used))
const uintptr_t vectors[48] = {
    (uintptr_t)&stack_top, (uintptr_t)reset, [2 ... 30] = (uintptr_t)fail_safe,
    [31] = (uintptr_t)timer_irq, [32 ... 47] = (uintptr_t)fail_safe
};

static bool pad_high(void) { return (GPIOA(PIN_IN) & RX_PIN) != 0; }

static uint32_t ticks(void) {
    uint16_t low = TIMER(CNT);
    if (!(TIMER(SR) & UIF)) return epoch + low;
    return epoch + TIMER_WRAP + (uint16_t)TIMER(CNT);
}

static uint32_t captured_at(uint32_t now, uint16_t capture) {
    return now - (uint16_t)(now - capture);
}

static void set_driver(bool low) {
    oc_mode(low ? OC_FORCE_HIGH : OC_FORCE_LOW);
    driver = low;
    compare_on = false;
    TIMER(DIER) &= ~(uint32_t)CC2IF;
}

static void missed_compare(Board *b, uint32_t now) {
    ++db4b_status.compare_misses;
    board_missed_edge(b, now, pad_high());
    set_driver(false);
}

static uint16_t safe_compare(uint32_t us) {
    uint32_t now = ticks();
    uint32_t delta = clock_raw(&app_clock, us) - now;
    if (due_at(clock_us(&app_clock, now), us) || delta < MIN_LEAD_TICKS) delta = MIN_LEAD_TICKS;
    else if (delta > MAX_COMPARE_TICKS) delta = MAX_COMPARE_TICKS;
    return (uint16_t)(now + delta);
}

static void scheduled_compare(Board *b, uint32_t now) {
    uint32_t when;
    bool low;
    if (!board_tx_compare(b, &when, &low)) {
        if (compare_on || (TIMER(CCMR1) & OC_MASK) == (OC_TOGGLE << OC_SHIFT)) set_driver(driver);
        return;
    }
    if (compare_on && compare_us == when && compare_low == low) return;
    uint16_t raw = clock_raw(&app_clock, when);
    if ((int16_t)(raw - (uint16_t)TIMER(CNT)) < (int16_t)MIN_LEAD_TICKS) {
        missed_compare(b, now);
        return;
    }
    compare_raw = raw;
    compare_us = when;
    compare_low = low;
    compare_on = true;
    TIMER(CCR2) = raw;
    TIMER(SR) = ~(uint32_t)CC2IF;
    oc_mode(OC_TOGGLE);
    TIMER(DIER) |= CC2IF;
}

static void apply_drive(Board *b, uint32_t now) {
    if (b->drive != driver) {
        uint32_t stamp = ticks();
        set_driver(b->drive);
        uint32_t actual = clock_us(&app_clock, stamp);
        uint32_t latency = due_at(actual, now) ? actual - now : 0;
        if (b->tx.state == TX_BREAK || (b->tx.state == TX_BITS && b->tx.half == 0)) {
            b->tx.due += latency;
            b->tx.check_at += latency;
        }
    }
    scheduled_compare(b, now);
}

static void apply_inputs(Board *b, uint32_t raw, uint32_t now) {
    uint32_t cal_at = inputs.clock_at;
    bool clock_ok = inputs.clock_span && now - cal_at < CLOCK_STALE_US;
    if (clock_ok && b->tx.state == TX_IDLE && cal_at != used_reference_at) {
        clock_rebase(&app_clock, raw, inputs.clock_span);
        used_reference_at = cal_at;
        db4b_status.clock_span = inputs.clock_span;
    }
    uint16_t mv = inputs.store_mv;
    bool good = store_apply(b, clock_ok, mv, now - inputs.store_at, now);
    db4b_status.store_mv = mv;
    db4b_status.store_permitted = good;
    if (inputs.key_at != consumed_key_at) {
        consumed_key_at = inputs.key_at;
        board_keys(b, now, inputs.key_bits);
    }
}

static void handle_capture(uint32_t sr, uint32_t raw, uint16_t edge, uint32_t now) {
    Board *b = &db4b_app.board;
    if ((sr | TIMER(SR)) & CC1OF) {
        (void)TIMER(CCR1);
        TIMER(SR) = ~(uint32_t)CC1OF;
        ++db4b_app.overruns;
        board_missed_edge(b, now, pad_high());
    } else if (sr & CC1IF) {
        uint32_t at = clock_us(&app_clock, captured_at(raw, edge));
        unsigned before = b->frames;
        board_rx_edge(b, at, !b->high);
        listener_record(&db4b_app, before, at);
    }
}

static void run_wire(uint32_t raw, uint32_t now) {
    Board *b = &db4b_app.board;
    unsigned before = b->frames;
    bool raw_high = pad_high();
    if (raw_high == b->high) board_rx_idle(b, now);
    listener_record(&db4b_app, before, now);
    apply_inputs(b, raw, now);
    board_run(b, now, raw_high);
    apply_drive(b, now);
    uint32_t deadline = board_deadline(b, now);
    TIMER(CCR3) = safe_compare(deadline);
}

static bool compare_done(uint32_t sr, uint32_t raw, uint16_t edge, uint32_t *now) {
    if (!(sr & CC2IF) || !compare_on || compare_raw != (uint16_t)TIMER(CCR2)) return false;
    bool earlier_edge = (sr & CC1IF) && (uint16_t)(raw - edge) > (uint16_t)(raw - compare_raw);
    if (earlier_edge) handle_capture(sr, raw, edge, *now);
    driver = compare_low;
    compare_on = false;
    TIMER(DIER) &= ~(uint32_t)CC2IF;
    board_compare_done(&db4b_app.board, compare_us);
    if (!due_at(*now, compare_us)) *now = compare_us;
    return earlier_edge;
}

static void timer_irq(void) {
    uint32_t sr = TIMER(SR);
    uint16_t edge = sr & CC1IF ? TIMER(CCR1) : 0;
    uint32_t raw = ticks();
    if (raw - epoch >= TIMER_WRAP) {
        epoch += TIMER_WRAP;
        sr |= UIF;
    }
    TIMER(SR) = ~(uint32_t)(sr & (UIF | CC2IF | CC3IF | CC4IF));
    uint32_t now = clock_us(&app_clock, raw);
    bool earlier_edge = compare_done(sr, raw, edge, &now);
    ++db4b_status.timer_irqs;
    if (sr & CC4IF) TIMER(DIER) &= ~(uint32_t)CC4IF;
    if (!earlier_edge) handle_capture(sr, raw, edge, now);
    run_wire(raw, now);
    if (raw - app_clock.raw >= TIMER_WRAP) clock_rebase(&app_clock, raw, 0);
}

static void gpio_setup(void) {
    RCC(RCC_IOPENR) |= GPIO_A_ENABLE | GPIO_B_ENABLE;
    (void)RCC(RCC_IOPENR);
    GPIOA(PIN_SET) = TX_RELEASE_MASK;
    GPIOA(PIN_PULL) &= ~(uint32_t)PA012_MODES;
    GPIOA(PIN_AF) = (GPIOA(PIN_AF) & ~UINT32_C(0xff)) | PA01_AF;
    GPIOA(PIN_MODE) = (GPIOA(PIN_MODE) & ~(uint32_t)PA012_MODES) | PA012_CONFIG;
    GPIOB(PIN_MODE) &= ~(uint32_t)PB_KEYS_MODES;
    GPIOB(PIN_PULL) = (GPIOB(PIN_PULL) & ~(uint32_t)PB_KEYS_MODES) | PB_KEYS_PULL;
}

static void timer_setup(void) {
    RCC(RCC_APB1ENR) |= TIM2_ENABLE | PWR_ENABLE;
    RCC(RCC_APB1SMENR) |= TIM2_ENABLE;
    (void)RCC(RCC_APB1ENR);
    PWR(PWR_CR) = (PWR(PWR_CR) & ~(uint32_t)VOS_MASK) | VOS_LOW;
    while (PWR(PWR_CSR) & VOS_BUSY) {}
    TIMER(ARR) = UINT16_MAX;
    TIMER(EGR) = UG;
    TIMER(SR) = 0;
    TIMER(CCMR1) = CC1_DIRECT | CAPTURE_FILTER | (OC_FORCE_LOW << OC_SHIFT);
    TIMER(CCER) = CC1_BOTH | CC2_ENABLE;
    TIMER(DIER) = UIF | CC1IF | CC3IF;
    TIMER(CCR3) = MIN_LEAD_TICKS;
    REG((uintptr_t)NVIC_ISER, 0) = BIT(TIM2_IRQ);
    TIMER(CR1) = CEN;
}

static uint32_t wall_now(void) {
    irq_off();
    uint32_t now = clock_us(&app_clock, ticks());
    irq_on();
    return now;
}

static uint32_t earlier(uint32_t now, uint32_t a, uint32_t b) {
    if (due_at(now, a) || due_at(now, b)) return now;
    return a - now < b - now ? a : b;
}

static void wait_foreground(uint32_t now, uint32_t when, const AppInputs *updated) {
    irq_off();
    if (updated) {
        inputs = *updated;
        REG((uintptr_t)NVIC_ISPR, 0) = BIT(TIM2_IRQ);
    }
    if (!due_at(now, when)) {
        TIMER(CCR4) = safe_compare(when);
        TIMER(SR) = ~(uint32_t)CC4IF;
        TIMER(DIER) |= CC4IF;
        __asm volatile("dsb\nwfi" ::: "memory");
    }
    irq_on();
}

static uint32_t uid(unsigned word) {
    return REG((uintptr_t)UID_BASE, word < 2 ? word * sizeof(uint32_t) : UID_LAST);
}

#if DB4B_NFC
static uint32_t service_nfc(uint32_t now, uint32_t limit) {
#if NFC_PROVISION
    static bool requested;
    static uint32_t stable;
    if (db4b_status.store_permitted && db4b_status.clock_span) {
        if (!stable) stable = now;
        if (!requested && now - stable >= NFC_SETTLE_US) {
            requested = nfc_request_device_info(uid(0), uid(1), uid(2));
            if (requested) ++db4b_status.nfc_requests;
        }
    } else {
        stable = 0;
    }
#endif
    if (nfc_pending() && !db4b_status.store_permitted) nfc_cancel_low_power(now);
    uint32_t next = nfc_pending() ? earlier(now, limit, nfc_service(now)) : limit;
    db4b_status.nfc_result = nfc_result();
    return next;
}
#endif

static void foreground(void) {
    Reference reference;
    StoreAdc adc;
    reference_init(&reference);
    store_init(&adc);
#if DB4B_NFC
    nfc_init();
#endif
    uint32_t key_due = 0;
    AppInputs updated = {0};
    for (;;) {
        uint32_t now = wall_now();
        bool changed = due_at(now, key_due);
        if (changed) {
            updated.key_bits = (~GPIOB(PIN_IN) >> KEY_PIN) & KEY_MASK;
            updated.key_at = now;
            key_due = now + KEY_POLL_US;
        }
        uint16_t mv;
        if (store_service(&adc, now, &mv)) {
            updated.store_mv = mv;
            updated.store_at = now;
            changed = true;
        }
        reference_service(&reference, now);
        if (reference.last != updated.clock_at) {
            updated.clock_span = reference.span;
            updated.clock_at = reference.last;
            changed = true;
        }
        uint32_t next = earlier(now, key_due, earlier(now, adc.due, reference.due));
#if DB4B_NFC
        next = service_nfc(now, next);
#endif
        wait_foreground(wall_now(), next, changed ? &updated : 0);
    }
}

void reset(void) {
    clear_bss();
    epoch = 0;
    used_reference_at = 0;
    consumed_key_at = 0;
    driver = false;
    compare_on = false;
    inputs = (AppInputs){0};
    db4b_status = (AppStatus){0};
    clock_init(&app_clock);
    gpio_setup();
    listener_init(&db4b_app, pad_high());
    db4b_app.board.random = uid(0) ^ (uid(1) << 7) ^ (uid(2) << 17);
    if (!db4b_app.board.random) db4b_app.board.random = 1;
    timer_setup();
    foreground();
}
