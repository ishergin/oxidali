#include "nfc.h"
#include "nfc_port.h"

#include <assert.h>
#include <stdio.h>
#include <string.h>

#ifndef NFC_PROVISION
#define NFC_PROVISION 1
#endif

enum {
    NDEF_END = 508, SETTINGS = 0x200, REQUEST = 0x300, STATUS = 0x310, ROW = 16, BLOCK = 4,
    EH_CTRL = 0x2002, RF_MNGT = 0x2003, SESSION = 0x2004, MB_CTRL = 0x2006, MAILBOX = 0x2008,
    PASSWORD = 0x900, PROGRAMMING_US = 5500, LOOP_US = 50, AT_ONCE_US = 200, KEY_POLL_US = 4000, SECOND = 1000000,
    HEADER = 8, SETTINGS_RECORD = HEADER + NFC_SETTINGS_BYTES + 2, SETTINGS_ROOM = 256, REQUEST_RECORD = HEADER + 2,
    OUTCOME_ACCEPTED = 1, OUTCOME_REFUSED = 2, OUTCOME_UNPROTECTED = 3, GUARDED = 0x80,
    MB_EN = 1, HOST_PUT = 2, RF_PUT = 4, FIRST_BLOCK = 61, OTHER_BLOCK = 145
};

static uint8_t memory[8192], saved[8192], control, field;
static bool powered, pending, fail_payload, writes_unlocked, stall, torn_write;
static NfcIo request;
static unsigned writes, write_limit, cycle;
static uint32_t at, went_low;

static uint8_t registers[32], password[NFC_PASSWORD_BYTES], mailbox[256], mail_control, mail_length;
static bool absent, session_open, event, must_poll, pointer_lost, programming, commit_on_cancel, rf_session;
static bool misreport_write, stuck_register, glitch_on, glitch_off;
static unsigned transfers, static_writes, busy_for, poll_refusals, status_writes, byte_us, looks, openings;
static uint32_t programmed, step_ready, replied_at;

static bool reached(uint32_t target) {
    return at - target <= INT32_MAX;
}

static bool being_programmed(void) {
    if (programming && reached(programmed)) programming = false;
    return programming;
}

static void program(void) {
    programming = true;
    programmed = at + PROGRAMMING_US;
}

void nfc_bus_init(void) {}

bool nfc_bus_event(void) {
    bool seen = event;
    event = false;
    return seen;
}

static bool programs(void) {
    return !request.read && (request.address < 0x2000 || request.address >= NFC_SYSTEM_AREA);
}

static NfcIoResult carry_out(void);

void nfc_bus_cancel(void) {
    if (pending && request.address == (NFC_SYSTEM_AREA | PASSWORD)) pointer_lost = true;
    else if (pending && commit_on_cancel && programs()) carry_out();
    pending = false;
}

void nfc_bus_power(bool on) {
    if (on) assert(at - went_low >= 2000);
    assert(on || !being_programmed());
    looks += on && !powered;
    event |= on ? glitch_on && !powered : glitch_off && powered;
    powered = on;
    if (!on) {
        pending = session_open = must_poll = pointer_lost = false;
        mail_control = mail_length = 0;
        went_low = at;
    }
}

bool nfc_bus_start(const NfcIo *io) {
    assert(powered && !pending && !being_programmed());
    assert(io->count || (!io->read && io->address < NFC_SYSTEM_AREA));
    if (must_poll) assert(at - replied_at <= AT_ONCE_US);
    request = *io;
    pending = true;
    step_ready = at + byte_us * (io->count + 3u);
    ++transfers;
    return true;
}

static NfcIoResult mail_control_access(void) {
    assert(request.address == MB_CTRL && request.count == (request.read ? 2 : 1));
    if (request.read) {
        request.data[0] = mail_control;
        request.data[1] = mail_length;
        return NFC_IO_OK;
    }
    if (!(registers[0x0d] & 1)) return NFC_IO_FAILED;
    mail_control = request.data[0] & MB_EN;
    openings += mail_control;
    return NFC_IO_OK;
}

static NfcIoResult dynamic_access(void) {
    uint16_t address = request.address;
    if (address == EH_CTRL) {
        assert(request.read && request.count == 1);
        request.data[0] = (uint8_t)(8 | field);
    } else if (address == RF_MNGT) {
        assert(request.count == 1);
        if (request.read) request.data[0] = control;
        else control = request.data[0];
    } else if (address == SESSION) {
        assert(request.read && request.count == 1);
        request.data[0] = session_open;
    } else {
        return mail_control_access();
    }
    return NFC_IO_OK;
}

static NfcIoResult mailbox_access(void) {
    unsigned offset = request.address - MAILBOX;
    assert(mail_control & MB_EN);
    if (request.read) {
        assert(offset + request.count <= mail_length + 1u);
        memcpy(request.data, mailbox + offset, request.count);
        if (offset + request.count == mail_length + 1u) mail_control &= (uint8_t)~RF_PUT;
        return NFC_IO_OK;
    }
    assert(offset == 0);
    if (mail_control & (HOST_PUT | RF_PUT)) return NFC_IO_FAILED;
    memcpy(mailbox, request.data, request.count);
    mail_length = (uint8_t)(request.count - 1);
    mail_control = 0x43;
    must_poll = true;
    replied_at = at;
    return NFC_IO_OK;
}

static NfcIoResult present_password(void) {
    assert(!request.read && request.count == 17 && request.data[8] == 9);
    assert(!memcmp(request.data, request.data + 9, NFC_PASSWORD_BYTES));
    session_open = !memcmp(request.data, password, NFC_PASSWORD_BYTES);
    return NFC_IO_OK;
}

