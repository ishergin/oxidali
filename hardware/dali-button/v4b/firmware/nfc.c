#include "nfc.h"
#include "nfc_port.h"

#ifndef NFC_PROVISION
#define NFC_PROVISION 1
#endif

enum {
    RESET_US = 2000, BOOT_US = 2000, POLL_US = 40, TRANSFER_US = 20000, BYTE_US = 500, SESSION_US = 250000,
    RELEASE_US = 25000, EEPROM_US = 6000, IDLE_US = 1000000, RETRY_US = 5000, WAIT_US = 4000,
    ANSWER_US = 1000000, MAIL_IDLE_US = 10000000,
    BOOT_LOOK_US = 1000000, QUIET_US = 150000, BURST_US = 2000000, REST_US = 500000, REST_MAX_US = 8000000,
    LOOK_ATTEMPTS = 3,
    DYNAMIC_AREA = 0x2000, EH_CTRL_DYN = 0x2002, RF_MNGT_DYN = 0x2003, I2C_SSO_DYN = 0x2004, MB_CTRL_DYN = 0x2006,
    MAILBOX = 0x2008, PASSWORD_AREA = NFC_SYSTEM_AREA | 0x0900,
    FIELD_ON = 4, VCC_ON = 8, RF_SLEEP = 2, SESSION_OPEN = 1, MB_EN = 1, RF_PUT_MSG = 4,
    GPO1 = 0, ENDA1 = 5, RFA2SS = 6, ENDA2 = 7, ENDA3 = 9, FTM = 0x0d, LOCK_CFG = 0x0f, STATIC_BYTES = 16,
    GPO_EN = 1, RF_PUT_MSG_EN = 0x20, RF_WRITE_EN = 0x80, WRITE_WITH_PASSWORD_1 = 0x05, MB_MODE = 1, LCK_CFG = 1,
    AREA_1_END = 0x0f, LAST_AREA_END = 0xff, PRESENT_CODE = 9, PRESENT_BYTES = 2 * NFC_PASSWORD_BYTES + 1,
    CC_BYTES = 4, TLV_OFFSET = 4, LENGTH_OFFSET = 5, RECORD_OFFSET = 6,
    CC_MAGIC = 0xe1, CC_RW_V1 = 0x40, CC_RO_V1 = 0x43, CC_MLEN = 0x3f, CC_LEGACY_MLEN = 0x40,
    TLV_NDEF = 3, TLV_END = 0xfe, NDEF_TEXT = 0x54, NDEF_SHORT_WELL_KNOWN = 0xd1,
    TEXT_PREFIX = 7, TEXT_CAPACITY = 55, RECORD_CAPACITY = TEXT_PREFIX + TEXT_CAPACITY + 1,
    EEPROM_ROW = 16, EEPROM_CHUNK = 8, UID_HEX_DIGITS = 8, HEX_MASK = 15,
    SETTINGS_AREA = 0x0200, REQUEST_AREA = 0x0300, STATUS_AREA = 0x0310,
    FORMAT_VERSION = 1, HEAD_BYTES = 8, GENERATION = 6, CRC_BYTES = 2, CRC_INIT = 0xffff, CRC_POLYNOMIAL = 0xa001,
    SETTINGS_KIND = 'S', REQUEST_KIND = 'U', STATUS_KIND = 'R',
    SETTINGS_RECORD = HEAD_BYTES + NFC_SETTINGS_BYTES + CRC_BYTES, KEY_BYTES = 4, GENERATION_BYTES = 2,
    STATUS_BYTES = 16, STATUS_BODY = STATUS_BYTES - HEAD_BYTES - CRC_BYTES,
    STATUS_REQUEST = 10, STATUS_SETTINGS = 12, STATUS_UPDATE = 13, AREA_PROTECTED = 0x80,
    ROWS_BYTES = STATUS_AREA - REQUEST_AREA + STATUS_BYTES,
    MESSAGE_HEAD = 4, FIRST_BLOCK_BYTES = 61, BLOCK_BYTES = 145, MESSAGE_CAPACITY = MESSAGE_HEAD + BLOCK_BYTES,
    REPLY_FLAG = 0x80, REPLY_BYTES = 5
};

_Static_assert(MESSAGE_CAPACITY <= SETTINGS_RECORD, "one buffer holds a message and a settings record");

typedef enum { TEXT, PROTECT, LOOK } NfcTask;
typedef enum { UNANSWERED, ACCEPTED, REFUSED, UNPROTECTED } NfcVerdict;

typedef enum {
    OFF, START, HOLD_RESET, CHECK_FIELD, READ_RF, SLEEP_RF, VERIFY_SLEEP, READ_HEADER, READ_RECORD,
    WRITE_EMPTY, WRITE_CC_BODY, WRITE_CC_MAGIC, WRITE_RECORD, VERIFY_RECORD, WRITE_LENGTH,
    CHECK_LENGTH, RESET_POINTER, RELEASE_RF,
    PRESENT_PASSWORD, CHECK_SESSION, WRITE_STATIC, READ_STATIC,
    READ_ROWS, READ_SETTINGS, SETTINGS_OFFERED, WRITE_STATUS, SETTLE,
    OPEN_MAILBOX, MAIL_IDLE, READ_MAIL, READ_MESSAGE, DROP_MESSAGE, MAIL_OFFERED, WRITE_REPLY, POLL_REPLY
} NfcPhase;

