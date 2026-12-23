#include "button_app.h"
#include "store.h"

enum {
    PAGE_ERASE, PAGE_FIRST_HALF, PAGE_SECOND_HALF, PAGE_VERIFY,
    HALF_WORDS = BUTTON_PAGE_WORDS / 2, PAGE_ATTEMPTS = 3,
    LIGHTS_PERIOD_US = 20000, HOLD_RETRY_US = 1000, IO_LATEST_US = 100000,
    RESTART_LATEST_US = 2000000, FAREWELL_US = 1000000, TRIAL_US = 600000000
};

typedef struct {
    uint32_t unsaved, restart, pages;
    uint32_t variables[BUTTON_VARIABLE_WORDS], settings[BUTTON_SETTING_WORDS];
} Exchange;

void button_app_boot(ButtonApp *app, Board *b, const ButtonIdentity *identity, uint32_t now, uint32_t entropy) {
    *app = (ButtonApp){.lights_at = now, .trial_until = now + TRIAL_US, .confirmed = !app_port_on_trial()};
    (void)nv_boot(&app->nv);
    button_start(&b->core, identity, nv_stored(&app->nv, NV_VARIABLES), nv_stored(&app->nv, NV_SETTINGS), now, entropy);
}

static void hand_over(ButtonApp *app, ButtonCore *core) {
    if (app->page_result != APP_PAGE_OPEN)
        button_page_done(core, app->page_index, app->page_result == APP_PAGE_WRITTEN);
    if (app->verdict != APP_IMAGE_BUSY) button_checked(core, app->verdict == APP_IMAGE_AUTHENTIC);
    app->page_result = APP_PAGE_OPEN;
    app->verdict = APP_IMAGE_BUSY;
}

static void fetch_page(ButtonApp *app, ButtonCore *core) {
    if (app->flash_busy) return;
    uint32_t started = app->page_index;
    app->page_loaded = button_page(core, &app->page_index, app->page);
    if (!app->page_loaded || app->page_index != started) app->page_step = PAGE_ERASE;
}

static void collect(ButtonApp *app, ButtonCore *core, Exchange *x) {
    x->unsaved = button_unsaved(core);
    if (x->unsaved & (BUTTON_UNSAVED_VARIABLES | BUTTON_SAVE_NOW)) button_variables(core, x->variables);
    if (x->unsaved & BUTTON_UNSAVED_SETTINGS) button_settings(core, x->settings);
    button_saved(core, x->unsaved);
    fetch_page(app, core);
    x->pages = button_pages_to_check(core);
    x->restart = button_restart(core);
}

static bool exchange(ButtonApp *app, Board *b, const AppPower *power, Exchange *x) {
    if (!app_port_hold_core(b)) return false;
    hand_over(app, &b->core);
    collect(app, &b->core, x);
    bool lights_due = reached(power->now, app->lights_at);
    if (lights_due) {
        button_supply(&b->core, power->store_mv);
        button_lights(&b->core, power->now, app->duty);
    }
    app_port_release_core();
    if (lights_due) {
        app_port_lights(app->duty);
        app->lights_at = power->now + LIGHTS_PERIOD_US;
    }
    return true;
}

static void request_records(ButtonApp *app, const Exchange *x, uint32_t now) {
    if (x->unsaved & BUTTON_UNSAVED_SETTINGS) nv_request(&app->nv, NV_SETTINGS, x->settings, now, false);
    if (x->unsaved & (BUTTON_UNSAVED_VARIABLES | BUTTON_SAVE_NOW))
        nv_request(&app->nv, NV_VARIABLES, x->variables, now, (x->unsaved & BUTTON_SAVE_NOW) != 0);
}

static void page_finished(ButtonApp *app, AppPage result) {
    app->page_result = result;
    app->page_loaded = false;
    app->page_failures = 0;
}

static void page_failed(ButtonApp *app) {
    app->page_step = PAGE_ERASE;
    if (++app->page_failures >= PAGE_ATTEMPTS) page_finished(app, APP_PAGE_FAILED);
}

static void image_discarded(ButtonApp *app, bool erased) {
    if (!erased && ++app->page_failures < PAGE_ATTEMPTS) return;
    app->page_failures = 0;
    app->discarding = false;
    app->verdict = APP_IMAGE_REFUSED;
}

static void page_poll(ButtonApp *app) {
    if (!app->flash_busy) return;
    FlashIo result = flash_poll();
    if (result == FLASH_BUSY) return;
    app->flash_busy = false;
    if (app->discarding) image_discarded(app, result == FLASH_DONE);
    else if (result == FLASH_ERROR) page_failed(app);
    else ++app->page_step;
}