static NfcIoResult system_access(void) {
    unsigned address = request.address - NFC_SYSTEM_AREA;
    if (address == PASSWORD) return present_password();
    assert(address + request.count <= sizeof registers);
    if (request.read) {
        memcpy(request.data, registers + address, request.count);
        return NFC_IO_OK;
    }
    assert(request.count == 1 && (control & 2) && NFC_PROVISION);
    if (!session_open) return NFC_IO_FAILED;
    if (address == 5) assert(registers[7] == 0xff && registers[9] == 0xff);
    if (!stuck_register) registers[address] = request.data[0];
    ++static_writes;
    program();
    return NFC_IO_OK;
}

static NfcIoResult read_memory(void) {
    unsigned end = request.address + request.count;
    assert(end <= NDEF_END || (request.address >= SETTINGS && end <= STATUS + ROW));
    memcpy(request.data, memory + request.address, request.count);
    return NFC_IO_OK;
}

static NfcIoResult write_memory(void) {
    bool ndef = request.address + request.count <= NDEF_END;
    uint8_t *start = memory + request.address;
    assert(ndef || (request.address == STATUS && request.count == ROW));
    if (ndef && !(control & 2)) writes_unlocked = true;
    if (mail_control & MB_EN) return NFC_IO_FAILED;
    if ((fail_payload && request.address >= 6) || writes == write_limit) {
        if (torn_write) start[0] = request.data[0];
        return NFC_IO_FAILED;
    }
    assert(request.address / ROW == (request.address + request.count - 1) / ROW);
    memcpy(start, request.data, request.count);
    ++writes;
    status_writes += !ndef;
    program();
    return NFC_IO_OK;
}

static NfcIoResult carry_out(void) {
    if (must_poll) assert(request.count == 0);
    must_poll = false;
    if (request.count == 0) return NFC_IO_OK;
    if (request.read) pointer_lost = false;
    else assert(!pointer_lost);
    if (request.address >= NFC_SYSTEM_AREA) return system_access();
    if (request.address >= MAILBOX) return mailbox_access();
    if (request.address >= 0x2000) return dynamic_access();
    return request.read ? read_memory() : write_memory();
}

NfcIoResult nfc_bus_step(void) {
    assert(powered && pending);
    if (stall || !reached(step_ready)) return NFC_IO_BUSY;
    if (absent || busy_for || (must_poll && poll_refusals)) {
        poll_refusals -= must_poll && poll_refusals;
        busy_for -= busy_for != 0;
        replied_at = at;
        pending = false;
        return NFC_IO_FAILED;
    }
    NfcIoResult result = carry_out();
    pending = false;
    bool misreported = misreport_write && programs();
    misreport_write &= !misreported;
    return misreported ? NFC_IO_FAILED : result;
}

static void complete(void) {
    for (cycle = 0; nfc_pending() && cycle != 2500; ++cycle) {
        uint32_t next = nfc_service(at);
        assert((uint32_t)(next - at) <= 1000000);
        at = next;
    }
    assert(cycle < 2500 && !powered);
}

static void factory_registers(void) {
    memset(registers, 0, sizeof registers);
    memset(password, 0, sizeof password);
    registers[0] = 0x11;
    registers[1] = 0x0c;
    registers[2] = 1;
    registers[5] = registers[7] = registers[9] = 0xff;
    registers[0x0e] = 0x1a;
}

static void init(uint8_t erase) {
    memset(memory, erase, sizeof memory);
    powered = pending = fail_payload = writes_unlocked = stall = torn_write = false;
    absent = session_open = event = must_poll = pointer_lost = programming = commit_on_cancel = rf_session = false;
    misreport_write = stuck_register = glitch_on = glitch_off = false;
    control = field = mail_control = 0;
    writes = transfers = static_writes = busy_for = poll_refusals = status_writes = byte_us = looks = openings = 0;
    factory_registers();
    write_limit = 1000;
    at = UINT32_MAX - 100;
    nfc_init();
    assert(!nfc_pending() && !powered && nfc_result() == NFC_IDLE);
}

static void provision_and_read(void) {
    const char *expected = "OXIDALI DB4B UID=0123456789ABCDEF00A1B2C3";
    init(0xff);
    assert(nfc_request_device_info(0x01234567, 0x89abcdef, 0x00a1b2c3));
    assert(!nfc_request_read());
    complete();
    assert(nfc_result() == NFC_OK && !writes_unlocked && control == 0);
    assert(memory[0] == 0xe1 && memory[1] == 0x40 && memory[2] == 0x3f);
    assert(memory[4] == 3 && memory[5] == strlen(expected) + 7);
    assert(!memcmp(memory + 6, "\xD1\x01\x2C\x54\x02" "en", 7));
    assert(!memcmp(memory + 13, expected, strlen(expected)));
    assert(memory[6 + memory[5]] == 0xfe);
    unsigned initial_writes = writes;
    assert(nfc_request_text(expected));
    complete();
    assert(nfc_result() == NFC_OK && initial_writes == writes);
    assert(nfc_request_read());
    complete();
    assert(nfc_result() == NFC_OK && !strcmp(nfc_text(), expected));
    assert(nfc_request_text("different"));
    complete();
    assert(nfc_result() == NFC_OCCUPIED && initial_writes == writes);
}

static void leave_existing_data_alone(void) {
    init(0);
    assert(nfc_request_read());
    complete();
    assert(nfc_result() == NFC_EMPTY);
    field = 4;
    assert(nfc_request_text("info"));
    complete();
    assert(nfc_result() == NFC_RF_ACTIVE && writes == 0);
    field = 0;
    memory[2] = 0xbc;
    memcpy(saved, memory, sizeof memory);
    assert(nfc_request_text("info"));
    complete();
    assert(nfc_result() == NFC_FORMAT && !memcmp(saved, memory, sizeof memory));
}

