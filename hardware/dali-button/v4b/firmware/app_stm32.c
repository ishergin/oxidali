#include "app_hw.h"
#include "capture.h"
#include "fast_tx.h"
#include "store.h"
#if DB4B_DEVICE_PROFILE
#include "app_button.h"
#elif DB4B_NFC
#include "nfc_password.h"
#endif

enum {
    RX_PIN = BIT(0), TX_PIN = BIT(1), TX_RELEASE_MASK = BIT(17), KEY_PIN = 12, KEY_MASK = 15,
    PA012_MODES = 0x3f, PA012_CONFIG = 0x3a, PA01_AF = 0x22, PB_KEYS_MODES = 0xffu << 24,
    PB_KEYS_PULL = 0x55u << 24, CC1_BOTH = BIT(0) | BIT(1) | BIT(3), CC2_ENABLE = BIT(4),
    CC1_DIRECT = 1, CAPTURE_FILTER = 11 << 4, OC_SHIFT = 12, OC_MASK = 7 << OC_SHIFT,
    OC_TOGGLE = 3, OC_FORCE_LOW = 4, OC_FORCE_HIGH = 5, MIN_LEAD_TICKS = 96, LATE_TICKS = 4194, MAX_COMPARE_TICKS = 30000,
    KEY_POLL_US = 4000, KEY_IDLE_POLL_US = 16000, KEYS_ACTIVE_US = 2500000, NFC_SETTLE_US = 1000000, NFC_PROVISION_STEPS = 2,
    UID_BASE = 0x1ff80050, UID_LAST = 0x14,
    EVENT_COUNT = 32, EVENT_BATCH = 8, EVENT_KIND_SHIFT = 16, EVENT_TIME_MASK = UINT16_MAX,
    PENDSV_VECTOR = 14, TIM2_VECTOR = 16 + TIM2_IRQ, TIM21_VECTOR = 16 + TIM21_IRQ, VECTOR_COUNT = 48,
    HOLD_LEAD_TICKS = 1300, UID_WORDS = 3
};

#define HASH_START UINT32_C(2166136261)
#define HASH_PRIME UINT32_C(16777619)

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
#if DB4B_DEVICE_PROFILE
static volatile bool fast_reply, fast_reply_high, core_held, wire_waits;
#endif
static volatile bool driver, compare_on, compare_low;
static volatile uint16_t compare_raw;
static uint32_t compare_us;
void reset(void);
void clear_bss(void);
void wire_service(void);
static void timer_irq(void);
#if DB4B_DEVICE_PROFILE
static void service_irq(void);
#endif
static void apply_drive(Board *b, uint32_t now);
extern const uint32_t stack_top;

static inline void pend_wire(void) { REG((uintptr_t)SCB_ICSR, 0) = PENDSV_SET; }

static void oc_mode(unsigned mode) {
    TIMER(CCMR1) = (TIMER(CCMR1) & ~(uint32_t)OC_MASK) | (mode << OC_SHIFT);
}

static void fail_safe(void) {
    GPIOA(PIN_SET) = TX_RELEASE_MASK;
    GPIOA(PIN_MODE) &= ~(UINT32_C(3) << 2);
    for (;;) __asm volatile("wfi");
}

#if DB4B_DEVICE_PROFILE
enum { KEY_LINES_VECTOR = 16 + KEY_LINES_IRQ, SERVICE_VECTOR = 16 + SERVICE_IRQ };

_Noreturn void button_fault(void) {
    irq_off();
    fail_safe();
    __builtin_unreachable();
}

