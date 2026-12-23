#ifndef DB4B_NFC_H
#define DB4B_NFC_H

#include <stdbool.h>
#include <stdint.h>

enum { NFC_SETTINGS_BYTES = 116, NFC_PASSWORD_BYTES = 8 };

typedef enum {
    NFC_IDLE, NFC_BUSY, NFC_OK, NFC_EMPTY, NFC_FORMAT, NFC_RF_ACTIVE,
    NFC_IO_ERROR, NFC_OCCUPIED, NFC_POWER_LOW, NFC_LOCKED
} NfcResult;

typedef enum { NFC_SEND_BLOCK = 1, NFC_INSTALL, NFC_QUERY } NfcOpcode;
typedef enum { NFC_ANSWER_ACCEPTED = 1, NFC_ANSWER_REFUSED, NFC_ANSWER_BUSY, NFC_ANSWER_COMPLETE } NfcOutcome;

typedef struct {
    NfcOpcode opcode;
    uint8_t length;
    uint32_t number;
    const uint8_t *bytes;
} NfcMessage;

void nfc_init(void);
void nfc_arrival_irq(void);
bool nfc_pending(void);
uint32_t nfc_watch(uint32_t now_us);
uint32_t nfc_service(uint32_t now_us);
void nfc_cancel_low_power(uint32_t now_us);
bool nfc_request_read(void);
bool nfc_request_text(const char *text);
bool nfc_request_device_info(uint32_t uid0, uint32_t uid1, uint32_t uid2);
bool nfc_request_protection(const uint8_t password[NFC_PASSWORD_BYTES]);
NfcResult nfc_result(void);
const char *nfc_text(void);
bool nfc_protected(void);
bool nfc_offers(void);
const uint8_t *nfc_take_settings(void);
void nfc_settings_outcome(bool accepted);
bool nfc_take_message(NfcMessage *out);
void nfc_message_outcome(NfcOutcome outcome);

#endif
