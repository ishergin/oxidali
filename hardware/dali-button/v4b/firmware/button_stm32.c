#include "app_button.h"
#include "app_hw.h"
#include "button_nfc.h"
#include "nfc.h"
#include "boot_app.h"
#include "image.h"

#define LED_TIMER(offset) REG(UINT32_C(0x40000400), offset)
#define FLASH(offset) REG(UINT32_C(0x40022000), offset)
#define SYSCFG(offset) REG(UINT32_C(0x40010000), offset)
#define EXTI(offset) REG(UINT32_C(0x40010400), offset)
#define IWDG(offset) REG(UINT32_C(0x40003000), offset)

enum {
    LED_TIMER_ENABLE = BIT(1), LED_PERIOD = 254, LED_PRESCALER = 63, CCMR2 = 0x1c,
    LED_PWM_PAIR = 0x6868, LED_OUTPUTS = 0x1111,
    LEDS_A_MODES = 0x0f << 12, LEDS_A_FUNCTION = 0x0a << 12, LEDS_B_MODES = 0x0f, LEDS_B_FUNCTION = 0x0a,
    SYSCFG_ENABLE = BIT(0), EXTICR4 = 0x14, KEY_PORTS = 0xffff, KEY_PORT_B = 0x1111,
    EXTI_IMR = 0, EXTI_RTSR = 0x08, EXTI_FTSR = 0x0c, EXTI_PR = 0x14, KEY_LINES = 0x0f << 12,
    IWDG_KR = 0, IWDG_PR = 4, WATCHDOG_START = 0xcccc, WATCHDOG_OPEN = 0x5555, WATCHDOG_REFRESH = 0xaaaa,
    WATCHDOG_DIVIDE_256 = 6, SCB_AIRCR = 0xe000ed0c, RESET_REQUEST = 0x05fa0004,
    FLASH_OPTR = 0x1c, BROWNOUT_SHIFT = 16, BROWNOUT_MASK = 0x0f,
    UID_BASE = 0x1ff80050, UID_LAST = 0x14, UID_WORDS = 3, SERIAL_BYTES = 8
};

#define LED_FUNCTIONS_A UINT32_C(0x22000000)
#define LED_FUNCTIONS_A_MASK UINT32_C(0xff000000)
#define LED_FUNCTIONS_B UINT32_C(0x22)
#define LED_FUNCTIONS_B_MASK UINT32_C(0xff)

__attribute__((section(".image_header"), used))
const ImageHeader image_header_place = IMAGE_HEADER_RESERVED;

ButtonApp db4b_button;
volatile uint32_t db4b_brownout;
static volatile bool keys_changed;
static volatile uint32_t wanted_pages, checked_pages;
static volatile AppImage check_result;
static bool lit;

static void refresh_watchdog(void) {
    IWDG(IWDG_KR) = WATCHDOG_REFRESH;
}

static void start_watchdog(void) {
    IWDG(IWDG_KR) = WATCHDOG_START;
    IWDG(IWDG_KR) = WATCHDOG_OPEN;
    IWDG(IWDG_PR) = WATCHDOG_DIVIDE_256;
    refresh_watchdog();
}

static void watch_keys(void) {
    RCC(RCC_APB2ENR) |= SYSCFG_ENABLE;
    (void)RCC(RCC_APB2ENR);
    SYSCFG(EXTICR4) = (SYSCFG(EXTICR4) & ~(uint32_t)KEY_PORTS) | KEY_PORT_B;
    EXTI(EXTI_RTSR) |= KEY_LINES;
    EXTI(EXTI_FTSR) |= KEY_LINES;
    EXTI(EXTI_PR) = KEY_LINES;
    EXTI(EXTI_IMR) |= KEY_LINES;
    set_irq_priority(KEY_LINES_IRQ, PRIORITY_SERVICE);
    set_irq_priority(SERVICE_IRQ, PRIORITY_SERVICE);
    REG((uintptr_t)NVIC_ISER, 0) = BIT(KEY_LINES_IRQ) | BIT(SERVICE_IRQ);
}

void key_lines_irq(void) {
#if DB4B_NFC
    nfc_arrival_irq();
#endif
    if (EXTI(EXTI_PR) & KEY_LINES) keys_changed = true;
    EXTI(EXTI_PR) = KEY_LINES;
    button_hw_pend_service();
}

bool button_hw_keys_changed(void) {
    bool changed = keys_changed;
    keys_changed = false;
    return changed;
}

void button_hw_pend_service(void) {
    REG((uintptr_t)NVIC_ISPR, 0) = BIT(SERVICE_IRQ);
}

static void read_serial(uint8_t serial[SERIAL_BYTES]) {
    uint32_t uid[UID_WORDS];
    uint8_t digest[BUTTON_DIGEST_BYTES];
    for (unsigned word = 0; word < UID_WORDS; ++word)
        uid[word] = REG((uintptr_t)UID_BASE, word < 2 ? word * sizeof(uint32_t) : UID_LAST);
    button_sha256((const uint8_t *)uid, sizeof(uid), digest);
    for (unsigned at = 0; at < SERIAL_BYTES; ++at) serial[at] = digest[at];
}