static void recover_incomplete_write(void) {
    for (unsigned cut = 0; cut < 9; ++cut) {
        init(0xff);
        write_limit = cut;
        torn_write = true;
        assert(nfc_request_text("information"));
        complete();
        assert(nfc_result() == NFC_OK || nfc_result() == NFC_IO_ERROR);
        assert(control == 0);
        write_limit = 1000;
        assert(nfc_request_text("information"));
        complete();
        assert(nfc_result() == NFC_OK && memory[5] == strlen("information") + 7);
    }
    init(0);
    fail_payload = true;
    assert(nfc_request_text("information"));
    complete();
    assert(nfc_result() == NFC_IO_ERROR && memory[5] == 0 && control == 0);
}

static void cancellation_and_timeout(void) {
    init(0);
    assert(nfc_request_text("info"));
    for (unsigned i = 0; writes == 0 && i < 40; ++i) at = nfc_service(at);
    assert(writes == 1 && (control & 2));
    nfc_cancel_low_power(at);
    complete();
    assert(nfc_result() == NFC_POWER_LOW && control == 0 && memory[5] == 0);
    stall = true;
    assert(nfc_request_read());
    complete();
    assert(nfc_result() == NFC_IO_ERROR && control == 0);
}

static uint8_t taken[NFC_SETTINGS_BYTES], block[OTHER_BLOCK], reply[256];
static bool permitted, refuse_settings, deaf, meddling;
static unsigned settings_seen, messages_seen;
static NfcMessage message;
static NfcOutcome answer;

static uint16_t crc16(const uint8_t *data, unsigned count) {
    uint16_t crc = 0xffff;
    for (unsigned bit = 0; bit < count * 8; ++bit) {
        unsigned input = data[bit / 8] >> (bit % 8) & 1;
        crc = (uint16_t)((crc & 1) != input ? crc >> 1 ^ 0xa001 : crc >> 1);
    }
    return crc;
}

static void seal(uint8_t *record, unsigned length) {
    uint16_t crc = crc16(record, HEADER + length);
    record[HEADER + length] = (uint8_t)(crc >> 8);
    record[HEADER + length + 1] = (uint8_t)crc;
}

static void header(uint8_t *record, char kind, uint8_t length, unsigned generation) {
    const uint8_t start[HEADER] = {
        'D', 'B', '4', (uint8_t)kind, 1, length, (uint8_t)(generation >> 8), (uint8_t)generation
    };
    memcpy(record, start, sizeof start);
}

static void settings_record(uint8_t record[SETTINGS_ROOM], unsigned generation, uint8_t seed) {
    memset(record, 0, SETTINGS_ROOM);
    header(record, 'S', NFC_SETTINGS_BYTES, generation);
    for (unsigned i = 0; i < NFC_SETTINGS_BYTES; ++i) record[HEADER + i] = (uint8_t)(seed + 3 * i);
    seal(record, NFC_SETTINGS_BYTES);
}

static bool rf_write(unsigned address, const uint8_t *data, unsigned count) {
    bool beyond = address >= 32u * (registers[5] + 1u);
    if (powered && mail_control & MB_EN) return false;
    if (beyond && registers[6] & 0x0c && !rf_session) return false;
    assert(address % BLOCK == 0 && count % BLOCK == 0 && !being_programmed());
    memcpy(memory + address, data, count);
    if ((registers[0] & 0x81) == 0x81) event = true;
    return true;
}

static bool rf_write_message(const uint8_t *data, unsigned count) {
    if (!powered || !(mail_control & MB_EN) || mail_control & (HOST_PUT | RF_PUT)) return false;
    memcpy(mailbox, data, count);
    mail_length = (uint8_t)(count - 1);
    mail_control = 0x85;
    if ((registers[0] & 0x21) == 0x21) event = true;
    return true;
}

static unsigned rf_read_reply(void) {
    if (must_poll || !(mail_control & HOST_PUT)) return 0;
    memcpy(reply, mailbox, sizeof reply);
    mail_control = 0x41;
    return mail_length + 1u;
}

static void settle_settings(void) {
    const uint8_t *settings = nfc_take_settings();
    if (!settings) return;
    assert(!nfc_take_settings());
    memcpy(taken, settings, sizeof taken);
    ++settings_seen;
    nfc_settings_outcome(!refuse_settings);
    nfc_settings_outcome(refuse_settings);
    assert(!nfc_take_settings());
}

static void answer_message(void) {
    NfcMessage again;
    if (!nfc_take_message(&message)) return;
    assert(!nfc_take_message(&again));
    assert(message.length <= sizeof block);
    memcpy(block, message.bytes, message.length);
    ++messages_seen;
    nfc_message_outcome(answer);
    nfc_message_outcome(NFC_ANSWER_REFUSED);
}

static void application(void) {
    if (meddling) {
        nfc_settings_outcome(true);
        nfc_message_outcome(NFC_ANSWER_ACCEPTED);
    }
    if (deaf) return;
    settle_settings();
    answer_message();
}

static uint32_t nearest(uint32_t a, uint32_t b) {
    if (reached(a) || reached(b)) return at;
    return a - at < b - at ? a : b;
}

static void pass(void) {
    uint32_t next = at + KEY_POLL_US;
    if (permitted) next = nearest(next, nfc_watch(at));
    else if (nfc_pending()) nfc_cancel_low_power(at);
    if (nfc_pending()) next = nearest(next, nfc_service(at));
    application();
    at = next == at ? at + LOOP_US : next;
}

static void run(uint32_t us) {
    for (uint32_t end = at + us; !reached(end);) pass();
}

static void rest_quietly(uint32_t us) {
    run(us);
    unsigned before = transfers;
    run(10 * SECOND);
    assert(!nfc_pending() && !powered && before == transfers);
}

static void reboot(void) {
    if (powered) nfc_bus_power(false);
    event = false;
    settings_seen = messages_seen = 0;
    nfc_init();
}

