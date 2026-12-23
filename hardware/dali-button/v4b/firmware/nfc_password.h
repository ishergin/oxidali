#ifndef DB4B_NFC_PASSWORD_H
#define DB4B_NFC_PASSWORD_H

#include "nfc.h"

#ifdef NFC_PASSWORD
#define NFC_PASSWORD_BYTE(index) (uint8_t)((uint64_t)(NFC_PASSWORD) >> (56 - 8 * (index)))
static const uint8_t nfc_password[NFC_PASSWORD_BYTES] = {
    NFC_PASSWORD_BYTE(0), NFC_PASSWORD_BYTE(1), NFC_PASSWORD_BYTE(2), NFC_PASSWORD_BYTE(3),
    NFC_PASSWORD_BYTE(4), NFC_PASSWORD_BYTE(5), NFC_PASSWORD_BYTE(6), NFC_PASSWORD_BYTE(7)
};
#define NFC_BUILD_PASSWORD nfc_password
#else
#define NFC_BUILD_PASSWORD ((const uint8_t *)0)
#endif

#endif