typedef struct {
    NfcPhase phase;
    NfcTask task;
    NfcResult result, outcome;
    NfcOutcome answer;
    bool publishing, active, restore_rf, programming;
    bool booting, burst, found, guarded, status_known, stale, settings_taken, message_taken, answered;
    bool open_mailbox, mailbox_lost;
    uint8_t length, stored_length, rf, offset, single, looks, opcode;
    uint8_t offered[KEY_BYTES], status[STATUS_BYTES];
    uint16_t message_length;
    uint32_t due, transfer_end, session_end;
    uint32_t look_due, burst_end, rest, rest_end, mail_end, number;
    const uint8_t *password;
    NfcIo io;
    char text[TEXT_CAPACITY + 1];
    uint8_t header[RECORD_OFFSET];
    union {
        struct { uint8_t data[RECORD_CAPACITY], record[RECORD_CAPACITY]; };
        uint8_t bytes[SETTINGS_RECORD];
    };
} NfcTag;

typedef struct { uint8_t address, value; } NfcRegister;

#ifndef NFC_STORAGE
#define NFC_STORAGE static
#endif

NFC_STORAGE NfcTag tag;
static const uint8_t capability[] = { CC_MAGIC, CC_RW_V1, CC_MLEN, 0 };
static const uint8_t empty_tlv[] = { TLV_NDEF, 0, TLV_END };
static const NfcRegister guard[] = {
    { ENDA1, AREA_1_END }, { RFA2SS, WRITE_WITH_PASSWORD_1 },
    { GPO1, GPO_EN | RF_PUT_MSG_EN | RF_WRITE_EN }, { FTM, MB_MODE }, { LOCK_CFG, LCK_CFG }
};
enum { GUARDS = sizeof guard / sizeof *guard };

static bool elapsed(uint32_t now, uint32_t target) {
    return now - target <= INT32_MAX;
}

static bool bytes_equal(const uint8_t *left, const uint8_t *right, uint8_t count) {
    for (uint8_t i = 0; i < count; ++i)
        if (left[i] != right[i]) return false;
    return true;
}

static bool ahead(uint32_t now, uint32_t target, uint32_t horizon) {
    return target - now - 1 < horizon;
}

static void copy_bytes(uint8_t *to, const uint8_t *from, uint8_t count) {
    for (uint8_t i = 0; i < count; ++i) to[i] = from[i];
}

static uint16_t crc16(const uint8_t *data, uint8_t count) {
    uint16_t crc = CRC_INIT;
    for (uint8_t i = 0; i < count; ++i) {
        crc ^= data[i];
        for (unsigned bit = 0; bit < 8; ++bit) crc = (uint16_t)(crc & 1 ? crc >> 1 ^ CRC_POLYNOMIAL : crc >> 1);
    }
    return crc;
}

static void write_head(uint8_t *record, uint8_t kind, uint8_t length) {
    const uint8_t head[GENERATION] = { 'D', 'B', '4', kind, FORMAT_VERSION, length };
    copy_bytes(record, head, GENERATION);
}

static bool valid(const uint8_t *record, uint8_t kind, uint8_t length) {
    uint8_t head[GENERATION], body = (uint8_t)(HEAD_BYTES + length);
    write_head(head, kind, length);
    return bytes_equal(record, head, GENERATION)
        && crc16(record, body) == (uint16_t)(record[body] << 8 | record[body + 1]);
}

static void shut(void) {
    nfc_bus_power(false);
    tag.active = false;
    tag.restore_rf = false;
    tag.programming = false;
    tag.phase = OFF;
}

static void power_off(NfcResult result) {
    shut();
    tag.result = result;
}

void nfc_init(void) {
    nfc_bus_init();
    tag = (NfcTag){0};
    power_off(NFC_IDLE);
    tag.looks = LOOK_ATTEMPTS;
    tag.booting = true;
}

bool nfc_pending(void) {
    return tag.phase != OFF;
}

NfcResult nfc_result(void) {
    return tag.result;
}

const char *nfc_text(void) {
    return tag.result == NFC_OK ? tag.text : "";
}

bool nfc_protected(void) {
    return tag.guarded;
}

static void prepare(bool publishing) {
    tag.result = NFC_BUSY;
    tag.task = TEXT;
    tag.publishing = publishing;
    tag.phase = START;
    tag.offset = 0;
}

bool nfc_request_read(void) {
    if (nfc_pending()) return false;
    tag.text[0] = 0;
    prepare(false);
    return true;
}