static void bench(void) {
    init(0);
    permitted = true;
    refuse_settings = deaf = meddling = false;
    settings_seen = messages_seen = 0;
    answer = NFC_ANSWER_ACCEPTED;
}

static void guard_tag(void) {
    registers[0] = 0xa1;
    registers[5] = 0x0f;
    registers[6] = 0x05;
    registers[0x0d] = registers[0x0f] = 1;
}

static void guarded_bench(void) {
    bench();
    guard_tag();
    rf_session = true;
    rest_quietly(3 * SECOND);
    assert(nfc_protected() && status_writes == 0);
}

static void write_settings(unsigned generation, uint8_t seed) {
    uint8_t record[SETTINGS_ROOM];
    settings_record(record, generation, seed);
    assert(rf_write(SETTINGS, record, sizeof record));
}

static void check_status(unsigned generation, unsigned settings, unsigned update_generation, unsigned update) {
    const uint8_t *s = memory + STATUS;
    uint8_t expected[ROW];
    header(expected, 'R', 6, generation);
    expected[8] = settings ? memory[SETTINGS + SETTINGS_RECORD - 2] : 0;
    expected[9] = settings ? memory[SETTINGS + SETTINGS_RECORD - 1] : 0;
    expected[10] = (uint8_t)(update_generation >> 8);
    expected[11] = (uint8_t)update_generation;
    expected[12] = (uint8_t)settings;
    expected[13] = (uint8_t)(update | (nfc_protected() ? GUARDED : 0));
    seal(expected, 6);
    assert(!memcmp(s, expected, ROW));
}

static void check_vectors(void) {
    assert(crc16((const uint8_t *)"\x1a\x2b\x3c\x4d", 4) == 0x01a6);
    assert(crc16((const uint8_t *)"\x12\x34\x56\x78", 4) == 0x107b);
}

static void settings_are_applied_once(void) {
    guarded_bench();
    write_settings(0x1234, 5);
    rest_quietly(SECOND);
    assert(settings_seen == 1 && !memcmp(taken, memory + SETTINGS + HEADER, sizeof taken));
    check_status(0x1234, OUTCOME_ACCEPTED, 0, 0);
    event = true;
    rest_quietly(SECOND);
    assert(settings_seen == 1 && status_writes == 1);
    reboot();
    rest_quietly(5 * SECOND);
    assert(settings_seen == 0 && status_writes == 1);
    write_settings(0x1235, 5);
    rest_quietly(SECOND);
    assert(settings_seen == 1 && status_writes == 2);
    write_settings(0x1235, 6);
    rest_quietly(SECOND);
    assert(settings_seen == 2);
    check_status(0x1235, OUTCOME_ACCEPTED, 0, 0);
}

static void settings_written_while_unpowered(void) {
    bench();
    guard_tag();
    rf_session = true;
    write_settings(9, 1);
    event = false;
    run(SECOND - 2 * KEY_POLL_US);
    assert(transfers == 0 && !nfc_pending());
    rest_quietly(5 * SECOND);
    assert(settings_seen == 1);
    check_status(9, OUTCOME_ACCEPTED, 0, 0);
}

static void refused_settings_are_reported(void) {
    guarded_bench();
    refuse_settings = true;
    write_settings(3, 1);
    rest_quietly(SECOND);
    assert(settings_seen == 1);
    check_status(3, OUTCOME_REFUSED, 0, 0);
    reboot();
    rest_quietly(5 * SECOND);
    assert(settings_seen == 0 && status_writes == 1);
}

static void damaged_header_is_ignored(const uint8_t good[SETTINGS_ROOM], unsigned index) {
    uint8_t bad[SETTINGS_ROOM];
    memcpy(bad, good, sizeof bad);
    ++bad[index];
    seal(bad, NFC_SETTINGS_BYTES);
    assert(rf_write(SETTINGS, bad, sizeof bad));
    run(10 * SECOND);
}

static void corrupt_settings_are_ignored(void) {
    guarded_bench();
    uint8_t good[SETTINGS_ROOM], bad[SETTINGS_ROOM];
    settings_record(good, 77, 9);
    for (unsigned bit = 0; bit < SETTINGS_RECORD * 8; ++bit) {
        memcpy(bad, good, sizeof bad);
        bad[bit / 8] ^= (uint8_t)(1u << bit % 8);
        assert(rf_write(SETTINGS, bad, sizeof bad));
        run(10 * SECOND);
    }
    for (unsigned index = 0; index < 6; ++index) damaged_header_is_ignored(good, index);
    assert(settings_seen == 0 && status_writes == 0 && !nfc_pending());
    assert(rf_write(SETTINGS, good, sizeof good));
    rest_quietly(10 * SECOND);
    assert(settings_seen == 1);
}

static void torn_settings_are_never_applied(void) {
    for (unsigned blocks = 1; blocks < (SETTINGS_RECORD + BLOCK - 1) / BLOCK; ++blocks) {
        guarded_bench();
        write_settings(1, 1);
        rest_quietly(SECOND);
        uint8_t next[SETTINGS_ROOM];
        settings_record(next, 2, 101);
        assert(rf_write(SETTINGS, next, blocks * BLOCK));
        rest_quietly(SECOND);
        assert(settings_seen == 1);
        assert(rf_write(SETTINGS + blocks * BLOCK, next + blocks * BLOCK, sizeof next - blocks * BLOCK));
        rest_quietly(5 * SECOND);
        assert(settings_seen == 2 && !memcmp(taken, next + HEADER, sizeof taken));
    }
}