static void page_begin(ButtonApp *app) {
    if (app->discarding) {
        app->flash_busy = flash_begin_erase(0);
        if (!app->flash_busy) image_discarded(app, false);
        return;
    }
    if (app->page_step == PAGE_VERIFY) {
        if (flash_page_matches(app->page_index, app->page)) page_finished(app, APP_PAGE_WRITTEN);
        else page_failed(app);
        return;
    }
    unsigned half = app->page_step == PAGE_SECOND_HALF;
    app->flash_busy = app->page_step == PAGE_ERASE
        ? flash_begin_erase(app->page_index)
        : flash_begin_half(app->page_index, half, app->page + half * HALF_WORDS);
    if (!app->flash_busy) page_failed(app);
}

static bool io_running(const ButtonApp *app) {
    return app->nv.awaiting || app->flash_busy;
}

static bool flash_power_ready(const AppPower *p) {
    return nv_power_ready(p->clock_ok, p->store_mv, p->now - p->store_at) && p->store_mv >= STORE_TX_START_MV;
}

static bool service_storage(ButtonApp *app, Board *b, const AppPower *power) {
    if (app->checking) return false;
    bool record_due = nv_due(&app->nv, power->now) && !app->flash_busy;
    bool ready = record_due ? nv_power_ready(power->clock_ok, power->store_mv, power->now - power->store_at)
                            : (app->page_loaded || app->discarding) && app->confirmed && !app->flash_busy && flash_power_ready(power);
    bool permit = ready && app->sample_used != power->store_at && app_port_reserve(b, power->now);
    unsigned writes = app->nv.writes;
    nv_service(&app->nv, power->now, permit && record_due);
    if (permit && !record_due) page_begin(app);
    if (writes != app->nv.writes || (permit && app->flash_busy)) {
        app->sample_used = power->store_at;
        app->io_at = power->now;
    }
    if (!io_running(app)) app_port_release(b);
    return permit;
}

static void follow_check(ButtonApp *app, uint32_t pages) {
    if (app->discarding || io_running(app)) return;
    AppImage verdict = app_port_check_image(pages);
    app->checking = verdict == APP_IMAGE_BUSY;
    if (!pages) return;
    app->discarding = verdict == APP_IMAGE_REFUSED;
    if (verdict == APP_IMAGE_AUTHENTIC) app->verdict = verdict;
}

static void follow_restart(ButtonApp *app, Board *b, const AppPower *power, uint32_t wanted) {
    if (wanted == BUTTON_KEEP_RUNNING) {
        app->restarting = false;
        return;
    }
    if (!app->restarting) app->restart_at = power->now + RESTART_LATEST_US;
    app->restarting = true;
    if (app->visited && !reached(power->now, app->restart_at - FAREWELL_US)) return;
    bool settled = !nv_pending(&app->nv) && !io_running(app) && flash_power_ready(power);
    if (reached(power->now, app->restart_at) || (settled && app_port_reserve(b, power->now)))
        app_port_restart(wanted == BUTTON_RESTART_NEW);
}

static void follow_trial(ButtonApp *app, Board *b, const AppPower *power) {
    if (app->confirmed) return;
    if (reached(power->now, app->trial_until)) app_port_restart(false);
    bool hears = b->frames || b->heard_itself;
    if (!hears || io_running(app) || app->checking || !flash_power_ready(power) || !app_port_reserve(b, power->now)) return;
    app->confirmed = app_port_confirm();
    app_port_release(b);
}

uint32_t button_app_service(ButtonApp *app, Board *b, const AppPower *power, uint32_t next) {
    uint32_t now = power->now;
    Exchange x;
    page_poll(app);
    if (io_running(app) && now - app->io_at >= IO_LATEST_US) app_port_restart(false);
    if (!exchange(app, b, power, &x)) return sooner(now, next, now + HOLD_RETRY_US);
    request_records(app, &x, now);
    follow_check(app, x.pages);
    bool stepped = service_storage(app, b, power);
    follow_restart(app, b, power, x.restart);
    follow_trial(app, b, power);
    next = sooner(now, next, app->lights_at);
    bool storing = app->page_loaded || app->discarding || app->page_result != APP_PAGE_OPEN || nv_pending(&app->nv);
    return io_running(app) || (stepped && storing) ? sooner(now, next, now + NV_POLL_US) : next;
}
