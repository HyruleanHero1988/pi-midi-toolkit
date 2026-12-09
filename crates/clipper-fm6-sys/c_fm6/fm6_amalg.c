/* SPDX-License-Identifier: Apache-2.0
 * Amalgamation: Clipper fm6_core.c + tables + thin FFI for PiDI.
 */
#include <stdint.h>
#include <stddef.h>
#include <string.h>

#define CTL 32

#include "sine_q15.h"
#include "fm6_tables.h"
#include "felucca_fm6.h"

/* fm6_core.c is written to be #included into eng_fm6.c */
#include "fm6_core.c"

#include "fm6_api.h"

/* ---- unpack (from eng_fm6.c) ---- */
static uint32_t fm6_max_byte(uint32_t i)
{
    static const uint8_t OPMAX[21] = {99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 3, 3, 7, 3, 7, 99, 1, 31, 99, 14};
    static const uint8_t VMAX[19] = {99, 99, 99, 99, 99, 99, 99, 99, 31, 7, 1, 99, 99, 99, 99, 1, 5, 7, 48};
    if (i < 126u)
        return OPMAX[i % 21u];
    if (i < FP_NAME)
        return VMAX[i - 126u];
    return 126u;
}

static void fm6_sanitize_api(uint8_t *v)
{
    uint32_t i;
    for (i = 0; i < FP_SIZE; i++) {
        if (i >= FP_NAME)
            v[i] = v[i] < 32u || v[i] > 126u ? ' ' : v[i];
        else if (v[i] > fm6_max_byte(i))
            v[i] = (uint8_t)fm6_max_byte(i);
    }
    v[FP_SIZE] = 0;
}

void clipper_fm6_unpack(const uint8_t *b, uint8_t *v)
{
    uint32_t k, i;
    for (k = 0; k < 6u; k++) {
        const uint8_t *o = b + k * 17u;
        uint8_t *d = v + k * FP_OP;
        for (i = 0; i < 11u; i++)
            d[i] = o[i] & 0x7Fu;
        d[FP_LC] = o[11] & 3u;
        d[FP_RC] = (o[11] >> 2) & 3u;
        d[FP_RS] = o[12] & 7u;
        d[FP_DET] = (o[12] >> 3) & 15u;
        d[FP_AMS] = o[13] & 3u;
        d[FP_KVS] = (o[13] >> 2) & 7u;
        d[FP_OL] = o[14] & 0x7Fu;
        d[FP_MODE] = o[15] & 1u;
        d[FP_FC] = (o[15] >> 1) & 31u;
        d[FP_FF] = o[16] & 0x7Fu;
    }
    for (i = 0; i < 9u; i++)
        v[FP_PR1 + i] = b[102 + i] & 0x7Fu;
    v[FP_ALG] &= 31u;
    v[FP_FB] = b[111] & 7u;
    v[FP_OKS] = (b[111] >> 3) & 1u;
    for (i = 0; i < 4u; i++)
        v[FP_LFS + i] = b[112 + i] & 0x7Fu;
    v[FP_LKS] = b[116] & 1u;
    v[FP_LFW] = (b[116] >> 1) & 7u;
    v[FP_LPMS] = (b[116] >> 4) & 7u;
    v[FP_TRNSP] = b[117] & 0x7Fu;
    for (i = 0; i < 10u; i++)
        v[FP_NAME + i] = b[118 + i] & 0x7Fu;
    fm6_sanitize_api(v);
}

size_t clipper_fm6_note_sizeof(void) { return sizeof(fm6_note_t); }
size_t clipper_fm6_lfo_sizeof(void) { return sizeof(fm6_lfo_t); }

void clipper_fm6_note_init(uint8_t *note, const uint8_t *patch155, int32_t midinote, int32_t vel, int fresh)
{
    fm6_note_init((fm6_note_t *)note, patch155, midinote, vel, fresh);
}

void clipper_fm6_note_key(uint8_t *note, const uint8_t *patch155, int down)
{
    fm6_note_key((fm6_note_t *)note, patch155, down);
}

int clipper_fm6_note_done(const uint8_t *note, const uint8_t *patch155, uint32_t alg)
{
    return fm6_note_done((const fm6_note_t *)note, patch155, alg);
}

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
    int32_t modlvl)
{
    static int32_t bus_pair[2][FM6_N];
    int32_t lf = fm6_note_logfreq(pitch16, fine);
    int32_t zero_dt[6] = {0, 0, 0, 0, 0, 0};
    const int32_t *d = dt ? dt : zero_dt;
    return fm6_note_compute(
        (fm6_note_t *)note, patch155, out_q24, bus_pair, lfo_val, lfo_delay, lf, alg, fb, d, modlvl);
}

void clipper_fm6_lfo_reset(uint8_t *lfo, const uint8_t *patch155)
{
    fm6_lfo_reset((fm6_lfo_t *)lfo, patch155);
}

int32_t clipper_fm6_lfo_sample(uint8_t *lfo) { return fm6_lfo_sample((fm6_lfo_t *)lfo); }
int32_t clipper_fm6_lfo_delay_ramp(uint8_t *lfo) { return fm6_lfo_delay((fm6_lfo_t *)lfo); }
void clipper_fm6_lfo_key(uint8_t *lfo) { fm6_lfo_key((fm6_lfo_t *)lfo); }

void clipper_fm6_spread(uint8_t *note, uint32_t r, int32_t pitch16, int32_t fine, int32_t trnsp)
{
    fm6_note_t *nt = (fm6_note_t *)note;
    int32_t lf = fm6_note_logfreq(pitch16 + (trnsp - 24) * 16, fine);
    int32_t f0 = fm6_freq(lf);
    uint32_t k;
    if (f0 <= 0)
        return;
    for (k = 0; k < 6u; k++) {
        int32_t f = fm6_freq((nt->fixed >> k) & 1u ? nt->base[k] : lf + nt->base[k]);
        nt->op[k].phase += (int32_t)((int64_t)(int32_t)r * f / f0);
    }
}

uint32_t clipper_fm6_nfactory(void) { return FM6_NFACTORY; }
const uint8_t *clipper_fm6_factory_packed(uint32_t i)
{
    if (i >= FM6_NFACTORY)
        i = 0;
    return FM6_FACTORY[i];
}