static void slow_phone_gets_one_look(void) {
    guarded_bench();
    uint8_t record[SETTINGS_ROOM];
    settings_record(record, 4, 4);
    unsigned before = transfers;
    for (unsigned i = 0; i < (SETTINGS_RECORD + BLOCK - 1) / BLOCK; ++i) {
        assert(transfers == before && !powered);
        assert(rf_write(SETTINGS + i * BLOCK, record + i * BLOCK, BLOCK));
        run(30000);
    }
    rest_quietly(SECOND);
    assert(settings_seen == 1);
}

static void settings_are_unprotected(unsigned generation) {
    write_settings(generation, 6);
    event = true;
    rest_quietly(SECOND);
    assert(settings_seen == 0 && !nfc_protected());
    check_status(generation, OUTCOME_UNPROTECTED, 0, 0);
}

static void open_tag_is_reported_and_refused(void) {
    bench();
    rest_quietly(5 * SECOND);
    settings_are_unprotected(5);
    static const struct { uint8_t address, value; } gaps[] = {
        {5, 0x10}, {6, 0}, {6, 4}, {7, 0x20}, {9, 0x20}, {0, 0x11}, {0x0d, 0}, {0x0f, 0}
    };
    for (unsigned i = 0; i < sizeof gaps / sizeof *gaps; ++i) {
        guarded_bench();
        registers[gaps[i].address] = gaps[i].value;
        settings_are_unprotected(6);
    }
}

static void strangers_cannot_write(void) {
    guarded_bench();
    rf_session = false;
    uint8_t record[SETTINGS_ROOM];
    settings_record(record, 1, 1);
    assert(!rf_write(SETTINGS, record, sizeof record));
    rest_quietly(SECOND);
    assert(settings_seen == 0);
}

static void status_write_is_retried(void) {
    guarded_bench();
    write_limit = writes;
    write_settings(8, 8);
    rest_quietly(10 * SECOND);
    assert(settings_seen == 1 && status_writes == 0);
    write_limit = 1000;
    event = true;
    rest_quietly(10 * SECOND);
    assert(settings_seen == 1 && status_writes == 1);
    check_status(8, OUTCOME_ACCEPTED, 0, 0);
}

static void failed_status_write_does_not_repeat_the_settings(void) {
    guarded_bench();
    write_settings(1, 1);
    rest_quietly(SECOND);
    write_limit = writes;
    write_settings(2, 2);
    rest_quietly(10 * SECOND);
    write_limit = 1000;
    event = true;
    rest_quietly(10 * SECOND);
    assert(settings_seen == 2);
    check_status(2, OUTCOME_ACCEPTED, 0, 0);
    misreport_write = true;
    write_settings(3, 3);
    rest_quietly(SECOND);
    assert(settings_seen == 3 && !misreport_write);
    check_status(3, OUTCOME_ACCEPTED, 0, 0);
}

static void damaged_status_is_not_believed(void) {
    guarded_bench();
    write_settings(1, 1);
    rest_quietly(SECOND);
    memory[STATUS + ROW - 1] ^= 1;
    reboot();
    rest_quietly(5 * SECOND);
    assert(settings_seen == 1 && status_writes == 2);
    check_status(1, OUTCOME_ACCEPTED, 0, 0);
}

static void zero_key_is_still_news(void) {
    guarded_bench();
    uint8_t record[SETTINGS_ROOM];
    settings_record(record, 0, 1);
    for (unsigned i = 0; i < 0x10000; ++i) {
        record[HEADER] = (uint8_t)i;
        record[HEADER + 1] = (uint8_t)(i >> 8);
        if (crc16(record, HEADER + NFC_SETTINGS_BYTES) == 0) break;
    }
    seal(record, NFC_SETTINGS_BYTES);
    assert(record[SETTINGS_RECORD - 2] == 0 && record[SETTINGS_RECORD - 1] == 0);
    assert(rf_write(SETTINGS, record, sizeof record));
    rest_quietly(SECOND);
    assert(settings_seen == 1);
}

static void late_answer_is_still_written_back(void) {
    guarded_bench();
    byte_us = 500;
    deaf = true;
    write_settings(1, 1);
    const uint8_t *settings = 0;
    while (!settings) {
        pass();
        settings = nfc_take_settings();
    }
    run(SECOND - 2 * KEY_POLL_US);
    unsigned before = looks;
    nfc_settings_outcome(true);
    rest_quietly(SECOND);
    assert(looks == before);
    check_status(1, OUTCOME_ACCEPTED, 0, 0);
}

static void unanswered_settings_are_offered_again(void) {
    guarded_bench();
    deaf = true;
    write_settings(1, 1);
    while (!nfc_take_settings()) pass();
    permitted = false;
    run(30000);
    assert(!powered);
    permitted = true;
    deaf = false;
    rest_quietly(5 * SECOND);
    assert(settings_seen == 1);
    check_status(1, OUTCOME_ACCEPTED, 0, 0);
}

static void silent_application_is_bounded(void) {
    guarded_bench();
    deaf = meddling = true;
    write_settings(8, 8);
    rest_quietly(20 * SECOND);
    assert(status_writes == 0);
    deaf = meddling = false;
    event = true;
    rest_quietly(10 * SECOND);
    assert(settings_seen == 1);
}

static void request_mailbox(unsigned generation) {
    uint8_t record[12] = {0};
    header(record, 'U', 0, generation);
    seal(record, 0);
    assert(rf_write(REQUEST, record, sizeof record));
}

static void mailbox_bench(void) {
    guarded_bench();
    byte_us = 200;
    request_mailbox(0x0102);
    run(SECOND);
    assert(powered && mail_control == MB_EN);
    check_status(0, 0, 0x0102, OUTCOME_ACCEPTED);
}

static unsigned make_block(uint8_t *out, uint32_t number) {
    unsigned length = number ? OTHER_BLOCK : FIRST_BLOCK;
    out[0] = NFC_SEND_BLOCK;
    out[1] = (uint8_t)(number >> 16);
    out[2] = (uint8_t)(number >> 8);
    out[3] = (uint8_t)number;
    for (unsigned i = 0; i < length; ++i) out[4 + i] = (uint8_t)(number * 7 + i);
    return 4 + length;
}

