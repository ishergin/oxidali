#include "nfc.h"
#include "nfc_bus.h"

#include <assert.h>
#include <stdio.h>
#include <string.h>

static uint8_t memory[512], saved[512], control, field;
static bool powered, pending, fail_payload, writes_unlocked, stall, torn_write;
static NfcIo request;
static unsigned writes, write_limit, cycle;
static uint32_t at, went_low;

void nfc_bus_init(void) {}

void nfc_bus_cancel(void) { pending = false; }

void nfc_bus_power(bool on) {
    if (on) assert(at - went_low >= 2000);
    powered = on;
    if (!on) {
        pending = false;
        went_low = at;
    }
}

bool nfc_bus_start(const NfcIo *io) {
    assert(powered && !pending && io->count);
    request = *io;
    pending = true;
    return true;
}

NfcIoResult nfc_bus_step(void) {
    assert(powered && pending);
    if (stall) return NFC_IO_BUSY;
    pending = false;
    if (request.address == 0x2002) {
        assert(request.read && request.count == 1);
        request.data[0] = (uint8_t)(8 | field);
        return NFC_IO_OK;
    }
    if (request.address == 0x2003) {
        assert(request.count == 1);
        if (request.read) request.data[0] = control;
        else control = request.data[0];
        return NFC_IO_OK;
    }
    assert(request.address + request.count <= sizeof memory);
    if (!(control & 2)) writes_unlocked |= !request.read;
    uint8_t *start = memory + request.address;
    if (request.read) memcpy(request.data, start, request.count);
    else if ((fail_payload && request.address >= 6) || writes == write_limit) {
        if (torn_write) start[0] = request.data[0];
        return NFC_IO_FAILED;
    }
    else {
        assert(request.address / 16 == (request.address + request.count - 1) / 16);
        memcpy(start, request.data, request.count);
        ++writes;
    }
    return NFC_IO_OK;
}

static void complete(void) {
    for (cycle = 0; nfc_pending() && cycle != 2500; ++cycle) {
        uint32_t next = nfc_service(at);
        assert((uint32_t)(next - at) <= 1000000);
        at = next;
    }
    assert(cycle < 2500 && !powered);
}

static void init(uint8_t erase) {
    memset(memory, erase, sizeof memory);
    powered = pending = fail_payload = writes_unlocked = stall = torn_write = false;
    control = field = 0;
    writes = 0;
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

int main(void) {
    provision_and_read();
    leave_existing_data_alone();
    recover_incomplete_write();
    cancellation_and_timeout();
    puts("NFC provisioning, Type 5 readback, RF arbitration and recovery passed");
    return 0;
}