static bool text_char(uint8_t ch) {
    return ch >= 0x20 && ch <= 0x7e;
}

static void encode_text(const char *text, uint8_t length) {
    tag.length = (uint8_t)(TEXT_PREFIX + length);
    tag.record[0] = NDEF_SHORT_WELL_KNOWN;
    tag.record[1] = 1;
    tag.record[2] = (uint8_t)(length + 3);
    tag.record[3] = NDEF_TEXT;
    tag.record[4] = 2;
    tag.record[5] = 'e';
    tag.record[6] = 'n';
    for (uint8_t i = 0; i < length; ++i) {
        tag.record[TEXT_PREFIX + i] = (uint8_t)text[i];
        tag.text[i] = text[i];
    }
    tag.text[length] = 0;
    tag.record[tag.length] = TLV_END;
}

bool nfc_request_text(const char *text) {
    if (nfc_pending() || !text) return false;
    uint8_t count = 0;
    for (; count < TEXT_CAPACITY && text[count]; ++count)
        if (!text_char((uint8_t)text[count])) return false;
    if (count == 0 || text[count]) return false;
    encode_text(text, count);
    prepare(true);
    return true;
}

bool nfc_request_device_info(uint32_t uid0, uint32_t uid1, uint32_t uid2) {
    static const char hex[] = "0123456789ABCDEF";
    const uint32_t uid[] = {uid0, uid1, uid2};
    char text[TEXT_CAPACITY + 1] = "OXIDALI DB4B UID=";
    unsigned index = sizeof("OXIDALI DB4B UID=") - 1;
    for (unsigned word = 0; word < sizeof uid / sizeof *uid; ++word)
        for (unsigned i = UID_HEX_DIGITS; i > 0; --i)
            text[index++] = hex[(uid[word] >> ((i - 1) * 4)) & HEX_MASK];
    return nfc_request_text(text);
}

static void finish(NfcResult result, uint32_t now) {
    if (!tag.restore_rf) {
        power_off(result);
        return;
    }
    tag.outcome = result;
    tag.phase = tag.phase == PRESENT_PASSWORD ? RESET_POINTER : RELEASE_RF;
    tag.session_end = now + RELEASE_US;
}

static bool leaving(void) {
    return tag.phase == RELEASE_RF || tag.phase == RESET_POINTER || tag.phase == SETTLE;
}

static void end_look(uint32_t now) {
    if (tag.programming) {
        tag.phase = SETTLE;
        tag.due = now + EEPROM_US;
    } else {
        shut();
    }
}

static void rest(uint32_t now) {
    tag.rest = tag.rest ? tag.rest * 2 : REST_US;
    if (tag.rest > REST_MAX_US) tag.rest = REST_MAX_US;
    tag.rest_end = now + tag.rest;
}

static void look_done(uint32_t now) {
    tag.looks = 0;
    tag.mailbox_lost = false;
    if (tag.found) tag.rest = 0;
    else rest(now);
    end_look(now);
}

static void look_failed(uint32_t now) {
    tag.mailbox_lost |= tag.open_mailbox;
    rest(now);
    tag.look_due = tag.rest_end;
    end_look(now);
}

void nfc_cancel_low_power(uint32_t now_us) {
    if (tag.phase == OFF || leaving()) return;
    if (tag.active) nfc_bus_cancel();
    tag.active = false;
    if (tag.task == LOOK) {
        look_failed(now_us);
        return;
    }
    finish(NFC_POWER_LOW, now_us);
    tag.due = now_us + EEPROM_US;
}

static void note_arrival(uint32_t now) {
    if (!tag.burst) tag.burst_end = now + BURST_US;
    tag.burst = true;
    tag.looks = LOOK_ATTEMPTS;
    tag.look_due = now + QUIET_US;
    if (elapsed(tag.look_due, tag.burst_end)) tag.look_due = tag.burst_end;
    if (tag.rest && ahead(tag.look_due, tag.rest_end, REST_MAX_US)) tag.look_due = tag.rest_end;
}

static void begin_look(void) {
    --tag.looks;
    tag.burst = false;
    tag.found = false;
    tag.open_mailbox = false;
    tag.task = LOOK;
    tag.phase = START;
}

uint32_t nfc_watch(uint32_t now_us) {
    if (tag.phase != OFF) return now_us + IDLE_US;
    if (tag.booting) tag.look_due = now_us + BOOT_LOOK_US;
    tag.booting = false;
    if (nfc_bus_event()) note_arrival(now_us);
    if (!tag.looks) return now_us + IDLE_US;
    if (ahead(now_us, tag.look_due, REST_MAX_US)) return tag.look_due;
    begin_look();
    return now_us;
}

static bool erased(uint8_t byte) {
    return byte == 0 || byte == UINT8_MAX;
}

static bool empty_header(void) {
    if (!erased(tag.header[0])) return false;
    for (uint8_t i = 1; i < CC_BYTES; ++i)
        if (!erased(tag.header[i]) && tag.header[i] != capability[i]) return false;
    return erased(tag.header[LENGTH_OFFSET])
        && (erased(tag.header[TLV_OFFSET]) || tag.header[TLV_OFFSET] == TLV_NDEF);
}