static bool wait_reply(uint32_t us) {
    for (uint32_t end = at + us; !reached(end);) {
        pass();
        if (rf_read_reply()) return true;
    }
    return false;
}

static void check_reply(unsigned opcode, unsigned outcome, uint32_t number) {
    const uint8_t expected[] = {
        (uint8_t)(opcode | 0x80), (uint8_t)outcome, (uint8_t)(number >> 16), (uint8_t)(number >> 8), (uint8_t)number
    };
    assert(mail_length + 1u == sizeof expected && !memcmp(reply, expected, sizeof expected));
}

static void send_block(uint32_t number, NfcOutcome outcome) {
    uint8_t data[4 + OTHER_BLOCK];
    unsigned count = make_block(data, number), before = messages_seen;
    answer = outcome;
    assert(rf_write_message(data, count));
    assert(wait_reply(200000) && messages_seen == before + 1);
    assert(message.opcode == NFC_SEND_BLOCK && message.number == number && message.length == count - 4);
    assert(!memcmp(block, data + 4, message.length));
    check_reply(NFC_SEND_BLOCK, outcome, number);
}

static void firmware_blocks_are_answered(void) {
    mailbox_bench();
    send_block(0, NFC_ANSWER_ACCEPTED);
    send_block(1, NFC_ANSWER_BUSY);
    send_block(1, NFC_ANSWER_ACCEPTED);
    poll_refusals = 5;
    send_block(0x012345, NFC_ANSWER_REFUSED);
    assert(poll_refusals == 0);
    for (unsigned number = 2; number < 300; ++number) send_block(number, NFC_ANSWER_ACCEPTED);
    static const uint8_t opcodes[] = {NFC_QUERY, NFC_INSTALL};
    for (unsigned i = 0; i < sizeof opcodes; ++i) {
        answer = NFC_ANSWER_COMPLETE;
        assert(rf_write_message(opcodes + i, 1) && wait_reply(200000));
        assert(message.opcode == opcodes[i] && message.length == 0 && message.number == 0);
        check_reply(opcodes[i], NFC_ANSWER_COMPLETE, 0);
    }
    unsigned before = transfers;
    run(5 * SECOND);
    assert(powered && transfers == before);
    rest_quietly(10 * SECOND);
    assert(status_writes == 1);
}

static void malformed_messages_are_refused(void) {
    static const struct { uint8_t opcode; uint8_t number; uint16_t length; } cases[] = {
        {NFC_SEND_BLOCK, 0, 64}, {NFC_SEND_BLOCK, 0, 66}, {NFC_SEND_BLOCK, 0, 149}, {NFC_SEND_BLOCK, 1, 65},
        {NFC_SEND_BLOCK, 1, 148}, {NFC_SEND_BLOCK, 1, 150}, {NFC_SEND_BLOCK, 1, 256}, {NFC_SEND_BLOCK, 1, 3},
        {NFC_SEND_BLOCK, 0, 1}, {NFC_QUERY, 0, 2}, {NFC_INSTALL, 0, 5}, {0, 0, 1}, {4, 0, 1}, {0x81, 0, 65}
    };
    mailbox_bench();
    for (unsigned i = 0; i < sizeof cases / sizeof *cases; ++i) {
        uint8_t data[256] = {cases[i].opcode, 0, 0, cases[i].number};
        assert(rf_write_message(data, cases[i].length) && wait_reply(300000));
        assert(reply[1] == NFC_ANSWER_REFUSED && (reply[0] & 0x80) && mail_length == 4);
    }
    assert(messages_seen == 0);
    send_block(1, NFC_ANSWER_ACCEPTED);
}

static void mailbox_needs_a_fresh_request(void) {
    mailbox_bench();
    rest_quietly(12 * SECOND);
    event = true;
    rest_quietly(SECOND);
    reboot();
    rest_quietly(5 * SECOND);
    assert(status_writes == 1 && openings == 1);
    request_mailbox(0x0103);
    run(SECOND);
    assert(mail_control == MB_EN && openings == 2);
    send_block(0, NFC_ANSWER_ACCEPTED);
}

static void generation_zero_opens_the_mailbox(void) {
    guarded_bench();
    request_mailbox(0);
    run(SECOND);
    assert(mail_control == MB_EN);
    check_status(0, 0, 0, OUTCOME_ACCEPTED);
}

static void resumed_session_ends_for_good(void) {
    mailbox_bench();
    for (unsigned number = 1; number < 10; ++number) {
        send_block(number, NFC_ANSWER_ACCEPTED);
        permitted = false;
        run(30000);
        assert(!powered);
        permitted = true;
        run(SECOND);
        assert(powered && openings == number + 1);
    }
    rest_quietly(12 * SECOND);
    event = true;
    rest_quietly(10 * SECOND);
    assert(openings == 10);
}

static void open_tag_never_opens_the_mailbox(void) {
    bench();
    registers[0x0d] = 1;
    rest_quietly(5 * SECOND);
    request_mailbox(7);
    event = true;
    rest_quietly(SECOND);
    check_status(0, 0, 7, OUTCOME_UNPROTECTED);
    assert(openings == 0);
}

static void lost_message_is_repeated(void) {
    for (unsigned passes = 0; passes < 1200; passes += 3) {
        mailbox_bench();
        deaf = passes % 2;
        uint8_t data[4 + OTHER_BLOCK];
        unsigned count = make_block(data, 6);
        assert(rf_write_message(data, count));
        for (unsigned i = 0; i < passes; ++i) pass();
        permitted = false;
        run(30000);
        assert(!nfc_pending() && !powered && !rf_write_message(data, count));
        permitted = true;
        deaf = false;
        run(3 * SECOND);
        assert(powered && mail_control == MB_EN);
        send_block(6, NFC_ANSWER_ACCEPTED);
        assert(status_writes == 1);
    }
}

