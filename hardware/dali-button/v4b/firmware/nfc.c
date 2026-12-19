#include "nfc.h"
#include "nfc_bus.h"

enum {
    RESET_US = 2000, BOOT_US = 2000, POLL_US = 40, TRANSFER_US = 20000, SESSION_US = 250000,
    RELEASE_US = 25000, EEPROM_US = 6000, IDLE_US = 1000000,
    EH_CTRL_DYN = 0x2002, RF_MNGT_DYN = 0x2003, FIELD_ON = 4, VCC_ON = 8, RF_SLEEP = 2,
    CC_BYTES = 4, TLV_OFFSET = 4, LENGTH_OFFSET = 5, RECORD_OFFSET = 6,
    CC_MAGIC = 0xe1, CC_RW_V1 = 0x40, CC_RO_V1 = 0x43, CC_MLEN = 0x3f, CC_LEGACY_MLEN = 0x40,
    TLV_NDEF = 3, TLV_END = 0xfe, NDEF_TEXT = 0x54, NDEF_SHORT_WELL_KNOWN = 0xd1,
    TEXT_PREFIX = 7, TEXT_CAPACITY = 55, RECORD_CAPACITY = TEXT_PREFIX + TEXT_CAPACITY + 1,
    EEPROM_ROW = 16, EEPROM_CHUNK = 8, UID_HEX_DIGITS = 8, HEX_MASK = 15
};

typedef enum {
    OFF, START, HOLD_RESET, CHECK_FIELD, READ_RF, SLEEP_RF, VERIFY_SLEEP, READ_HEADER, READ_RECORD,
    WRITE_EMPTY, WRITE_CC_BODY, WRITE_CC_MAGIC, WRITE_RECORD, VERIFY_RECORD, WRITE_LENGTH,
    CHECK_LENGTH, RELEASE_RF
} NfcPhase;

typedef struct {
    NfcPhase phase;
    NfcResult result, outcome;
    bool publishing, active, restore_rf;
    uint8_t length, stored_length, rf, offset, single;
    uint32_t due, transfer_end, session_end;
    NfcIo io;
    char text[TEXT_CAPACITY + 1];
    uint8_t header[RECORD_OFFSET], data[RECORD_CAPACITY], record[RECORD_CAPACITY];
} NfcTag;

static NfcTag tag;
static const uint8_t capability[] = { CC_MAGIC, CC_RW_V1, CC_MLEN, 0 };
static const uint8_t empty_tlv[] = { TLV_NDEF, 0, TLV_END };

static bool elapsed(uint32_t now, uint32_t target) {
    return now - target <= INT32_MAX;
}

static bool bytes_equal(const uint8_t *left, const uint8_t *right, uint8_t count) {
    for (uint8_t i = 0; i < count; ++i)
        if (left[i] != right[i]) return false;
    return true;
}

static void power_off(NfcResult result) {
    nfc_bus_power(false);
    tag.active = false;
    tag.restore_rf = false;
    tag.result = result;
    tag.phase = OFF;
}

void nfc_init(void) {
    nfc_bus_init();
    power_off(NFC_IDLE);
    tag.text[0] = 0;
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

static void prepare(bool publishing) {
    tag.result = NFC_BUSY;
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
    tag.phase = RELEASE_RF;
    tag.session_end = now + RELEASE_US;
}

void nfc_cancel_low_power(uint32_t now_us) {
    if (tag.phase == OFF || tag.phase == RELEASE_RF) return;
    if (tag.active) nfc_bus_cancel();
    tag.active = false;
    finish(NFC_POWER_LOW, now_us);
    tag.due = now_us + EEPROM_US;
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

static NfcIo next_io(void) {
    switch (tag.phase) {
    case CHECK_FIELD: return io_read(EH_CTRL_DYN, &tag.single, 1);
    case READ_RF: case VERIFY_SLEEP: return io_read(RF_MNGT_DYN, &tag.single, 1);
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

static void phase_complete(uint32_t now) {
    switch (tag.phase) {
    case CHECK_FIELD: field_checked(now); break;
    case READ_RF: rf_read(now); break;
    case SLEEP_RF: tag.phase = VERIFY_SLEEP; break;
    case VERIFY_SLEEP:
        if (tag.single & RF_SLEEP) tag.phase = READ_HEADER;
        else finish(NFC_IO_ERROR, now);
        break;
    case READ_HEADER: header_read(now); break;
    case READ_RECORD: record_read(now); break;
    case WRITE_EMPTY: tag.phase = WRITE_CC_BODY; break;
    case WRITE_CC_BODY: tag.phase = WRITE_CC_MAGIC; break;
    case WRITE_CC_MAGIC: tag.phase = WRITE_RECORD; break;
    case WRITE_RECORD: write_record_done(); break;
    case VERIFY_RECORD:
        if (bytes_equal(tag.data, tag.record, (uint8_t)(tag.length + 1))) tag.phase = WRITE_LENGTH;
        else finish(NFC_IO_ERROR, now);
        break;
    case WRITE_LENGTH: tag.phase = CHECK_LENGTH; break;
    case CHECK_LENGTH:
        finish(readable_cc() && tag.header[LENGTH_OFFSET] == tag.length ? NFC_OK : NFC_IO_ERROR, now);
        break;
    case RELEASE_RF: power_off(tag.outcome); break;
    default: break;
    }
}

static uint32_t start_session(uint32_t now) {
    nfc_bus_power(false);
    tag.phase = HOLD_RESET;
    tag.due = now + RESET_US;
    return tag.due;
}

static uint32_t boot_tag(uint32_t now) {
    nfc_bus_power(true);
    tag.phase = CHECK_FIELD;
    tag.session_end = now + SESSION_US;
    tag.due = now + BOOT_US;
    return tag.due;
}

static void fail_transfer(uint32_t now) {
    bool writing_memory = tag.active && !tag.io.read && tag.io.address < EH_CTRL_DYN;
    nfc_bus_cancel();
    tag.active = false;
    if (tag.phase == RELEASE_RF) power_off(NFC_IO_ERROR);
    else finish(NFC_IO_ERROR, now);
    tag.due = now + (writing_memory ? EEPROM_US : POLL_US);
}

static void start_transfer(uint32_t now) {
    tag.io = next_io();
    if (!tag.io.count || !nfc_bus_start(&tag.io)) fail_transfer(now);
    else {
        tag.active = true;
        tag.transfer_end = now + TRANSFER_US;
    }
}

static void service_transfer(uint32_t now) {
    NfcIoResult poll = nfc_bus_step();
    if (poll == NFC_IO_FAILED || (poll == NFC_IO_BUSY && elapsed(now, tag.transfer_end))) {
        fail_transfer(now);
    } else if (poll == NFC_IO_OK) {
        tag.active = false;
        phase_complete(now);
        if (!tag.io.read && tag.io.address < EH_CTRL_DYN) tag.due = now + EEPROM_US;
    }
}

uint32_t nfc_service(uint32_t now_us) {
    if (tag.phase == OFF) return now_us + IDLE_US;
    if (tag.phase == START) return start_session(now_us);
    if (!elapsed(now_us, tag.due)) return tag.due;
    if (tag.phase == HOLD_RESET) return boot_tag(now_us);
    tag.due = now_us + POLL_US;
    if (elapsed(now_us, tag.session_end)) fail_transfer(now_us);
    else if (tag.active) service_transfer(now_us);
    else start_transfer(now_us);
    return tag.due;
}