static bool readable_cc(void) {
    return tag.header[0] == CC_MAGIC
        && (tag.header[1] == CC_RW_V1 || tag.header[1] == CC_RO_V1)
        && (tag.header[2] == CC_MLEN || tag.header[2] == CC_LEGACY_MLEN)
        && tag.header[TLV_OFFSET] == TLV_NDEF;
}

static void header_read(uint32_t now) {
    if (empty_header()) {
        if (tag.publishing) tag.phase = WRITE_EMPTY;
        else finish(NFC_EMPTY, now);
    } else if (!readable_cc()) {
        finish(NFC_FORMAT, now);
    } else if (tag.header[LENGTH_OFFSET] == 0) {
        if (tag.publishing && bytes_equal(tag.header, capability, CC_BYTES))
            tag.phase = WRITE_RECORD;
        else finish(tag.publishing ? NFC_OCCUPIED : NFC_EMPTY, now);
    } else {
        tag.stored_length = tag.header[LENGTH_OFFSET];
        if (tag.stored_length >= RECORD_CAPACITY) finish(NFC_FORMAT, now);
        else tag.phase = READ_RECORD;
    }
}

static bool decode_text(void) {
    const uint8_t *r = tag.data;
    uint8_t length = tag.stored_length;
    if (length <= TEXT_PREFIX || r[0] != NDEF_SHORT_WELL_KNOWN || r[1] != 1
        || r[2] != length - 4 || r[3] != NDEF_TEXT || r[4] != 2
        || r[5] != 'e' || r[6] != 'n' || r[length] != TLV_END) return false;
    for (uint8_t i = TEXT_PREFIX; i < length; ++i)
        if (!text_char(r[i])) return false;
    for (uint8_t i = TEXT_PREFIX; i < length; ++i) tag.text[i - TEXT_PREFIX] = (char)r[i];
    tag.text[length - TEXT_PREFIX] = 0;
    return true;
}

static void record_read(uint32_t now) {
    if (tag.publishing) {
        bool identical = tag.length == tag.stored_length
            && bytes_equal(tag.data, tag.record, (uint8_t)(tag.length + 1));
        finish(identical ? NFC_OK : NFC_OCCUPIED, now);
    } else {
        finish(decode_text() ? NFC_OK : NFC_FORMAT, now);
    }
}

static NfcIo io_read(uint16_t address, uint8_t *data, uint8_t count) {
    return (NfcIo){address, count, true, data};
}

static NfcIo io_write(uint16_t address, uint8_t *data, uint8_t count) {
    return (NfcIo){address, count, false, data};
}

static uint8_t chunk(void) {
    uint8_t remaining = (uint8_t)(tag.length + 1 - tag.offset);
    uint8_t row_remaining = EEPROM_ROW - (RECORD_OFFSET + tag.offset) % EEPROM_ROW;
    if (row_remaining < remaining) remaining = row_remaining;
    return remaining < EEPROM_CHUNK ? remaining : EEPROM_CHUNK;
}

static NfcIo write_literal(uint16_t address, const uint8_t *data, uint8_t count) {
    for (uint8_t i = 0; i < count; ++i) tag.data[i] = data[i];
    return io_write(address, tag.data, count);
}

static uint8_t first_gap(void) {
    uint8_t index = 0;
    while (index < GUARDS && tag.bytes[guard[index].address] == guard[index].value) ++index;
    return index;
}

static bool layout_known(void) {
    return tag.bytes[ENDA2] == LAST_AREA_END && tag.bytes[ENDA3] == LAST_AREA_END
        && (tag.bytes[ENDA1] == LAST_AREA_END || tag.bytes[ENDA1] == AREA_1_END);
}

static void static_read(void) {
    tag.guarded = layout_known() && first_gap() == GUARDS;
}

static NfcIo read_static(void) {
    return io_read(NFC_SYSTEM_AREA, tag.bytes, STATIC_BYTES);
}

#if NFC_PROVISION
bool nfc_request_protection(const uint8_t password[NFC_PASSWORD_BYTES]) {
    if (nfc_pending() || !password) return false;
    prepare(false);
    tag.task = PROTECT;
    tag.password = password;
    return true;
}

static NfcIo present_password(void) {
    copy_bytes(tag.bytes, tag.password, NFC_PASSWORD_BYTES);
    tag.bytes[NFC_PASSWORD_BYTES] = PRESENT_CODE;
    copy_bytes(tag.bytes + NFC_PASSWORD_BYTES + 1, tag.password, NFC_PASSWORD_BYTES);
    return io_write(PASSWORD_AREA, tag.bytes, PRESENT_BYTES);
}

