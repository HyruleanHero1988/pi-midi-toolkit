/* SPDX-License-Identifier: Apache-2.0 OR GPL-3.0-only
 * Thin FFI around Clipper fm6_core.c (msfa / Dexed).
 */
#pragma once
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

size_t clipper_fm6_note_sizeof(void);
size_t clipper_fm6_lfo_sizeof(void);

void clipper_fm6_unpack(const uint8_t *packed128, uint8_t *out155);

void clipper_fm6_note_init(uint8_t *note, const uint8_t *patch155, int32_t midinote, int32_t vel, int fresh);
void clipper_fm6_note_key(uint8_t *note, const uint8_t *patch155, int down);
int clipper_fm6_note_done(const uint8_t *note, const uint8_t *patch155, uint32_t alg);

/* Render one CTL=32 block into out_q24[32]. Returns 0 if silent. */
int clipper_fm6_note_compute_block(
    uint8_t *note,
    const uint8_t *patch155,
    int32_t *out_q24,
    int32_t lfo_val,
    int32_t lfo_delay,
    int32_t pitch16,
    int32_t fine,
    uint32_t alg,
    int32_t fb,
    const int32_t dt[6],
    int32_t modlvl);

void clipper_fm6_lfo_reset(uint8_t *lfo, const uint8_t *patch155);
int32_t clipper_fm6_lfo_sample(uint8_t *lfo);
int32_t clipper_fm6_lfo_delay_ramp(uint8_t *lfo);
void clipper_fm6_lfo_key(uint8_t *lfo);

void clipper_fm6_spread(uint8_t *note, uint32_t r, int32_t pitch16, int32_t fine, int32_t trnsp);

uint32_t clipper_fm6_nfactory(void);
const uint8_t *clipper_fm6_factory_packed(uint32_t i);

#ifdef __cplusplus
}
#endif