__attribute__((section(".vectors"), used))
const uintptr_t vectors[VECTOR_COUNT] = {
    (uintptr_t)&stack_top, (uintptr_t)reset, [2 ... PENDSV_VECTOR - 1] = (uintptr_t)fail_safe,
    [PENDSV_VECTOR] = (uintptr_t)wire_service, [PENDSV_VECTOR + 1 ... KEY_LINES_VECTOR - 1] = (uintptr_t)fail_safe,
    [KEY_LINES_VECTOR] = (uintptr_t)key_lines_irq,
    [KEY_LINES_VECTOR + 1 ... TIM2_VECTOR - 1] = (uintptr_t)fail_safe,
    [TIM2_VECTOR] = (uintptr_t)timer_irq, [TIM2_VECTOR + 1 ... TIM21_VECTOR - 1] = (uintptr_t)fail_safe,
    [TIM21_VECTOR] = (uintptr_t)reference_irq, [TIM21_VECTOR + 1 ... SERVICE_VECTOR - 1] = (uintptr_t)fail_safe,
    [SERVICE_VECTOR] = (uintptr_t)service_irq, [SERVICE_VECTOR + 1 ... VECTOR_COUNT - 1] = (uintptr_t)fail_safe
};
#else
__attribute__((section(".vectors"), used))
const uintptr_t vectors[VECTOR_COUNT] = {
    (uintptr_t)&stack_top, (uintptr_t)reset, [2 ... PENDSV_VECTOR - 1] = (uintptr_t)fail_safe,
    [PENDSV_VECTOR] = (uintptr_t)wire_service, [PENDSV_VECTOR + 1 ... TIM2_VECTOR - 1] = (uintptr_t)fail_safe,
    [TIM2_VECTOR] = (uintptr_t)timer_irq, [TIM2_VECTOR + 1 ... TIM21_VECTOR - 1] = (uintptr_t)fail_safe,
    [TIM21_VECTOR] = (uintptr_t)reference_irq, [TIM21_VECTOR + 1 ... VECTOR_COUNT - 1] = (uintptr_t)fail_safe
};
#endif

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
#if DB4B_DEVICE_PROFILE
    if (fast_reply) {
        if (fast_reply_adjust(&fast, edge, (uint16_t)TIMER(CNT))) {
            if (!arm_toggle(fast.next)) {
                stop_fast(FAST_LATE, OC_FORCE_LOW);
                return true;
            }
        } else {
            fast.previous = fast.edge;
            fast.edge = edge;
            ++fast.echoes;
        }
        fast_reply_high = !fast_reply_high;
        return false;
    }
#endif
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

#if DB4B_DEVICE_PROFILE
static bool arm_reply_toggle(void) {
    return arm_toggle(fast_reply_next(&fast));
}
#endif

__attribute__((noinline)) static bool tx_compare(void) {
    if (fast_phase == FAST_ON) {
        if (!fast_tx_fired(&fast)) {
            stop_fast(FAST_LATE, OC_FORCE_LOW);
            return true;
        }
        if (!fast_tx_last(&fast)) {
#if DB4B_DEVICE_PROFILE
            if (fast_reply && !arm_reply_toggle()) {
                stop_fast(FAST_LATE, OC_FORCE_LOW);
                return true;
            }
#endif
            return false;
        }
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
#if DB4B_DEVICE_PROFILE
    if (sr & CC4IF) button_hw_pend_service();
#endif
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
                        clock_ticks(&app_clock, CHECK_US), clock_echo_reference(&app_clock),
                        clock_ticks(&app_clock, EARLY_US), clock_ticks(&app_clock, LATE_US)};
}

static void prepare_plan(const Board *b) {
#if DB4B_DEVICE_PROFILE
    unsigned key = board_plan_frame(b);
#else
    unsigned key = b->queue[b->head] + 1u;
#endif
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
#if DB4B_DEVICE_PROFILE
    fast_reply = b->replying;
    fast_reply_high = b->high;
    bool late;
    if (fast_reply) {
        late = !arm_reply_toggle();
        TIMER(SR) = ~(uint32_t)CC2IF;
        oc_mode(OC_TOGGLE);
        TIMER(DIER) |= CC2IF;
    } else
        late = !arm_echo_check();
#else
    bool late = !arm_echo_check();
#endif
    if (late) {
#if DB4B_DEVICE_PROFILE
        if (fast_reply) stop_fast(FAST_LATE, OC_FORCE_LOW);
        else
#endif
            freeze_fast();
    }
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

#if DB4B_DEVICE_PROFILE
static void adopt_reception(Board *b) {
    if (!fast.echoes) return;
    unsigned last = fast.echoes - 1;
    unsigned half = last ? fast.plan.half_after[last - 1] + 1u : 0;
    board_rx_adopt(b, half, b->edge_at - half * TX_HALF_US);
}

static void finish_echo(Board *b, FastPhase phase, uint32_t raw) {
    if (!fast_reply) {
        echo_sync(b, raw);
        if (phase == FAST_FROZEN) adopt_reception(b);
        return;
    }
    if (!fast.echoes) return;
    uint32_t edge = fast_us(raw, fast.edge, fast.edge);
    uint32_t previous = fast.echoes > 1 ? fast_us(raw, fast.previous, fast.previous) : b->edge_at;
    board_echo_sync(b, edge, edge - previous, fast_reply_high);
}
#endif

static void finish_fast(Board *b, FastPhase phase, uint32_t raw, uint32_t now) {
    fast_phase = FAST_OFF;
    if (phase == FAST_LATE) {
        missed_compare(b, now);
        return;
    }
    driver = phase == FAST_FROZEN && fast_tx_low(&fast);
#if DB4B_DEVICE_PROFILE
    finish_echo(b, phase, raw);
#else
    echo_sync(b, raw);
#endif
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
        if (b->tx.state == TX_BREAK || b->tx.state == TX_VIOLATE) {
            b->tx.due += latency;
            b->tx.check_at += latency;
        }
    }
    scheduled_compare(b, now);
}

