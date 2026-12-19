#ifndef DB4B_NFC_H
#define DB4B_NFC_H

#include <stdbool.h>
#include <stdint.h>

typedef enum {
    NFC_IDLE, NFC_BUSY, NFC_OK, NFC_EMPTY, NFC_FORMAT, NFC_RF_ACTIVE,
    NFC_IO_ERROR, NFC_OCCUPIED, NFC_POWER_LOW
} NfcResult;

void nfc_init(void);
bool nfc_pending(void);
uint32_t nfc_service(uint32_t now_us);
void nfc_cancel_low_power(uint32_t now_us);
bool nfc_request_read(void);
bool nfc_request_text(const char *text);
bool nfc_request_device_info(uint32_t uid0, uint32_t uid1, uint32_t uid2);
NfcResult nfc_result(void);
const char *nfc_text(void);

#endif