static void low_store_while_opening_the_mailbox(void) {
    for (unsigned passes = 0; passes < 1200; ++passes) {
        guarded_bench();
        byte_us = 200;
        request_mailbox(0x0a0b);
        for (unsigned i = 0; i < passes; ++i) pass();
        permitted = false;
        run(10000);
        assert(!nfc_pending() && !powered);
        permitted = true;
        run(2 * SECOND);
        assert(powered && mail_control == MB_EN);
        check_status(0, 0, 0x0a0b, OUTCOME_ACCEPTED);
        send_block(0, NFC_ANSWER_ACCEPTED);
    }
}

static void unexplained_events_do_not_hold_the_session(void) {
    mailbox_bench();
    for (unsigned second = 0; second < 9; ++second) {
        event = true;
        run(SECOND);
        assert(powered);
    }
    run(2 * SECOND);
    assert(!powered && messages_seen == 0);
}

static void phone_may_close_the_mailbox(void) {
    mailbox_bench();
    mail_control = 0;
    write_settings(0x0200, 3);
    rest_quietly(2 * SECOND);
    assert(settings_seen == 1);
    check_status(0x0200, OUTCOME_ACCEPTED, 0x0102, OUTCOME_ACCEPTED);
}

static void silent_application_means_busy(void) {
    mailbox_bench();
    deaf = meddling = true;
    uint8_t data[4 + OTHER_BLOCK];
    assert(rf_write_message(data, make_block(data, 2)) && wait_reply(2 * SECOND));
    check_reply(NFC_SEND_BLOCK, NFC_ANSWER_BUSY, 2);
    deaf = meddling = false;
    send_block(2, NFC_ANSWER_ACCEPTED);
}

static void busy_radio_is_waited_for(void) {
    mailbox_bench();
    for (unsigned refusals = 1; refusals < 12; ++refusals) {
        busy_for = refusals;
        uint8_t data[4 + OTHER_BLOCK];
        assert(rf_write_message(data, make_block(data, refusals)) && wait_reply(300000));
        check_reply(NFC_SEND_BLOCK, NFC_ANSWER_ACCEPTED, refusals);
    }
    guarded_bench();
    busy_for = 20;
    write_settings(1, 1);
    rest_quietly(5 * SECOND);
    assert(settings_seen == 1);
}

static void absent_tag_is_left_alone(void) {
    bench();
    absent = true;
    rest_quietly(5 * SECOND);
    assert(transfers < 200);
    unsigned before = transfers;
    run(600 * SECOND);
    assert(transfers == before);
    for (unsigned i = 0; i < 6000; ++i) {
        event = true;
        run(10000);
    }
    assert(transfers - before < 600);
    stall = true;
    event = true;
    rest_quietly(20 * SECOND);
}

static void events_without_news_are_rationed(void) {
    guarded_bench();
    unsigned before = looks;
    for (unsigned i = 0; i < 6000; ++i) {
        event = true;
        run(10000);
    }
    assert(looks - before >= 6 && looks - before <= 12);
    glitch_off = true;
    before = looks;
    run(60 * SECOND);
    assert(looks - before <= 9);
    glitch_off = event = false;
    rest_quietly(20 * SECOND);
    before = looks;
    glitch_on = event = true;
    rest_quietly(10 * SECOND);
    assert(looks == before + 1);
}

static void tire(void) {
    for (unsigned i = 0; i < 6; ++i) {
        event = true;
        run(9 * SECOND);
    }
}

static void news_restores_a_quick_response(void) {
    guarded_bench();
    tire();
    for (unsigned generation = 1; generation < 4; ++generation) {
        write_settings(generation, (uint8_t)generation);
        run(SECOND);
        assert(settings_seen == generation);
    }
    tire();
    request_mailbox(1);
    run(11 * SECOND);
    assert(!powered && openings == 1);
    write_settings(4, 4);
    run(SECOND);
    assert(settings_seen == 4);
}

static void endless_events_do_not_postpone_the_look(void) {
    guarded_bench();
    run(10 * SECOND);
    write_settings(1, 1);
    for (unsigned i = 0; i < 230; ++i) {
        event = true;
        run(10000);
    }
    assert(settings_seen == 1);
}

static void interrupted_look_survives_a_long_outage(void) {
    guarded_bench();
    write_settings(1, 1);
    while (!powered) pass();
    permitted = false;
    run(SECOND);
    at += UINT32_C(0x90000000);
    permitted = true;
    run(SECOND);
    assert(settings_seen == 1);
}

static void long_idle_does_not_delay_a_look(void) {
    guarded_bench();
    for (unsigned hours = 0; hours < 3; ++hours) {
        event = true;
        run(10 * SECOND);
        permitted = false;
        at += UINT32_C(0x90000000);
        permitted = true;
        write_settings(hours, 1);
        run(SECOND);
        assert(settings_seen == hours + 1);
    }
}

static void low_store_during_settings(bool commit) {
    for (unsigned passes = 0; passes < 1200; ++passes) {
        guarded_bench();
        byte_us = 200;
        commit_on_cancel = commit;
        write_settings(11, 2);
        for (unsigned i = 0; i < passes; ++i) pass();
        permitted = false;
        run(10000);
        assert(!nfc_pending() && !powered);
        unsigned before = transfers;
        run(5 * SECOND);
        assert(before == transfers);
        permitted = true;
        rest_quietly(5 * SECOND);
        assert(settings_seen == 1);
        check_status(11, OUTCOME_ACCEPTED, 0, 0);
    }
}