static void apply_inputs(Board *b, uint32_t raw, uint32_t now) {
    uint32_t cal_at = inputs.clock_at;
    bool clock_ok = inputs.clock_span && now - cal_at < CLOCK_STALE_US;
    if (!clock_ok) db4b_status.clock_span = 0;
    if (clock_ok && b->tx.state == TX_IDLE && (cal_at != used_reference_at || !db4b_status.clock_span)) {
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
    if (now - target >= LATE_TICKS && now - target < UINT32_C(0x80000000)) delta = LATE_TICKS;
    else if (delta >= UINT32_C(0x80000000) || delta < MIN_LEAD_TICKS) delta = MIN_LEAD_TICKS;
    else if (delta > MAX_COMPARE_TICKS) delta = MAX_COMPARE_TICKS;
    uint16_t raw = (uint16_t)(now + delta);
    TIMER(CCR3) = raw;
    TIMER(SR) = ~(uint32_t)CC3IF;
    TIMER(DIER) |= CC3IF;
    bool ahead = fast_tx_ahead(raw, (uint16_t)TIMER(CNT));
    irq_on();
    if (!ahead) pend_wire();
}

static bool sample_line(Board *b, unsigned head, uint32_t *now) {
    bool high = pad_high();
    if (high == b->high) {
        b->raw = high;
        return high;
    }
    irq_off();
    uint32_t raw = ticks();
    high = pad_high();
    bool pending = head != event_head || (TIMER(SR) & (CC1IF | CC1OF));
    irq_on();
    uint32_t at = clock_us(&app_clock, raw);
    if (pending) {
        b->raw_at = at;
        b->raw = high;
    } else if (board_reconcile_level(b, at, high)) {
        *now = at;
        ++db4b_app.overruns;
    }
    return high;
}

static void run_wire(Board *b, uint32_t raw, uint32_t now, unsigned compares, bool raw_high) {
    unsigned before = b->frames;
    if (raw_high == b->high) board_rx_idle(b, now);
    listener_record(&db4b_app, before, now);
#if DB4B_DEVICE_PROFILE
    if (board_has_work(b)) prepare_plan(b);
#else
    if (b->pending) prepare_plan(b);
#endif
    board_run(b, now, raw_high);
    if (compares != compares_fired) return;
    apply_drive(b, now);
    edges_batched = b->tx.state == TX_IDLE || b->tx.state == TX_RECHARGE || b->tx.state == TX_ANSWER;
    if (fast_phase == FAST_ON) return;
    arm_deadline(clock_raw(&app_clock, board_deadline(b, now)));
    if (raw - app_clock.raw >= TIMER_WRAP) clock_rebase(&app_clock, raw, 0);
}

void wire_service(void) {
    Board *b = &db4b_app.board;
#if DB4B_DEVICE_PROFILE
    if (core_held) {
        wire_waits = true;
        return;
    }
#endif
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
    bool raw_high = phase == FAST_ON ? true : sample_line(b, head, &now);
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
        raw_high = sample_line(b, head, &now);
    }
    run_wire(b, raw, now, compares, raw_high);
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
    wait_regulator();
    PWR(PWR_CR) = (PWR(PWR_CR) & ~(uint32_t)VOS_MASK) | VOS_RANGE2;
    wait_regulator();
    RCC(RCC_ICSCR) = (RCC(RCC_ICSCR) & ~(uint32_t)MSI_RANGE_MASK) | MSI_RANGE_4MHZ;
    while (!(RCC(RCC_CR) & MSI_READY)) {}
    for (unsigned i = 0; i < MSI_SETTLE_CYCLES; ++i) __asm volatile("nop");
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
    TIMER(DIER) = UIF | CC1IF | CC3IF | CC4IF;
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
    return fast_tx_ahead(raw, (uint16_t)TIMER(CNT));
}