static NfcIo protect_io(void) {
    switch (tag.phase) {
    case PRESENT_PASSWORD: return present_password();
    case CHECK_SESSION: return io_read(I2C_SSO_DYN, &tag.single, 1);
    case READ_STATIC: return read_static();
    case WRITE_STATIC:
        tag.single = guard[tag.offset].value;
        return io_write(NFC_SYSTEM_AREA | guard[tag.offset].address, &tag.single, 1);
    default: return (NfcIo){0};
    }
}

static void protect_next(uint32_t now) {
    uint8_t gap = first_gap();
    static_read();
    if (!layout_known()) finish(NFC_OCCUPIED, now);
    else if (gap == GUARDS) finish(NFC_OK, now);
    else if (tag.offset != GUARDS && gap <= tag.offset) finish(NFC_IO_ERROR, now);
    else {
        tag.offset = gap;
        tag.phase = WRITE_STATIC;
    }
}

static void protect_complete(uint32_t now) {
    switch (tag.phase) {
    case PRESENT_PASSWORD: tag.phase = CHECK_SESSION; break;
    case CHECK_SESSION:
        tag.offset = GUARDS;
        if (tag.single & SESSION_OPEN) tag.phase = READ_STATIC;
        else finish(NFC_LOCKED, now);
        break;
    case WRITE_STATIC: tag.phase = READ_STATIC; break;
    case READ_STATIC: protect_next(now); break;
    default: break;
    }
}
#else
static NfcIo protect_io(void) {
    return (NfcIo){0};
}

static void protect_complete(uint32_t now) {
    (void)now;
}
#endif

static void seal_status(void) {
    tag.status[STATUS_UPDATE] &= (uint8_t)~AREA_PROTECTED;
    if (tag.guarded) tag.status[STATUS_UPDATE] |= AREA_PROTECTED;
    write_head(tag.status, STATUS_KIND, STATUS_BODY);
    uint16_t crc = crc16(tag.status, STATUS_BYTES - CRC_BYTES);
    tag.status[STATUS_BYTES - 2] = (uint8_t)(crc >> 8);
    tag.status[STATUS_BYTES - 1] = (uint8_t)crc;
}

static uint8_t update_verdict(void) {
    return tag.status[STATUS_UPDATE] & (uint8_t)~AREA_PROTECTED;
}

static void judge_request(void) {
    const uint8_t *generation = tag.bytes + GENERATION;
    if (!valid(tag.bytes, REQUEST_KIND, 0)) return;
    bool seen = update_verdict() && bytes_equal(generation, tag.status + STATUS_REQUEST, GENERATION_BYTES);
    if (!seen) {
        copy_bytes(tag.status + STATUS_REQUEST, generation, GENERATION_BYTES);
        tag.status[STATUS_UPDATE] = tag.guarded ? ACCEPTED : UNPROTECTED;
        tag.found = true;
    }
    tag.open_mailbox = tag.guarded && (!seen || tag.mailbox_lost);
}

static void rows_read(void) {
    const uint8_t *stored = tag.bytes + STATUS_AREA - REQUEST_AREA;
    if (!tag.status_known && valid(stored, STATUS_KIND, STATUS_BODY)) copy_bytes(tag.status, stored, STATUS_BYTES);
    tag.status_known = true;
    judge_request();
    seal_status();
    tag.stale = !bytes_equal(stored, tag.status, STATUS_BYTES);
    tag.phase = READ_SETTINGS;
}

static void record_settings(NfcVerdict verdict) {
    copy_bytes(tag.status + GENERATION, tag.offered, KEY_BYTES);
    tag.status[STATUS_SETTINGS] = verdict;
    seal_status();
    tag.stale = true;
}

static void open_or_leave(uint32_t now) {
    if (tag.open_mailbox) tag.phase = OPEN_MAILBOX;
    else look_done(now);
}

static void conclude_look(uint32_t now) {
    bool news = tag.status[STATUS_SETTINGS] || update_verdict();
    tag.session_end = now + SESSION_US;
    if (tag.stale && news) tag.phase = WRITE_STATUS;
    else open_or_leave(now);
}

static void offer(NfcPhase phase, uint32_t now) {
    tag.settings_taken = false;
    tag.message_taken = false;
    tag.answered = false;
    tag.phase = phase;
    tag.session_end = now + ANSWER_US;
}

static bool new_settings(void) {
    if (!valid(tag.bytes, SETTINGS_KIND, NFC_SETTINGS_BYTES)) return false;
    copy_bytes(tag.offered, tag.bytes + GENERATION, GENERATION_BYTES);
    copy_bytes(tag.offered + GENERATION_BYTES, tag.bytes + SETTINGS_RECORD - CRC_BYTES, CRC_BYTES);
    return !tag.status[STATUS_SETTINGS] || !bytes_equal(tag.offered, tag.status + GENERATION, KEY_BYTES);
}

static void settings_read(uint32_t now) {
    bool fresh = new_settings();
    tag.found |= fresh;
    if (fresh && tag.guarded) {
        offer(SETTINGS_OFFERED, now);
        return;
    }
    if (fresh) record_settings(UNPROTECTED);
    conclude_look(now);
}