static void repeated_brownouts_stop(void) {
    guarded_bench();
    byte_us = 200;
    write_settings(12, 2);
    unsigned looks = 0;
    for (unsigned i = 0; i < 20000; ++i) {
        pass();
        if (powered) {
            ++looks;
            permitted = false;
            run(20000);
            permitted = true;
        }
    }
    assert(looks == 3 && settings_seen == 0);
    event = true;
    rest_quietly(20 * SECOND);
    assert(settings_seen == 1);
}

#if NFC_PROVISION
static const uint8_t factory_password[NFC_PASSWORD_BYTES];
static const uint8_t secret[NFC_PASSWORD_BYTES] = {0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88};

static bool guarded(void) {
    return registers[0] == 0xa1 && registers[5] == 0x0f && registers[6] == 5 && registers[7] == 0xff
        && registers[9] == 0xff && registers[0x0d] == 1 && registers[0x0f] == 1;
}

static void protection_needs_the_password(void) {
    init(0);
    uint8_t factory[sizeof registers];
    memcpy(factory, registers, sizeof factory);
    assert(!nfc_request_protection(0) && !nfc_pending());
    memcpy(password, secret, sizeof password);
    assert(nfc_request_protection(factory_password));
    complete();
    assert(nfc_result() == NFC_LOCKED && !nfc_protected() && control == 0);
    assert(static_writes == 0 && !memcmp(factory, registers, sizeof factory));
    assert(nfc_request_protection(secret));
    complete();
    assert(nfc_result() == NFC_OK && nfc_protected() && control == 0);
    assert(static_writes == 5 && guarded());
    assert(nfc_request_protection(secret));
    complete();
    assert(nfc_result() == NFC_OK && static_writes == 5 && writes == 0);
}

static void foreign_layout_is_kept(void) {
    static const struct { uint8_t address, value; } layouts[] = {{5, 0x10}, {7, 0x40}, {9, 0x7f}};
    for (unsigned i = 0; i < sizeof layouts / sizeof *layouts; ++i) {
        init(0);
        registers[layouts[i].address] = layouts[i].value;
        assert(nfc_request_protection(factory_password));
        complete();
        assert(nfc_result() == NFC_OCCUPIED && static_writes == 0 && control == 0);
    }
    init(0);
    field = 4;
    assert(nfc_request_protection(factory_password));
    complete();
    assert(nfc_result() == NFC_RF_ACTIVE && static_writes == 0);
}

static void stuck_register_is_an_error(void) {
    init(0);
    stuck_register = true;
    assert(nfc_request_protection(factory_password));
    complete();
    assert(nfc_result() == NFC_IO_ERROR && static_writes == 1 && control == 0);
}

static void low_store_during_protection(bool commit) {
    for (unsigned passes = 0; passes < 1500; ++passes) {
        init(0);
        byte_us = 200;
        commit_on_cancel = commit;
        permitted = false;
        assert(nfc_request_protection(factory_password));
        for (unsigned i = 0; i < passes && nfc_pending(); ++i) {
            at = nfc_service(at);
        }
        if (nfc_pending()) nfc_cancel_low_power(at);
        for (unsigned i = 0; nfc_pending() && i < 2000; ++i) at = nfc_service(at);
        assert(!nfc_pending() && !powered && control == 0);
        at += SECOND;
        assert(nfc_request_protection(factory_password));
        complete();
        assert(nfc_result() == NFC_OK && guarded());
    }
}

static void protection_scenarios(void) {
    protection_needs_the_password();
    foreign_layout_is_kept();
    stuck_register_is_an_error();
    low_store_during_protection(false);
    low_store_during_protection(true);
}
#else
static void protection_scenarios(void) {}
#endif

static void settings_scenarios(void) {
    check_vectors();
    settings_are_applied_once();
    settings_written_while_unpowered();
    refused_settings_are_reported();
    corrupt_settings_are_ignored();
    torn_settings_are_never_applied();
    slow_phone_gets_one_look();
    open_tag_is_reported_and_refused();
    strangers_cannot_write();
    status_write_is_retried();
    failed_status_write_does_not_repeat_the_settings();
    damaged_status_is_not_believed();
    zero_key_is_still_news();
    late_answer_is_still_written_back();
    unanswered_settings_are_offered_again();
    silent_application_is_bounded();
}

static void mailbox_scenarios(void) {
    firmware_blocks_are_answered();
    malformed_messages_are_refused();
    mailbox_needs_a_fresh_request();
    generation_zero_opens_the_mailbox();
    resumed_session_ends_for_good();
    open_tag_never_opens_the_mailbox();
    lost_message_is_repeated();
    low_store_while_opening_the_mailbox();
    unexplained_events_do_not_hold_the_session();
    phone_may_close_the_mailbox();
    silent_application_means_busy();
}

static void supply_and_radio_scenarios(void) {
    busy_radio_is_waited_for();
    absent_tag_is_left_alone();
    events_without_news_are_rationed();
    news_restores_a_quick_response();
    endless_events_do_not_postpone_the_look();
    interrupted_look_survives_a_long_outage();
    long_idle_does_not_delay_a_look();
    low_store_during_settings(false);
    low_store_during_settings(true);
    repeated_brownouts_stop();
}

int main(void) {
    provision_and_read();
    leave_existing_data_alone();
    recover_incomplete_write();
    cancellation_and_timeout();
    puts("NFC provisioning, Type 5 readback, RF arbitration and recovery passed");
    settings_scenarios();
    puts("NFC settings record: applied once, torn and corrupt records ignored, outcome written back");
    mailbox_scenarios();
    puts("NFC mailbox: blocks answered, malformed messages refused, session resumed after power loss");
    supply_and_radio_scenarios();
    protection_scenarios();
    puts("NFC absent tag, busy radio, low STORE and tag protection passed");
    return 0;
}