static void publish(const AppInputs *updated) {
    irq_off();
    inputs = *updated;
    ++inputs_serial;
    pend_wire();
    irq_on();
}

static bool sleep_until(uint32_t when) {
    AppClock clock;
    uint32_t now = wall_now(&clock);
    uint32_t target = clock_raw(&clock, when);
    irq_off();
    return !due_at(now, when) && arm_wake(target);
}

static uint32_t uid(unsigned word) {
    return REG((uintptr_t)UID_BASE, word < 2 ? word * sizeof(uint32_t) : UID_LAST);
}

static uint32_t random_seed(void) {
    uint32_t hash = HASH_START;
    for (unsigned word = 0; word < UID_WORDS; ++word) {
        for (unsigned shift = 0; shift < 32; shift += 8) hash = (hash ^ (uid(word) >> shift & UINT8_MAX)) * HASH_PRIME;
    }
    return hash ? hash : 1;
}

#if DB4B_NFC && !DB4B_DEVICE_PROFILE
#if NFC_PROVISION
static bool request_step(unsigned step) {
    if (step == 0) return nfc_request_device_info(uid(0), uid(1), uid(2));
    return nfc_result() == NFC_OK && nfc_request_protection(NFC_BUILD_PASSWORD);
}

static void provision_tag(uint32_t now) {
    static unsigned step;
    static uint32_t stable;
    if (!db4b_status.store_permitted || !db4b_status.clock_span) {
        stable = 0;
        return;
    }
    if (!stable) stable = now;
    if (step >= NFC_PROVISION_STEPS || now - stable < NFC_SETTLE_US || !request_step(step)) return;
    ++step;
    ++db4b_status.nfc_requests;
}
#endif

static uint32_t service_nfc(uint32_t now, uint32_t limit) {
#if NFC_PROVISION
    provision_tag(now);
#endif
    if (nfc_pending() && !db4b_status.store_permitted) nfc_cancel_low_power(now);
    uint32_t next = nfc_pending() ? earlier(now, limit, nfc_service(now)) : limit;
    db4b_status.nfc_result = nfc_result();
    return next;
}
#endif

#if DB4B_DEVICE_PROFILE
bool app_port_hold_core(const Board *b) {
    irq_off();
    bool wire_soon = (TIMER(DIER) & CC3IF) && (uint16_t)(TIMER(CCR3) - TIMER(CNT)) < HOLD_LEAD_TICKS;
    bool free = !board_transmitting(b) && fast_phase == FAST_OFF && !wire_soon;
    core_held = free;
    irq_on();
    return free;
}

uint32_t app_port_now(void) {
    AppClock clock;
    return wall_now(&clock);
}

void app_port_release_core(void) {
    irq_off();
    core_held = false;
    if (wire_waits) pend_wire();
    wire_waits = false;
    irq_on();
}

bool app_port_reserve(Board *b, uint32_t now) {
    irq_off();
    bool permitted = board_line_free(b, now) && !driver && !compare_on && fast_phase == FAST_OFF && pad_high();
    if (permitted) b->persistence_busy = true;
    irq_on();
    return permitted;
}

void app_port_release(Board *b) {
    if (!b->persistence_busy) return;
    irq_off();
    b->persistence_busy = false;
    pend_wire();
    irq_on();
}
#endif

