# Passive NFC device information

The NFC option publishes a single NFC Forum Type 5 NDEF Text record, for example `OXIDALI DB4B UID=0123456789ABCDEF00A1B2C3`. It identifies the board design and contains all three 32-bit MCU UID words in order. The UID is public device information. The text lives in the tag's EEPROM, so a compatible phone powers the tag from its RF field and can read it with the DALI supply and debugger disconnected. [ST25DV64KC datasheet](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf) · [ST AN4911 NDEF layout](https://www.st.com/resource/en/application_note/an4911-ndef-management-with-st25dvi2c-and-st25tv-products-stmicroelectronics.pdf)

The sections below cover the bench images, which only read or provision the text. The `device` image built with `DB4B_NFC=1` also takes settings and firmware from a phone, as [Phone access to the device image](#phone-access-to-the-device-image) describes.

## Provision once and read from a phone

1. On the qualified isolated bench, fit the NFC BOM option and a tuned external coil to J5. Keep phones and other RF readers away during provisioning.
2. Build the deliberate provisioning image and the normal image from this directory. Use the bench's reserved DALI address in place of 7 if needed. The provisioning image requests the write once after one second of permitted STORE voltage and a valid clock reference. Inspect `db4b_status.nfc_result` over SWD. `NFC_OK` confirms the record, and running the same provisioning image again checks the existing record without another EEPROM write. `NFC_OCCUPIED` or `NFC_FORMAT` preserves a different or unsupported record. An opted-in run can be retried with a stable supply and no RF field after an I²C or low-power failure.
3. After provisioning, use the normal image for operation. Disconnect the isolated DALI supply and the debugger. Use an ISO/IEC 15693 and NFC Type 5 capable phone with an NDEF-reading app such as ST25 NFC Tap, then verify the displayed text against the MCU UID. Plain NDEF Text may require opening the app and starting a tag scan. Verify the final enclosure and phone position. [ST Android app](https://www.st.com/en/embedded-software/stsw-st25001.html) · [ST iOS app](https://www.st.com/en/embedded-software/stsw-st25ios001.html)

```sh
NFC_PROVISION=1 sh build.sh /tmp/db4b-nfc-provision 7
sh build.sh /tmp/db4b-normal 7
```

The default build leaves PB8 low. Without `NFC_PASSWORD` the bench images leave the factory tag's RF access configuration unchanged and never act on phone input. Treat data read from the tag as untrusted identification text.

## Pinout and power

| Board | U9 | Use |
| --- | --- | --- |
| U8 PB8, pin 45 | Pin 8 VCC | Switched NFC_PWR with local C31 at 100 nF |
| U8 PB6, pin 42 | Pin 6 SCL | I²C1 AF1, open drain, R26 4.7 kΩ to NFC_PWR |
| U8 PB7, pin 43 | Pin 5 SDA | I²C1 AF1, open drain, R25 4.7 kΩ to NFC_PWR |
| U8 PB5, pin 41 | Pin 7 GPO | Open drain, R27 100 kΩ to 3V3. PB5 is an input. Only the `device` image takes its falling edge as an interrupt |
| J5 pins 1 and 2 | Pins 2 and 3 AC0 and AC1 | External differential loop, optional C30 across the two pins |
| Local GND | Pin 4 VSS | Bus-referenced ground |
| Unconnected | Pin 1 V_EH | Energy-harvesting output unused |

The ST25DV64KC-IE6S3 is the SO8N open-drain GPO variant. Phone-only reading can work with U9 VCC off. GPO may signal RF events when the pull-up is powered. It provides no guaranteed MCU wake source with the entire board unpowered. PB6 and PB7 return to high impedance before PB8 is set low. Hardware I²C1 uses the 2.097 MHz MSI-derived APB1 clock and a nominal clock near 50 kHz. Verify SCL/SDA levels, setup and rise times with the actual rail, traces and silicon. [U9 signal and supply behavior, datasheet §§1–3 and 5.4.3](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf#page=4) · [STM32L071 pinout and alternate functions](https://www.st.com/resource/en/datasheet/stm32l071cb.pdf#page=50)

U9's I²C table gives a 3.3 V supply-current maximum up to 260 µA for reads at 1 MHz and up to 110 µA in standby over the highest listed temperature range. One 4.7 kΩ line can draw about 0.70 mA low, or 1.40 mA with both low. An asserted GPO adds about 33 µA. These estimates exclude EEPROM programming transients, the MCU and C31 turn-on. Keep provisioning a deliberate short operation. Measure STORE, 3V3, PB8 current and U9 VCC through boot, the full EEPROM write and a DALI interruption. The published operating voltage is 1.8–5.5 V. The U9 datasheet limits its VCC rise to 1 V/µs, and the direct GPIO with 100 nF lacks a guaranteed rise or inrush specification. The firmware uses GPIO low-speed mode, holds VCC low for 2 ms before each start for the ST power-reset erratum, and waits another 2 ms after asserting power before I²C access. Qualify the existing PB8 supply or use a controlled-rise load switch on a revised PCB. [U9 VCC ramp and current tables](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf#page=9) · [ST ES0617 VCC reset erratum](https://www.st.com/resource/en/errata_sheet/es0617-st25dv04kc-st25dv16kc-and-st25dv64kc-device-limitations-stmicroelectronics.pdf#page=3) · [Example controlled-rise switch](https://www.ti.com/product/TPS22918)

## EEPROM consistency and timing

The driver uses the factory 7-bit I²C address 0x53 and 16-bit EEPROM addresses. It issues ordinary reads with a repeated START. The application calls `nfc_service` in the foreground with DALI interrupts enabled. Each service advances one bounded I²C state and returns the next deadline. When `nfc_pending()` is false, NFC requires zero extra wakeups. If STORE permission is lost during provisioning, the cancellation path requests no further EEPROM writes and gives any write in flight a short settling interval before releasing RF and powering the tag down.

The write session checks for an active phone field and temporarily places RF into sleep using the volatile RF management register. It starts with an empty NDEF TLV, writes the four-byte capability container with its magic byte last, and writes the payload and terminator in chunks within 16-byte EEPROM rows. The chip gets 6 ms programming time between writes. After comparing the payload readback, the firmware publishes it by committing the one-byte TLV length. It verifies the committed header before restoring the RF setting. An interruption before publication can leave an empty record, and a later deliberate provisioning run can finish it. An occupied tag with a different valid record is preserved. A sudden voltage collapse during EEPROM programming still needs a physical test. If an active phone field remains during a failed transaction and RF stays asleep, remove the reader field and cycle U9 power before retrying. [ST25DV EEPROM addressing, arbitration and dynamic RF control](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf#page=28)

The 64 Kbit part retains the limited NDEF area. The host test models 8192 bytes and rejects data accesses beyond byte 507. Confirm phone discovery with this exact tag and coil. The capability container uses the Type 5 length field `0x3F` to describe 504 bytes after the container. The implementation writes one short English ASCII Text record of at most 55 characters. It recognizes the supported short Text record on an explicit I²C read. Host tests exercise the emitted bytes, readback, repeat provisioning, foreign content preservation, RF-field rejection, interrupted provisioning, I²C timeout and power cancellation. The bench images use neither the RF mailbox nor remote configuration. Energy harvesting is unused.

## Phone access to the device image

The tag needs two provisioning steps before a phone may change anything.

1. Run the provisioning image with `NFC_PROVISION=1 NFC_PASSWORD=<16 hexadecimal digits>`. After the text it opens an I²C configuration session with that password, which is all zeros on a factory tag. It ends area 1 behind the text, allows RF writes to area 2 only after RF password 1, enables the mailbox and the GPO events, and locks the configuration against RF. `NFC_LOCKED` means a wrong password. `NFC_OCCUPIED` means a foreign area layout, which stays as it is.
2. Set RF password 1 over RF with a phone. It is also all zeros on a factory tag, and I²C cannot change it. Until this is done anybody with the factory password can write the settings.

The `device` image reads the configuration and refuses settings and update requests from a tag that lacks step 1. It cannot detect a missing step 2. The mailbox has no password of its own and opens only after a request in area 2. An image is not signed: the CRCs and the version fields find damage and a wrong product, not a stranger. Whoever knows RF password 1, holds a phone at an open mailbox or sends frames on the bus can replace the firmware.

| Address | Record | Written by | Content |
| --- | --- | --- | --- |
| `0x0000` | NDEF text | Provisioning | Device information |
| `0x0200` | `DB4S`, 236 bytes | Phone | The settings bytes of bank 2, `0x10`–`0xFB` |
| `0x0300` | `DB4U`, empty | Phone | Opens the mailbox for an update |
| `0x0310` | `DB4R` | Button | What became of the last request |

A phone record has four magic bytes, version 1, the body length, a two-byte generation, the body and a CRC-16 over everything before it. A new generation marks a new request. `DB4R` holds the last settings generation at offset 6, the last request generation at 10 and their verdicts at 12 and 13: 0 none, 1 accepted, 2 refused, 3 unprotected tag. Bit 7 of the second verdict tells that the tag is protected. Accepted settings are already in the button's EEPROM.

The mailbox carries one message at a time. Block 0 of Part 105 has 61 bytes and a data block 145:

| Message | Bytes |
| --- | --- |
| Block | `01`, block number in three bytes, 61 or 145 bytes |
| Install | `02` |
| Query | `03` |
| Reply | Opcode with bit 7 set, outcome, block number in three bytes |

The outcomes are 1 accepted, 2 refused, 3 busy and 4 complete. On busy the phone repeats the message. An install starts the same check as over DALI, and the phone asks until the reply is complete or refused. The button then waits up to a second for the phone to read that reply before it restarts.

One transfer runs at a time: blocks from a phone are refused while a controller sends an update, and `START FW TRANSFER` ends a transfer from a phone.

## External coil

Connect the two coil wires across AC0 and AC1 on J5 and leave C30 empty for initial tuning. The nominal 28.5 pF internal capacitance gives `L = 1/((2π × 13.56 MHz)² × C)` or about 4.83 µH with no external capacitance. The datasheet's 26.5–30.5 pF tuning range gives approximately 5.20–4.52 µH before parasitics. A 3–5 pF parasitic allowance at nominal capacitance gives about 4.37–4.11 µH, a starting range for loop selection. Measure resonance and loaded Q with the actual leads, faceplate, surrounding metalwork and C30. A parallel C30 lowers the resonant frequency of a given loop. Confirm passive reads with the unpowered assembled board on representative phones. The coil and its leads share the non-isolated board domain and must remain behind the verified enclosure. [U9 RF operating conditions and tuning capacitance](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf#page=148) · [ST AN2972 external loop design](https://www.st.com/resource/en/application_note/an2972-how-to-design-an-antenna-for-dynamic-nfc-tags-stmicroelectronics.pdf)

## Verification

```sh
sh test.sh
clang -std=c11 -g -O1 -Wall -Wextra -Werror -fsanitize=address,undefined \
  nfc_test.c nfc.c -o /tmp/db4b-nfc-test
/tmp/db4b-nfc-test
```

The host NFC tests passed and both Cortex-M0+ images linked. The software checks use a mock EEPROM and tag register model. A separate STM32 register mock verifies the GPIO modes, I²C repeated START, TX/RX byte sequencing and NACK cleanup. Physical NFC coverage, RF wake, I²C wiring margins and power integrity remain bench checks. No board was programmed.

The 64 Kbit SO8N part shares the register map and 28.5 pF tuning option with the 4 Kbit variant in the [ST ordering table](https://www.st.com/resource/en/datasheet/st25dv04kc.pdf#page=159). Existing tags with a different capability container must not be overwritten automatically. Confirm RF discovery with reader applications and verify the field-powered record after a complete power cycle.
