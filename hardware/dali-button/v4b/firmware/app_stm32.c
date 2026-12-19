#include "app_hw.h"
#include "capture.h"
#include "fast_tx.h"
#include "store.h"
#if DB4B_NFC
#include "nfc.h"
#endif

enum {
    RX_PIN = BIT(0), TX_PIN = BIT(1), TX_RELEASE_MASK = BIT(17), KEY_PIN = 12, KEY_MASK = 15,
    PA012_MODES = 0x3f, PA012_CONFIG = 0x3a, PA01_AF = 0x22, PB_KEYS_MODES = 0xffu << 24,
    PB_KEYS_PULL = 0x55u << 24, CC1_BOTH = BIT(0) | BIT(1) | BIT(3), CC2_ENABLE = BIT(4),
    CC1_DIRECT = 1, CAPTURE_FILTER = 11 << 4, OC_SHIFT = 12, OC_MASK = 7 << OC_SHIFT,
    OC_TOGGLE = 3, OC_FORCE_LOW = 4, OC_FORCE_HIGH = 5, MIN_LEAD_TICKS = 96, MAX_COMPARE_TICKS = 30000,
    KEY_POLL_US = 4000, CLOCK_STALE_US = 1600000, NFC_SETTLE_US = 1000000, UID_BASE = 0x1ff80050, UID_LAST = 0x14,
    EVENT_COUNT = 32, EVENT_BATCH = 8, EVENT_KIND_SHIFT = 16, EVENT_TIME_MASK = UINT16_MAX,
    PENDSV_VECTOR = 14, TIM2_VECTOR = 16 + TIM2_IRQ, TIM21_VECTOR = 16 + TIM21_IRQ, VECTOR_COUNT = 48
};

typedef enum { EVENT_CAPTURE, EVENT_COMPARE, EVENT_MISSED } EventKind;
typedef enum { FAST_OFF, FAST_ON, FAST_ENDED, FAST_FROZEN, FAST_LATE } FastPhase;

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
static volatile uint32_t events[EVENT_COUNT];
static volatile unsigned event_head, event_tail;
static volatile bool events_lost, echo_check_armed, fast_checked, edges_batched;
static volatile unsigned fast_cut, compares_fired, inputs_serial;
static unsigned applied_serial;
static FastTx fast;
static FastTiming timing;
static unsigned plan_key;
static volatile FastPhase fast_phase;
static volatile bool driver, compare_on, compare_low;
static volatile uint16_t compare_raw;
static uint32_t compare_us;
void reset(void);
void clear_bss(void);
void wire_service(void);
static void timer_irq(void);
static void apply_drive(Board *b, uint32_t now);
extern const uint32_t stack_top;

static inline void irq_off(void) { __asm volatile("cpsid i" ::: "memory"); }
static inline void irq_on(void) { __asm volatile("cpsie i" ::: "memory"); }
static inline void pend_wire(void) { REG((uintptr_t)SCB_ICSR, 0) = PENDSV_SET; }

static void oc_mode(unsigned mode) {
    TIMER(CCMR1) = (TIMER(CCMR1) & ~(uint32_t)OC_MASK) | (mode << OC_SHIFT);
}

static void fail_safe(void) {
    GPIOA(PIN_SET) = TX_RELEASE_MASK;
    GPIOA(PIN_MODE) &= ~(UINT32_C(3) << 2);
    for (;;) __asm volatile("wfi");
}