typedef struct {
    Reference reference;
    StoreAdc adc;
    AppInputs inputs;
    uint32_t key_due;
#if DB4B_DEVICE_PROFILE
    uint32_t app_due, keys_quiet_at;
#endif
} Foreground;

static Foreground foreground;

static uint32_t key_period(Foreground *f, uint32_t now) {
#if DB4B_DEVICE_PROFILE
    if (!f->inputs.key_bits && due_at(now, f->keys_quiet_at)) {
        f->keys_quiet_at = now;
        return KEY_IDLE_POLL_US;
    }
#else
    (void)f, (void)now;
#endif
    return KEY_POLL_US;
}

static bool sample_keys(Foreground *f, uint32_t now) {
#if DB4B_DEVICE_PROFILE
    bool moved = button_hw_keys_changed();
    if (moved) f->keys_quiet_at = now + KEYS_ACTIVE_US;
    if (!moved && !due_at(now, f->key_due)) return false;
#else
    if (!due_at(now, f->key_due)) return false;
#endif
    f->inputs.key_bits = (~GPIOB(PIN_IN) >> KEY_PIN) & KEY_MASK;
    f->inputs.key_at = now;
    f->key_due = now + key_period(f, now);
    return true;
}

static bool sample_supply(Foreground *f, uint32_t now) {
    uint16_t mv;
    if (!store_service(&f->adc, now, &mv)) return false;
    f->inputs.store_mv = mv;
    f->inputs.store_at = now;
    return true;
}

static bool sample_clock(Foreground *f, uint32_t now) {
    Reference *r = &f->reference;
    reference_service(r, now);
    reference_expire(r, now);
    if (r->last == f->inputs.clock_at && r->span == f->inputs.clock_span) return false;
    f->inputs.clock_span = r->span;
    f->inputs.clock_at = r->last;
    return true;
}

static bool sample_all(Foreground *f, uint32_t now) {
    bool keys = sample_keys(f, now), supply = sample_supply(f, now), clock = sample_clock(f, now);
    return keys || supply || clock;
}

static uint32_t sampling_due(Foreground *f, uint32_t now) {
#if DB4B_DEVICE_PROFILE && !DB4B_EMULATION
    if (!f->adc.phase && button_hw_storing()) f->adc.due = earlier(now, f->adc.due, now + NV_ADC_RESTART_US);
#endif
    return earlier(now, f->key_due, earlier(now, f->adc.due, f->reference.due));
}

static void start_foreground(Foreground *f) {
    reference_init(&f->reference);
    store_init(&f->adc);
}

#if DB4B_DEVICE_PROFILE
static void serve_button(Foreground *f, uint32_t now) {
    const AppInputs *in = &f->inputs;
    AppPower power = {now, in->store_at, in->store_mv, in->clock_span && now - in->clock_at < CLOCK_STALE_US};
    f->app_due = button_hw_service(&db4b_app.board, &power, now + KEY_IDLE_POLL_US);
}

static void service_irq(void) {
    Foreground *f = &foreground;
    AppClock clock;
    uint32_t now = wall_now(&clock);
    bool changed = sample_all(f, now);
    if (changed) publish(&f->inputs);
    if (changed || due_at(now, f->app_due)) serve_button(f, now);
    if (!sleep_until(earlier(now, sampling_due(f, now), f->app_due))) button_hw_pend_service();
    irq_on();
}

static void run(void) {
    start_foreground(&foreground);
    button_hw_pend_service();
    button_hw_background();
}
#else
static void run(void) {
    Foreground *f = &foreground;
    start_foreground(f);
#if DB4B_NFC
    nfc_init();
#endif
    for (;;) {
        AppClock clock;
        uint32_t now = wall_now(&clock);
        bool changed = sample_all(f, now);
        uint32_t next = sampling_due(f, now);
#if DB4B_NFC
        next = service_nfc(now, next);
#endif
        if (changed) publish(&f->inputs);
        if (sleep_until(next)) __asm volatile("dsb\nwfi" ::: "memory");
        irq_on();
    }
}
#endif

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
    db4b_app.board.random = random_seed();
#if DB4B_DEVICE_PROFILE
    button_hw_start(&db4b_app.board, 0, db4b_app.board.random);
#endif
    timer_setup();
    run();
}