static bool settings_waits(void) {
    return tag.phase == SETTINGS_OFFERED && !tag.settings_taken && !tag.answered;
}

static bool message_waits(void) {
    return tag.phase == MAIL_OFFERED && !tag.message_taken;
}

bool nfc_offers(void) {
    return settings_waits() || message_waits();
}

const uint8_t *nfc_take_settings(void) {
    if (!settings_waits()) return 0;
    tag.settings_taken = true;
    return tag.bytes + HEAD_BYTES;
}

void nfc_settings_outcome(bool accepted) {
    if (!tag.settings_taken) return;
    tag.settings_taken = false;
    record_settings(accepted ? ACCEPTED : REFUSED);
    tag.answered = tag.phase == SETTINGS_OFFERED;
}

static void mail_idle(void) {
    tag.phase = MAIL_IDLE;
    tag.session_end = tag.mail_end;
}

static void mail_read(uint32_t now) {
    uint8_t control = tag.bytes[0];
    tag.message_length = (uint16_t)(tag.bytes[1] + 1);
    if (!(control & MB_EN)) {
        look_done(now);
        note_arrival(now);
    } else if (!(control & RF_PUT_MSG)) {
        mail_idle();
    } else {
        tag.phase = tag.message_length > MESSAGE_CAPACITY ? DROP_MESSAGE : READ_MESSAGE;
    }
}

static bool well_formed(void) {
    uint8_t block = tag.number ? BLOCK_BYTES : FIRST_BLOCK_BYTES;
    if (tag.opcode == NFC_SEND_BLOCK) return tag.message_length == MESSAGE_HEAD + block;
    return (tag.opcode == NFC_INSTALL || tag.opcode == NFC_QUERY) && tag.message_length == 1;
}

static void reply(NfcOutcome outcome) {
    tag.answer = outcome;
    tag.phase = WRITE_REPLY;
}

static void message_read(uint32_t now) {
    const uint8_t *m = tag.bytes;
    tag.opcode = m[0];
    tag.number = tag.message_length < MESSAGE_HEAD ? 0 : (uint32_t)m[1] << 16 | (uint32_t)m[2] << 8 | m[3];
    if (well_formed()) offer(MAIL_OFFERED, now);
    else reply(NFC_ANSWER_REFUSED);
}

static void message_dropped(void) {
    tag.opcode = 0;
    tag.number = 0;
    reply(NFC_ANSWER_REFUSED);
}

static void replied(uint32_t now) {
    tag.looks = LOOK_ATTEMPTS;
    tag.rest = 0;
    tag.mail_end = now + MAIL_IDLE_US;
    mail_idle();
}

bool nfc_take_message(NfcMessage *out) {
    if (!message_waits()) return false;
    tag.message_taken = true;
    out->opcode = (NfcOpcode)tag.opcode;
    out->number = tag.number;
    out->length = tag.opcode == NFC_SEND_BLOCK ? (uint8_t)(tag.message_length - MESSAGE_HEAD) : 0;
    out->bytes = tag.bytes + MESSAGE_HEAD;
    return true;
}

void nfc_message_outcome(NfcOutcome outcome) {
    if (tag.phase != MAIL_OFFERED || !tag.message_taken || tag.answered) return;
    tag.answer = outcome;
    tag.answered = true;
}

static NfcIo write_reply(void) {
    tag.bytes[0] = tag.opcode | REPLY_FLAG;
    tag.bytes[1] = (uint8_t)tag.answer;
    tag.bytes[2] = (uint8_t)(tag.number >> 16);
    tag.bytes[3] = (uint8_t)(tag.number >> 8);
    tag.bytes[4] = (uint8_t)tag.number;
    return io_write(MAILBOX, tag.bytes, REPLY_BYTES);
}

static NfcIo record_io(void) {
    switch (tag.phase) {
    case READ_STATIC: return read_static();
    case READ_ROWS: return io_read(REQUEST_AREA, tag.bytes, ROWS_BYTES);
    case READ_SETTINGS: return io_read(SETTINGS_AREA, tag.bytes, SETTINGS_RECORD);
    case WRITE_STATUS: return io_write(STATUS_AREA, tag.status, STATUS_BYTES);
    default: return (NfcIo){0};
    }
}

static NfcIo mail_io(void) {
    switch (tag.phase) {
    case OPEN_MAILBOX:
        tag.single = MB_EN;
        return io_write(MB_CTRL_DYN, &tag.single, 1);
    case READ_MAIL: return io_read(MB_CTRL_DYN, tag.bytes, 2);
    case READ_MESSAGE: return io_read(MAILBOX, tag.bytes, (uint8_t)tag.message_length);
    case DROP_MESSAGE: return io_read((uint16_t)(MAILBOX + tag.message_length - 1), &tag.single, 1);
    case WRITE_REPLY: return write_reply();
    case POLL_REPLY: return io_write(MAILBOX, tag.bytes, 0);
    default: return (NfcIo){0};
    }
}

