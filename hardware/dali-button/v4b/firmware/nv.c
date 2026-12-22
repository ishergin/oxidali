#include "nv.h"
#include "store.h"

enum { FORMAT_MARK = 0x44423402, INVALID_MARK = 0, NO_SLOT = 0xff, WORD_BITS = 32 };

typedef struct { uint16_t base; uint8_t slots, stride, words; } Layout;

static const Layout layouts[NV_KINDS] = {
    [NV_VARIABLES] = {0, NV_VARIABLE_SLOTS, NV_VARIABLE_STRIDE, BUTTON_VARIABLE_WORDS},
    [NV_SETTINGS] = {NV_VARIABLE_SLOTS * NV_VARIABLE_STRIDE, NV_SETTING_SLOTS, NV_SETTING_STRIDE, BUTTON_SETTING_WORDS}
};

_Static_assert(BUTTON_VARIABLE_WORDS + 2 <= NV_VARIABLE_STRIDE, "a variables record fits its slot");
_Static_assert(BUTTON_SETTING_WORDS + 2 <= NV_SETTING_STRIDE, "a settings record fits its slot");
_Static_assert(NV_JOURNAL_WORDS + NV_BOOT_WORDS <= NV_BANK_WORDS, "the boot state keeps the end of the bank");

static bool reached(uint32_t now, uint32_t at) {
    return now - at < UINT32_C(0x80000000);
}

static bool newer(uint32_t generation, uint32_t old) {
    return generation != old && generation - old < UINT32_C(0x80000000);
}

static bool equal(const uint32_t *a, const uint32_t *b, unsigned words) {
    for (unsigned i = 0; i < words; ++i)
        if (a[i] != b[i]) return false;
    return true;
}

static void copy(uint32_t *to, const uint32_t *from, unsigned words) {
    for (unsigned i = 0; i < words; ++i) to[i] = from[i];
}

static uint32_t crc_word(uint32_t crc, uint32_t word) {
    crc ^= word;
    for (unsigned bit = 0; bit < WORD_BITS; ++bit) crc = (crc >> 1) ^ ((crc & 1) ? UINT32_C(0xedb88320) : 0);
    return crc;
}

static uint32_t crc(const uint32_t *record, unsigned words) {
    uint32_t sum = crc_word(UINT32_MAX, FORMAT_MARK);
    for (unsigned i = 0; i < words; ++i) sum = crc_word(sum, record[i]);
    return ~sum == INVALID_MARK ? FORMAT_MARK : ~sum;
}

static bool read_record(NvBank bank, const Layout *at, unsigned slot, uint32_t *record) {
    unsigned start = at->base + slot * at->stride;
    if (nv_port_read(bank, start + at->words + 1u) == INVALID_MARK) return false;
    for (unsigned i = 0; i < at->words + 2u; ++i) record[i] = nv_port_read(bank, start + i);
    return record[at->words + 1] == crc(record, at->words + 1u);
}

static void scan_slot(NvJournal *j, const Layout *at, NvBank bank, unsigned slot) {
    uint32_t record[NV_RECORD_MAX];
    if (!read_record(bank, at, slot, record)) return;
    if (j->stored && !newer(record[0], j->generation)) return;
    copy(j->saved, record + 1, at->words);
    j->generation = record[0];
    j->latest = bank == NV_WRITE_BANK ? (uint8_t)slot : NO_SLOT;
    if (bank == NV_WRITE_BANK) j->target = (uint8_t)slot;
    j->stored = true;
}

bool nv_boot(NvStore *n) {
    *n = (NvStore){0};
    n->available = nv_port_init();
    if (!n->available) return false;
    for (unsigned kind = 0; kind < NV_KINDS; ++kind) {
        const Layout *at = &layouts[kind];
        NvJournal *j = &n->journals[kind];
        j->latest = NO_SLOT;
        j->target = at->slots - 1;
        for (unsigned slot = 0; slot < at->slots; ++slot) scan_slot(j, at, NV_WRITE_BANK, slot);
        for (unsigned slot = 0; slot < at->slots; ++slot) scan_slot(j, at, NV_CODE_BANK, slot);
        copy(j->wanted, j->saved, at->words);
    }
    return true;
}

const uint32_t *nv_stored(const NvStore *n, NvKind kind) {
    return n->journals[kind].stored ? n->journals[kind].saved : 0;
}

static bool journal_pending(const NvJournal *j, unsigned words) {
    return j->requested && !j->blocked && !(j->stored && equal(j->saved, j->wanted, words));
}