static ButtonIdentity identity(void) {
    const volatile ImageHeader *header = (const volatile ImageHeader *)(uintptr_t)(BOOT_IMAGE_ADDRESS + IMAGE_HEADER_OFFSET);
    ButtonIdentity id = {.gtin = {DB4B_GTIN}, .hardware = {DB4B_HARDWARE_MAJOR, DB4B_HARDWARE_MINOR},
                         .firmware = {header->firmware[0], header->firmware[1]}};
    read_serial(id.serial);
    return id;
}

void button_hw_start(Board *b, uint32_t now, uint32_t entropy) {
    start_watchdog();
    db4b_brownout = FLASH(FLASH_OPTR) >> BROWNOUT_SHIFT & BROWNOUT_MASK;
    ButtonIdentity id = identity();
    button_app_boot(&db4b_button, b, &id, now, entropy);
#if DB4B_NFC
    nfc_init();
#endif
    watch_keys();
}

uint32_t button_hw_service(Board *b, const AppPower *power, uint32_t next) {
    refresh_watchdog();
    next = button_app_service(&db4b_button, b, power, next);
#if DB4B_NFC
    next = button_nfc_service(&db4b_button, b, power, next);
#endif
    return next;
}

bool button_hw_storing(void) {
    return db4b_button.page_loaded || nv_pending(&db4b_button.nv);
}

static void lights_on(void) {
    RCC(RCC_APB1ENR) |= LED_TIMER_ENABLE;
    RCC(RCC_APB1SMENR) |= LED_TIMER_ENABLE;
    (void)RCC(RCC_APB1ENR);
    LED_TIMER(PSC) = LED_PRESCALER;
    LED_TIMER(ARR) = LED_PERIOD;
    LED_TIMER(CCMR1) = LED_PWM_PAIR;
    LED_TIMER(CCMR2) = LED_PWM_PAIR;
    LED_TIMER(CCER) = LED_OUTPUTS;
    LED_TIMER(EGR) = UG;
    LED_TIMER(CR1) = CEN;
    GPIOA(PIN_AF) = (GPIOA(PIN_AF) & ~LED_FUNCTIONS_A_MASK) | LED_FUNCTIONS_A;
    GPIOB(PIN_AF) = (GPIOB(PIN_AF) & ~LED_FUNCTIONS_B_MASK) | LED_FUNCTIONS_B;
    GPIOA(PIN_MODE) = (GPIOA(PIN_MODE) & ~(uint32_t)LEDS_A_MODES) | LEDS_A_FUNCTION;
    GPIOB(PIN_MODE) = (GPIOB(PIN_MODE) & ~(uint32_t)LEDS_B_MODES) | LEDS_B_FUNCTION;
}

static void lights_off(void) {
    GPIOA(PIN_MODE) |= LEDS_A_MODES;
    GPIOB(PIN_MODE) |= LEDS_B_MODES;
    LED_TIMER(CR1) = 0;
    RCC(RCC_APB1ENR) &= ~(uint32_t)LED_TIMER_ENABLE;
}

void app_port_lights(const uint8_t duty[BUTTON_LIGHTS]) {
    bool wanted = (duty[0] | duty[1] | duty[2] | duty[3]) != 0;
    if (wanted && !lit) lights_on();
    if (wanted)
        for (unsigned led = 0; led < BUTTON_LIGHTS; ++led) LED_TIMER(CCR1 + led * sizeof(uint32_t)) = duty[led];
    if (!wanted && lit) lights_off();
    lit = wanted;
}

AppImage app_port_check_image(uint32_t pages) {
    if (wanted_pages != pages) {
        wanted_pages = pages;
        check_result = APP_IMAGE_BUSY;
    }
    if (!pages) return checked_pages ? APP_IMAGE_BUSY : APP_IMAGE_REFUSED;
    return check_result;
}

static bool take_check(void) {
    irq_off();
    checked_pages = check_result == APP_IMAGE_BUSY ? wanted_pages : 0;
    bool wanted = checked_pages != 0;
    if (!wanted) __asm volatile("dsb\nwfi" ::: "memory");
    irq_on();
    return wanted;
}

static void finish_check(bool authentic) {
    irq_off();
    if (wanted_pages == checked_pages) check_result = authentic ? APP_IMAGE_AUTHENTIC : APP_IMAGE_REFUSED;
    checked_pages = 0;
    irq_on();
}

void button_hw_background(void) {
    for (;;) {
        if (!take_check()) continue;
        const uint8_t *slot = (const uint8_t *)(uintptr_t)BOOT_OTHER_ADDRESS;
        finish_check(image_check(slot, checked_pages, image_public_key) == IMAGE_AUTHENTIC);
    }
}

bool app_port_on_trial(void) { return boot_app_on_trial(); }
bool app_port_confirm(void) { return boot_app_confirm(); }

void app_port_restart(bool new_image) {
    if (new_image) (void)boot_app_try_other();
    __asm volatile("dsb");
    REG((uintptr_t)SCB_AIRCR, 0) = RESET_REQUEST;
    __asm volatile("dsb");
    for (;;) {}
}
