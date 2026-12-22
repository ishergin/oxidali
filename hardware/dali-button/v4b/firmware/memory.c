#include <stdint.h>
#include <stddef.h>

extern uint32_t bss_start[], bss_end[];

void clear_bss(void) {
    for (uint32_t *word = bss_start; word < bss_end; ++word) *word = 0;
}

#if !DB4B_DEVICE_PROFILE
void __aeabi_memclr(void *dst, size_t bytes) {
    uint8_t *out = dst;
    for (; bytes; --bytes) *out++ = 0;
}

void __aeabi_memclr4(void *dst, size_t bytes) {
    uint32_t *words = dst;
    for (; bytes >= sizeof(*words); bytes -= sizeof(*words)) *words++ = 0;
    uint8_t *tail = (uint8_t *)words;
    for (; bytes; --bytes) *tail++ = 0;
}

void __aeabi_memcpy(void *dst, const void *src, size_t bytes) {
    uint8_t *out = dst;
    const uint8_t *in = src;
    for (; bytes; --bytes) *out++ = *in++;
}

void __aeabi_memcpy4(void *dst, const void *src, size_t bytes) {
    uint32_t *out = dst;
    const uint32_t *in = src;
    for (; bytes >= sizeof(*out); bytes -= sizeof(*out)) *out++ = *in++;
    uint8_t *tail = (uint8_t *)out;
    const uint8_t *rest = (const uint8_t *)in;
    for (; bytes; --bytes) *tail++ = *rest++;
}


uint32_t __aeabi_uidiv(uint32_t numerator, uint32_t denominator) {
    if (!denominator) return UINT32_MAX;
    uint32_t quotient = 0, place = 1;
    while (denominator < (UINT32_C(1) << 31) && denominator < numerator) {
        denominator <<= 1;
        place <<= 1;
    }
    while (place) {
        if (numerator >= denominator) {
            numerator -= denominator;
            quotient |= place;
        }
        denominator >>= 1;
        place >>= 1;
    }
    return quotient;
}
#endif