static void record_complete(uint32_t now) {
    switch (tag.phase) {
    case READ_STATIC:
        static_read();
        tag.phase = READ_ROWS;
        break;
    case READ_ROWS: rows_read(); break;
    case READ_SETTINGS: settings_read(now); break;
    case WRITE_STATUS:
        tag.stale = false;
        open_or_leave(now);
        break;
    default: break;
    }
}

static void mail_complete(uint32_t now) {
    switch (tag.phase) {
    case OPEN_MAILBOX:
        tag.mail_end = now + MAIL_IDLE_US;
        mail_idle();
        break;
    case READ_MAIL: mail_read(now); break;
    case READ_MESSAGE: message_read(now); break;
    case DROP_MESSAGE: message_dropped(); break;
    case WRITE_REPLY: tag.phase = POLL_REPLY; break;
    case POLL_REPLY: replied(now); break;
    default: break;
    }
}

static NfcIo text_io(void) {
    switch (tag.phase) {
    case CHECK_FIELD: return io_read(EH_CTRL_DYN, &tag.single, 1);
    case READ_RF: case VERIFY_SLEEP: case RESET_POINTER: return io_read(RF_MNGT_DYN, &tag.single, 1);
    case SLEEP_RF:
        tag.single = (uint8_t)(tag.rf | RF_SLEEP);
        return io_write(RF_MNGT_DYN, &tag.single, 1);
    case READ_HEADER: return io_read(0, tag.header, sizeof tag.header);
    case READ_RECORD: return io_read(RECORD_OFFSET, tag.data, (uint8_t)(tag.stored_length + 1));
    case WRITE_EMPTY: return write_literal(TLV_OFFSET, empty_tlv, sizeof empty_tlv);
    case WRITE_CC_BODY: return write_literal(1, capability + 1, CC_BYTES - 1);
    case WRITE_CC_MAGIC: return write_literal(0, capability, 1);
    case WRITE_RECORD: return io_write(RECORD_OFFSET + tag.offset, tag.record + tag.offset, chunk());
    case VERIFY_RECORD: return io_read(RECORD_OFFSET, tag.data, (uint8_t)(tag.length + 1));
    case WRITE_LENGTH: return io_write(LENGTH_OFFSET, &tag.length, 1);
    case CHECK_LENGTH: return io_read(0, tag.header, sizeof tag.header);
    case RELEASE_RF: return io_write(RF_MNGT_DYN, &tag.rf, 1);
    default: return (NfcIo){0};
    }
}

static void write_record_done(void) {
    tag.offset = (uint8_t)(tag.offset + tag.io.count);
    if (tag.offset == tag.length + 1) tag.phase = VERIFY_RECORD;
}

static void field_checked(uint32_t now) {
    if (tag.single & FIELD_ON) finish(NFC_RF_ACTIVE, now);
    else if (!(tag.single & VCC_ON)) finish(NFC_IO_ERROR, now);
    else tag.phase = READ_RF;
}

static void rf_read(uint32_t now) {
    tag.rf = tag.single;
    if (tag.rf & 7) finish(NFC_RF_ACTIVE, now);
    else {
        tag.restore_rf = true;
        tag.phase = SLEEP_RF;
    }
}

static void radio_complete(uint32_t now) {
    switch (tag.phase) {
    case CHECK_FIELD: field_checked(now); break;
    case READ_RF: rf_read(now); break;
    case SLEEP_RF: tag.phase = VERIFY_SLEEP; break;
    case VERIFY_SLEEP:
        if (tag.single & RF_SLEEP) tag.phase = tag.task == PROTECT ? PRESENT_PASSWORD : READ_HEADER;
        else finish(NFC_IO_ERROR, now);
        break;
    case RESET_POINTER: tag.phase = RELEASE_RF; break;
    case RELEASE_RF: power_off(tag.outcome); break;
    default: break;
    }
}

static void record_verified(uint32_t now) {
    if (bytes_equal(tag.data, tag.record, (uint8_t)(tag.length + 1))) tag.phase = WRITE_LENGTH;
    else finish(NFC_IO_ERROR, now);
}

static void text_complete(uint32_t now) {
    switch (tag.phase) {
    case READ_HEADER: header_read(now); break;
    case READ_RECORD: record_read(now); break;
    case WRITE_EMPTY: tag.phase = WRITE_CC_BODY; break;
    case WRITE_CC_BODY: tag.phase = WRITE_CC_MAGIC; break;
    case WRITE_CC_MAGIC: tag.phase = WRITE_RECORD; break;
    case WRITE_RECORD: write_record_done(); break;
    case VERIFY_RECORD: record_verified(now); break;
    case WRITE_LENGTH: tag.phase = CHECK_LENGTH; break;
    case CHECK_LENGTH:
        finish(readable_cc() && tag.header[LENGTH_OFFSET] == tag.length ? NFC_OK : NFC_IO_ERROR, now);
        break;
    default: break;
    }
}

