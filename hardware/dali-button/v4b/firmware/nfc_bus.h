#ifndef DB4B_NFC_BUS_H
#define DB4B_NFC_BUS_H

#include "nfc.h"

typedef struct {
    uint16_t address;
    uint8_t count;
    bool read;
    uint8_t *data;
} NfcIo;

typedef enum { NFC_IO_BUSY, NFC_IO_OK, NFC_IO_FAILED } NfcIoResult;

void nfc_bus_init(void);
void nfc_bus_power(bool on);
void nfc_bus_cancel(void);
bool nfc_bus_start(const NfcIo *io);
NfcIoResult nfc_bus_step(void);

#endif