__attribute__((section(".vectors"), used))
const uintptr_t vectors[VECTOR_COUNT] = {
    (uintptr_t)&stack_top, (uintptr_t)reset, [2 ... PENDSV_VECTOR - 1] = (uintptr_t)fail_safe,
    [PENDSV_VECTOR] = (uintptr_t)wire_service, [PENDSV_VECTOR + 1 ... TIM2_VECTOR - 1] = (uintptr_t)fail_safe,
    [TIM2_VECTOR] = (uintptr_t)timer_irq, [TIM2_VECTOR + 1 ... TIM21_VECTOR - 1] = (uintptr_t)fail_safe,
    [TIM21_VECTOR] = (uintptr_t)reference_irq, [TIM21_VECTOR + 1 ... VECTOR_COUNT - 1] = (uintptr_t)fail_safe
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

static void push_event(EventKind kind, uint16_t at) {
    unsigned head = event_head;
    if (head - event_tail >= EVENT_COUNT) {
        events_lost = true;
        return;
    }
    events[head % EVENT_COUNT] = (uint32_t)kind << EVENT_KIND_SHIFT | at;
    event_head = head + 1;
}

static void stop_fast(FastPhase phase, unsigned mode) {
    oc_mode(mode);
    TIMER(DIER) &= ~(uint32_t)(CC2IF | CC3IF);
    fast_cut = event_head;
    fast_phase = phase;
}

static void freeze_fast(void) {
    fast_checked = !fast.echoed;
    stop_fast(FAST_FROZEN, fast_tx_low(&fast) ? OC_FORCE_HIGH : OC_FORCE_LOW);
}

static bool arm_toggle(uint16_t target) {
    TIMER(CCR2) = target;
    return fast_tx_ahead(target, (uint16_t)TIMER(CNT));
}

static bool arm_echo_check(void) {
    uint16_t target = (uint16_t)(fast.at + fast.window);
    TIMER(CCR3) = target;
    TIMER(SR) = ~(uint32_t)CC3IF;
    TIMER(DIER) |= CC3IF;
    echo_check_armed = true;
    return fast_tx_ahead(target, (uint16_t)TIMER(CNT));
}

__attribute__((noinline)) static bool capture_edge(uint32_t sr, uint16_t edge) {
    if ((sr | TIMER(SR)) & CC1OF) {
        (void)TIMER(CCR1);
        TIMER(SR) = ~(uint32_t)CC1OF;
        if (fast_phase == FAST_ON) freeze_fast();
        push_event(EVENT_MISSED, edge);
        return true;
    }
    if (fast_phase != FAST_ON) {
        push_event(EVENT_CAPTURE, edge);
        return !edges_batched || event_head - event_tail >= EVENT_BATCH;
    }
    if (!fast_tx_echo(&fast, edge)) {
        freeze_fast();
        push_event(EVENT_CAPTURE, edge);
        return true;
    }
    if (echo_check_armed) {
        echo_check_armed = false;
        TIMER(DIER) &= ~(uint32_t)CC3IF;
    }
    if (!fast_tx_last(&fast) && !arm_toggle(fast.next)) {
        stop_fast(FAST_LATE, OC_FORCE_LOW);
        return true;
    }
    if (!fast.done) {
        TIMER(SR) = ~(uint32_t)CC2IF;
        oc_mode(OC_TOGGLE);
        TIMER(DIER) |= CC2IF;
    }
    return false;
}

__attribute__((noinline)) static bool tx_compare(void) {
    if (fast_phase == FAST_ON) {
        if (!fast_tx_fired(&fast)) {
            stop_fast(FAST_LATE, OC_FORCE_LOW);
            return true;
        }
        if (!fast_tx_last(&fast)) return false;
        stop_fast(FAST_ENDED, OC_FORCE_LOW);
        return true;
    }
    if (!compare_on) return false;
    compare_on = false;
    driver = compare_low;
    ++compares_fired;
    TIMER(DIER) &= ~(uint32_t)CC2IF;
    push_event(EVENT_COMPARE, compare_raw);
    return true;
}

__attribute__((noinline)) static bool wire_deadline(void) {
    if (fast_phase != FAST_ON) return true;
    echo_check_armed = false;
    if (fast.echoed) return false;
    freeze_fast();
    return true;
}

static bool awaited_echo(void) {
    if (fast_phase != FAST_ON || fast.echoed || echo_check_armed) return false;
    if (arm_echo_check() || (TIMER(SR) & CC1IF)) return false;
    freeze_fast();
    return true;
}

static bool timer_events(uint32_t sr) {
    TIMER(SR) = ~(uint32_t)(sr & (UIF | CC2IF | CC3IF | CC4IF));
    if (sr & UIF) epoch += TIMER_WRAP;
    if (sr & CC4IF) TIMER(DIER) &= ~(uint32_t)CC4IF;
    bool captured = (sr & (CC1IF | CC1OF)) != 0;
    uint16_t edge = captured ? TIMER(CCR1) : 0;
    bool edge_later = captured && (sr & CC2IF) && (int16_t)(uint16_t)(edge - (uint16_t)TIMER(CCR2)) > 0;
    bool wake = false;
    if (captured && !edge_later) wake |= capture_edge(sr, edge);
    if (sr & CC2IF) wake |= tx_compare();
    if (edge_later) wake |= capture_edge(sr, edge);
    if (sr & CC3IF) wake |= wire_deadline();
    return wake;
}

static uint32_t timer_pending(void) {
    return TIMER(SR) & (TIMER(DIER) | CC1OF);
}

static void timer_irq(void) {
    ++db4b_status.timer_irqs;
    bool wake = false;
    do {
        for (uint32_t sr; (sr = timer_pending()) != 0;) wake |= timer_events(sr);
        REG((uintptr_t)NVIC_ICPR, 0) = BIT(TIM2_IRQ);
    } while (timer_pending());
    if (awaited_echo() || wake) pend_wire();
}

static void set_driver(bool low) {
    irq_off();
    oc_mode(low ? OC_FORCE_HIGH : OC_FORCE_LOW);
    driver = low;
    compare_on = false;
    TIMER(DIER) &= ~(uint32_t)CC2IF;
    irq_on();
}

static void missed_compare(Board *b, uint32_t now) {
    ++db4b_status.compare_misses;
    board_missed_edge(b, now, pad_high());
    set_driver(false);
}

static bool arm_compare(uint16_t raw, uint32_t when, bool low) {
    irq_off();
    TIMER(CCR2) = raw;
    bool ahead = fast_tx_ahead(raw, (uint16_t)TIMER(CNT));
    if (ahead) {
        compare_raw = raw;
        compare_us = when;
        compare_low = low;
        compare_on = true;
        TIMER(SR) = ~(uint32_t)CC2IF;
        oc_mode(OC_TOGGLE);
        TIMER(DIER) |= CC2IF;
    }
    irq_on();
    return ahead;
}

static void scheduled_compare(Board *b, uint32_t now) {
    uint32_t when;
    bool low;
    if (!board_tx_compare(b, &when, &low)) {
        if (compare_on || (TIMER(CCMR1) & OC_MASK) == (OC_TOGGLE << OC_SHIFT)) set_driver(driver);
        return;
    }
    if (compare_on && compare_us == when && compare_low == low) return;
    if (!arm_compare((uint16_t)clock_raw(&app_clock, when), when, low)) missed_compare(b, now);
}

static FastTiming fast_timing(void) {
    return (FastTiming){clock_ticks(&app_clock, TX_HALF_US), clock_ticks(&app_clock, 2 * TX_HALF_US),
                        clock_ticks(&app_clock, CHECK_US), clock_ticks(&app_clock, ECHO_REFERENCE_US),
                        clock_ticks(&app_clock, EARLY_US), clock_ticks(&app_clock, LATE_US)};
}

static void prepare_plan(const Board *b) {
    unsigned key = b->queue[b->head] + 1u;
    if (key == plan_key) return;
    board_tx_plan(b, &fast.plan);
    fast_tx_load(&fast, &timing);
    plan_key = key;
}

static void start_fast(Board *b) {
    prepare_plan(b);
    irq_off();
    oc_mode(OC_FORCE_HIGH);
    uint32_t raw = ticks();
    fast_tx_begin(&fast, (uint16_t)raw);
    driver = true;
    compare_on = false;
    TIMER(DIER) &= ~(uint32_t)CC2IF;
    fast_phase = FAST_ON;
    bool late = !arm_echo_check();
    if (late) freeze_fast();
    irq_on();
    if (late) pend_wire();
    uint32_t start = clock_us(&app_clock, raw);
    board_tx_sync(b, 0, start, start + TX_HALF_US, true);
}

static uint32_t fast_us(uint32_t raw, uint16_t at, uint16_t later) {
    return clock_us(&app_clock, captured_at(raw, at) + (uint16_t)(later - at));
}

static void echo_sync(Board *b, uint32_t raw) {
    if (!fast.echoes) return;
    uint32_t edge = fast_us(raw, fast.edge, fast.edge);
    uint32_t previous = fast.echoes > 1 ? fast_us(raw, fast.previous, fast.previous) : b->edge_at;
    board_echo_sync(b, edge, edge - previous, fast_tx_echo_high(&fast));
}

static void finish_fast(Board *b, FastPhase phase, uint32_t raw, uint32_t now) {
    fast_phase = FAST_OFF;
    if (phase == FAST_LATE) {
        missed_compare(b, now);
        return;
    }
    driver = phase == FAST_FROZEN && fast_tx_low(&fast);
    echo_sync(b, raw);
    if (b->tx.state != TX_BITS) return;
    uint32_t at = fast_us(raw, fast.at, fast.at);
    if (phase == FAST_ENDED) {
        board_tx_sync(b, fast.plan.half_after[fast.done - 1], fast_us(raw, fast.before, fast.before), at, true);
        board_compare_done(b, at);
        return;
    }
    uint32_t next = fast.echoed ? fast_us(raw, fast.at, fast.next) : at + TX_HALF_US;
    board_tx_sync(b, fast.plan.half_after[fast.done], at, next, fast_tx_low(&fast));
    if (!fast_checked) return;
    uint32_t checked = at + CHECK_US;
    board_run(b, checked, b->high);
    apply_drive(b, checked);
}

static bool abort_fast(void) {
    irq_off();
    bool running = fast_phase == FAST_ON;
    if (running) {
        stop_fast(FAST_OFF, OC_FORCE_LOW);
        driver = false;
    }
    irq_on();
    return running;
}

static void apply_drive(Board *b, uint32_t now) {
    if (b->tx.state == TX_BITS && b->tx.half == 0 && b->drive && !driver) {
        start_fast(b);
        return;
    }
    if (b->drive != driver) {
        irq_off();
        uint32_t stamp = ticks();
        irq_on();
        set_driver(b->drive);
        uint32_t actual = clock_us(&app_clock, stamp);
        uint32_t latency = due_at(actual, now) ? actual - now : 0;
        if (b->tx.state == TX_BREAK) {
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
        timing = fast_timing();
        plan_key = 0;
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

static void deliver(Board *b, uint32_t event, uint32_t raw) {
    uint32_t at = clock_us(&app_clock, captured_at(raw, (uint16_t)(event & EVENT_TIME_MASK)));
    unsigned before = b->frames;
    switch ((EventKind)(event >> EVENT_KIND_SHIFT)) {
    case EVENT_CAPTURE:
        board_rx_edge(b, at, !b->high);
        if (b->frames != before) listener_record(&db4b_app, before, at);
        break;
    case EVENT_COMPARE:
        board_compare_done(b, compare_us);
        break;
    case EVENT_MISSED:
        ++db4b_app.overruns;
        board_missed_edge(b, at, pad_high());
        break;
    }
}

static void drain_events(Board *b, unsigned head, uint32_t raw, uint32_t now) {
    for (unsigned tail = event_tail; tail != head; event_tail = ++tail)
        deliver(b, events[tail % EVENT_COUNT], raw);
    if (events_lost) {
        events_lost = false;
        ++db4b_app.overruns;
        board_missed_edge(b, now, pad_high());
    }
}

static void arm_deadline(uint32_t target) {
    irq_off();
    uint32_t now = ticks();
    uint32_t delta = target - now;
    if (delta >= UINT32_C(0x80000000) || delta < MIN_LEAD_TICKS) delta = MIN_LEAD_TICKS;
    else if (delta > MAX_COMPARE_TICKS) delta = MAX_COMPARE_TICKS;
    uint16_t raw = (uint16_t)(now + delta);
    TIMER(CCR3) = raw;
    TIMER(SR) = ~(uint32_t)CC3IF;
    TIMER(DIER) |= CC3IF;
    bool ahead = fast_tx_ahead(raw, (uint16_t)TIMER(CNT));
    irq_on();
    if (!ahead) pend_wire();
}

static void run_wire(Board *b, uint32_t raw, uint32_t now, unsigned compares) {
    unsigned before = b->frames;
    bool raw_high = pad_high();
    if (raw_high == b->high) board_rx_idle(b, now);
    listener_record(&db4b_app, before, now);
    if (b->pending) prepare_plan(b);
    board_run(b, now, raw_high);
    if (compares != compares_fired) return;
    apply_drive(b, now);
    edges_batched = b->tx.state == TX_IDLE || b->tx.state == TX_RECHARGE;
    if (fast_phase == FAST_ON) return;
    arm_deadline(clock_raw(&app_clock, board_deadline(b, now)));
    if (raw - app_clock.raw >= TIMER_WRAP) clock_rebase(&app_clock, raw, 0);
}

void wire_service(void) {
    Board *b = &db4b_app.board;
    irq_off();
    unsigned head = event_head, cut = fast_cut, compares = compares_fired, serial = inputs_serial;
    FastPhase phase = fast_phase;
    uint32_t raw = ticks();
    irq_on();
    uint32_t now = clock_us(&app_clock, raw);
    if (phase >= FAST_ENDED) {
        drain_events(b, cut, raw, now);
        finish_fast(b, phase, raw, now);
    }
    drain_events(b, head, raw, now);
    if (phase == FAST_OFF && serial == applied_serial && b->tx.state == TX_IDLE) {
        uint32_t next = board_deadline(b, now);
        if (!due_at(now, next)) {
            arm_deadline(clock_raw(&app_clock, next));
            return;
        }
    }
    applied_serial = serial;
    apply_inputs(b, raw, now);
    if (phase == FAST_ON) {
        if (b->tx.state == TX_BITS || !abort_fast()) return;
        echo_sync(b, raw);
    }
    run_wire(b, raw, now, compares);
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

static void wait_regulator(void) {
    while (PWR(PWR_CSR) & VOS_BUSY) {}
}

static void clock_setup(void) {
    RCC(RCC_APB1ENR) |= PWR_ENABLE;
    (void)RCC(RCC_APB1ENR);
    RCC(RCC_ICSCR) = (RCC(RCC_ICSCR) & ~(uint32_t)MSI_RANGE_MASK) | MSI_RANGE_4MHZ;
    wait_regulator();
    PWR(PWR_CR) = (PWR(PWR_CR) & ~(uint32_t)VOS_MASK) | VOS_LOW;
    wait_regulator();
}

static void timer_setup(void) {
    RCC(RCC_APB1ENR) |= TIM2_ENABLE;
    RCC(RCC_APB1SMENR) |= TIM2_ENABLE;
    (void)RCC(RCC_APB1ENR);
    TIMER(ARR) = UINT16_MAX;
    TIMER(EGR) = UG;
    TIMER(SR) = 0;
    TIMER(CCMR1) = CC1_DIRECT | CAPTURE_FILTER | (OC_FORCE_LOW << OC_SHIFT);
    TIMER(CCER) = CC1_BOTH | CC2_ENABLE;
    TIMER(DIER) = UIF | CC1IF | CC3IF;
    TIMER(CCR3) = MIN_LEAD_TICKS;
    set_irq_priority(TIM2_IRQ, PRIORITY_EDGES);
    REG((uintptr_t)SCB_SHPR3, 0) = (uint32_t)PRIORITY_WIRE << PRIORITY_BITS_SHIFT << PENDSV_PRIORITY_SHIFT;
    REG((uintptr_t)NVIC_ISER, 0) = BIT(TIM2_IRQ);
    TIMER(CR1) = CEN;
}

static uint32_t wall_now(AppClock *clock) {
    irq_off();
    uint32_t raw = ticks();
    *clock = app_clock;
    irq_on();
    return clock_us(clock, raw);
}

static uint32_t earlier(uint32_t now, uint32_t a, uint32_t b) {
    if (due_at(now, a) || due_at(now, b)) return now;
    return a - now < b - now ? a : b;
}

static bool arm_wake(uint32_t target) {
    uint32_t now = ticks();
    uint32_t delta = target - now;
    if (delta >= UINT32_C(0x80000000) || delta < MIN_LEAD_TICKS) return false;
    if (delta > MAX_COMPARE_TICKS) delta = MAX_COMPARE_TICKS;
    uint16_t raw = (uint16_t)(now + delta);
    TIMER(CCR4) = raw;
    TIMER(SR) = ~(uint32_t)CC4IF;
    TIMER(DIER) |= CC4IF;
    return fast_tx_ahead(raw, (uint16_t)TIMER(CNT));
}

static void wait_foreground(uint32_t when, const AppInputs *updated) {
    AppClock clock;
    uint32_t now = wall_now(&clock);
    uint32_t target = clock_raw(&clock, when);
    irq_off();
    if (updated) {
        inputs = *updated;
        ++inputs_serial;
        pend_wire();
    }
    if (!due_at(now, when) && arm_wake(target)) __asm volatile("dsb\nwfi" ::: "memory");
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
        AppClock clock;
        uint32_t now = wall_now(&clock);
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
        wait_foreground(next, changed ? &updated : 0);
    }
}

void reset(void) {
    clear_bss();
    clock_setup();
    epoch = 0;
    used_reference_at = 0;
    consumed_key_at = 0;
    driver = false;
    compare_on = false;
    fast_phase = FAST_OFF;
    inputs = (AppInputs){0};
    db4b_status = (AppStatus){0};
    clock_init(&app_clock);
    timing = fast_timing();
    gpio_setup();
    listener_init(&db4b_app, pad_high());
    db4b_app.board.random = uid(0) ^ (uid(1) << 7) ^ (uid(2) << 17);
    if (!db4b_app.board.random) db4b_app.board.random = 1;
    timer_setup();
    foreground();
}