static bool protecting(void) {
    return tag.phase >= PRESENT_PASSWORD && tag.phase <= READ_STATIC;
}

static bool mailing(void) {
    return tag.phase >= OPEN_MAILBOX;
}

static bool arbitrating(void) {
    return tag.phase <= VERIFY_SLEEP || tag.phase == RESET_POINTER || tag.phase == RELEASE_RF;
}

static NfcIo next_io(void) {
    if (tag.task == LOOK) return mailing() ? mail_io() : record_io();
    return protecting() ? protect_io() : text_io();
}

static void phase_complete(uint32_t now) {
    if (tag.task == LOOK && mailing()) mail_complete(now);
    else if (tag.task == LOOK) record_complete(now);
    else if (protecting()) protect_complete(now);
    else if (arbitrating()) radio_complete(now);
    else text_complete(now);
}

static uint32_t start_session(uint32_t now) {
    nfc_bus_power(false);
    tag.phase = HOLD_RESET;
    tag.due = now + RESET_US;
    return tag.due;
}

static uint32_t boot_tag(uint32_t now) {
    nfc_bus_power(true);
    if (tag.task == LOOK) (void)nfc_bus_event();
    tag.phase = tag.task == LOOK ? READ_STATIC : CHECK_FIELD;
    tag.session_end = now + SESSION_US;
    tag.due = now + BOOT_US;
    return tag.due;
}

static bool programs_eeprom(const NfcIo *io) {
    return !io->read && (io->address < DYNAMIC_AREA || io->address >= NFC_SYSTEM_AREA);
}

static uint32_t retry_delay(void) {
    if (tag.programming) return EEPROM_US;
    return tag.phase == POLL_REPLY ? POLL_US : RETRY_US;
}

static void fail_transfer(uint32_t now) {
    nfc_bus_cancel();
    tag.active = false;
    if (tag.task == LOOK && elapsed(now, tag.session_end)) {
        look_failed(now);
        return;
    }
    tag.due = now + (tag.task == LOOK || tag.programming ? retry_delay() : POLL_US);
    if (tag.task == LOOK) return;
    if (leaving()) power_off(NFC_IO_ERROR);
    else finish(NFC_IO_ERROR, now);
}

static void start_transfer(uint32_t now) {
    tag.programming = false;
    tag.io = next_io();
    bool empty = !tag.io.count && tag.phase != POLL_REPLY;
    if (empty || !nfc_bus_start(&tag.io)) fail_transfer(now);
    else {
        tag.active = true;
        tag.programming = programs_eeprom(&tag.io);
        tag.transfer_end = now + TRANSFER_US + tag.io.count * (uint32_t)BYTE_US;
    }
}

static void service_transfer(uint32_t now) {
    NfcIoResult poll = nfc_bus_step();
    if (poll == NFC_IO_FAILED || (poll == NFC_IO_BUSY && elapsed(now, tag.transfer_end))) {
        fail_transfer(now);
    } else if (poll == NFC_IO_OK) {
        tag.active = false;
        phase_complete(now);
        if (programs_eeprom(&tag.io)) tag.due = now + EEPROM_US;
    }
}

static bool waiting(void) {
    return tag.phase == SETTINGS_OFFERED || tag.phase == MAIL_IDLE || tag.phase == MAIL_OFFERED;
}

static void wait_over(uint32_t now) {
    tag.due = now;
    if (tag.phase == SETTINGS_OFFERED) {
        conclude_look(now);
        return;
    }
    tag.session_end = now + SESSION_US;
    tag.phase = tag.phase == MAIL_IDLE ? READ_MAIL : WRITE_REPLY;
}

static void wait_expired(uint32_t now) {
    if (tag.phase == MAIL_IDLE) {
        look_done(now);
    } else if (tag.phase == SETTINGS_OFFERED) {
        look_failed(now);
    } else {
        tag.answer = NFC_ANSWER_BUSY;
        wait_over(now);
    }
}

static uint32_t service_wait(uint32_t now) {
    tag.due = now + WAIT_US;
    if (tag.phase == MAIL_IDLE ? nfc_bus_event() : tag.answered) wait_over(now);
    else if (elapsed(now, tag.session_end)) wait_expired(now);
    return tag.due;
}

uint32_t nfc_service(uint32_t now_us) {
    if (tag.phase == OFF) return now_us + IDLE_US;
    if (tag.phase == START) return start_session(now_us);
    if (waiting()) return service_wait(now_us);
    if (!elapsed(now_us, tag.due)) return tag.due;
    if (tag.phase == HOLD_RESET) return boot_tag(now_us);
    tag.due = now_us + POLL_US;
    if (tag.phase == SETTLE) shut();
    else if (elapsed(now_us, tag.session_end)) fail_transfer(now_us);
    else if (tag.active) service_transfer(now_us);
    else start_transfer(now_us);
    return tag.due;
}
