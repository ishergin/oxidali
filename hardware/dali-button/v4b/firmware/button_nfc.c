#include "button_nfc.h"
#include "nfc.h"
#include "store.h"

enum { STEPS_PER_PASS = 4, STEP_US = 100, OFFER_RETRY_US = 1000 };

_Static_assert((unsigned)NFC_SETTINGS_BYTES == (unsigned)BUTTON_SETTINGS_BYTES, "one settings record");

static NfcOutcome block_outcome(ButtonCore *core, const NfcMessage *message) {
    if (button_offer_block(core, message->number, message->bytes, message->length)) return NFC_ANSWER_ACCEPTED;
    return button_update_progress(core) == BUTTON_UPDATE_STORING ? NFC_ANSWER_BUSY : NFC_ANSWER_REFUSED;
}

static NfcOutcome progress_outcome(ButtonCore *core) {
    switch (button_update_progress(core)) {
    case BUTTON_UPDATE_RECEIVING: return NFC_ANSWER_ACCEPTED;
    case BUTTON_UPDATE_STORING: case BUTTON_UPDATE_CHECKING: return NFC_ANSWER_BUSY;
    case BUTTON_UPDATE_READY: return NFC_ANSWER_COMPLETE;
    default: return NFC_ANSWER_REFUSED;
    }
}

static NfcOutcome message_outcome(ButtonCore *core, const NfcMessage *message) {
    switch (message->opcode) {
    case NFC_SEND_BLOCK: return block_outcome(core, message);
    case NFC_INSTALL: return button_install(core) ? NFC_ANSWER_ACCEPTED : NFC_ANSWER_REFUSED;
    case NFC_QUERY: return progress_outcome(core);
    }
    return NFC_ANSWER_REFUSED;
}

static void take_settings(ButtonApp *app, ButtonCore *core, uint32_t now) {
    const uint8_t *settings = nfc_take_settings();
    if (settings) {
        app->settings_storing = button_offer_settings(core, settings, now);
        if (!app->settings_storing) nfc_settings_outcome(false);
    }
    if (!app->settings_storing || (button_unsaved(core) & BUTTON_UNSAVED_SETTINGS) || nv_pending(&app->nv)) return;
    app->settings_storing = false;
    nfc_settings_outcome(true);
}

static void take_offer(ButtonApp *app, ButtonCore *core, uint32_t now) {
    take_settings(app, core, now);
    NfcMessage message;
    if (nfc_take_message(&message)) nfc_message_outcome(message_outcome(core, &message));
}

static uint32_t step_tag(uint32_t now) {
    uint32_t due = nfc_service(now);
    for (unsigned step = 1; step < STEPS_PER_PASS && due - now <= STEP_US && nfc_pending(); ++step) {
        now = app_port_now();
        due = nfc_service(now);
    }
    return due;
}

static uint32_t serve(ButtonApp *app, Board *b, const AppPower *power, uint32_t next) {
    uint32_t now = power->now;
    bool powered = power->clock_ok && store_ready(TX_IDLE, power->store_mv, now - power->store_at);
    if (!powered) {
        if (nfc_pending()) nfc_cancel_low_power(now);
        return nfc_pending() ? sooner(now, next, nfc_service(now)) : next;
    }
    next = sooner(now, next, nfc_watch(now));
    if (!nfc_pending()) return next;
    uint32_t due = step_tag(now);
    if (!nfc_offers() && !app->settings_storing) return sooner(now, next, due);
    if (!app_port_hold_core(b)) return sooner(now, next, now + OFFER_RETRY_US);
    take_offer(app, &b->core, now);
    app_port_release_core();
    return sooner(now, next, now + OFFER_RETRY_US);
}

uint32_t button_nfc_service(ButtonApp *app, Board *b, const AppPower *power, uint32_t next) {
    next = serve(app, b, power, next);
    app->visited = nfc_pending();
    return next;
}