void nv_request(NvStore *n, NvKind kind, const uint32_t *words, uint32_t now, bool force) {
    NvJournal *j = &n->journals[kind];
    unsigned count = layouts[kind].words;
    if (!n->available || (!force && j->requested && equal(words, j->wanted, count))) return;
    copy(j->wanted, words, count);
    if (force && n->active) n->supersede = n->kind != kind || !equal(words, n->staged + 1, count);
    j->due = force ? now : now + NV_COALESCE_US;
    j->requested = true;
    j->blocked = false;
    j->failures = 0;
}

bool nv_pending(const NvStore *n) {
    if (!n->available) return false;
    bool pending = n->active;
    for (unsigned kind = 0; kind < NV_KINDS; ++kind)
        pending |= journal_pending(&n->journals[kind], layouts[kind].words);
    return pending;
}

static bool journal_due(const NvStore *n, unsigned kind, uint32_t now) {
    const NvJournal *j = &n->journals[kind];
    return journal_pending(j, layouts[kind].words) && reached(now, j->due);
}

bool nv_due(const NvStore *n, uint32_t now) {
    return n->available && (n->active || journal_due(n, NV_VARIABLES, now) || journal_due(n, NV_SETTINGS, now));
}

static uint8_t next_slot(const Layout *at, uint8_t slot) {
    return slot + 1u == at->slots ? 0 : (uint8_t)(slot + 1u);
}

static void start_record(NvStore *n, NvKind kind) {
    const Layout *at = &layouts[kind];
    NvJournal *j = &n->journals[kind];
    j->target = next_slot(at, j->target);
    if (j->target == j->latest) j->target = next_slot(at, j->target);
    n->staged[0] = j->generation + 1;
    copy(n->staged + 1, j->wanted, at->words);
    n->staged[at->words + 1] = crc(n->staged, at->words + 1u);
    n->kind = kind;
    n->step = 0;
    n->active = true;
    n->supersede = false;
}

static unsigned write_index(const NvStore *n) {
    const Layout *at = &layouts[n->kind];
    unsigned word = n->step ? n->step - 1 : at->words + 1u;
    return at->base + n->journals[n->kind].target * at->stride + word;
}

static uint32_t write_value(const NvStore *n) {
    return n->step ? n->staged[n->step - 1] : INVALID_MARK;
}

static void write_failed(NvStore *n, uint32_t now) {
    NvJournal *j = &n->journals[n->kind];
    n->active = false;
    n->awaiting = false;
    ++n->errors;
    j->blocked = ++j->failures >= NV_ATTEMPTS;
    j->due = now + NV_RETRY_US;
}

static void advance(NvStore *n) {
    const Layout *at = &layouts[n->kind];
    NvJournal *j = &n->journals[n->kind];
    if (++n->step <= at->words + 2u) return;
    j->latest = j->target;
    j->generation = n->staged[0];
    copy(j->saved, n->staged + 1, at->words);
    j->stored = true;
    j->failures = 0;
    n->active = false;
    ++n->commits;
}

static bool completed(NvStore *n, uint32_t now) {
    if (!n->awaiting) return true;
    NvIo result = nv_port_poll();
    if (result == NV_IO_BUSY) return false;
    n->awaiting = false;
    if (result == NV_IO_ERROR || nv_port_read(NV_WRITE_BANK, write_index(n)) != write_value(n)) {
        write_failed(n, now);
        return false;
    }
    advance(n);
    return true;
}

static bool record_ready(NvStore *n, uint32_t now) {
    if (n->supersede) {
        n->active = false;
        n->supersede = false;
    }
    for (unsigned kind = 0; kind < NV_KINDS && !n->active; ++kind)
        if (journal_due(n, kind, now)) start_record(n, (NvKind)kind);
    return n->active;
}

void nv_service(NvStore *n, uint32_t now, bool permitted) {
    if (!n->available || !completed(n, now) || !permitted || !record_ready(n, now)) return;
    unsigned index = write_index(n);
    uint32_t value = write_value(n);
    if (nv_port_read(NV_WRITE_BANK, index) == value) {
        advance(n);
    } else if (nv_port_begin(index, value)) {
        ++n->writes;
        n->awaiting = true;
    } else {
        write_failed(n, now);
    }
}

bool nv_power_ready(bool clock_ok, uint16_t mv, uint32_t age) {
    return clock_ok && mv >= NV_START_MV && mv < STORE_TX_OV_START_MV && age < NV_SAMPLE_MAX_US;
}
