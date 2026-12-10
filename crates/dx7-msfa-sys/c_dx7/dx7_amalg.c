/* SPDX-License-Identifier: Apache-2.0
 * Amalgamation: Clipper dx7_core.c + tables + thin FFI for PiDI.
 */
#include <stdint.h>
#include <stddef.h>
#include <string.h>

#define CTL 32

#include "sine_q15.h"
#include "dx7_tables.h"
#include "dx7_factory.h"

/* dx7_core.c is written to be #included into eng_fm6.c */
#include "dx7_core.c"

#include "dx7_api.h"

/* ---- unpack (from eng_fm6.c) ---- */
static uint32_t dx7_max_byte(uint32_t i)
{
    static const uint8_t OPMAX[21] = {99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 3, 3, 7, 3, 7, 99, 1, 31, 99, 14};
    static const uint8_t VMAX[19] = {99, 99, 99, 99, 99, 99, 99, 99, 31, 7, 1, 99, 99, 99, 99, 1, 5, 7, 48};
    if (i < 126u)
        return OPMAX[i % 21u];
    if (i < FP_NAME)
        return VMAX[i - 126u];
    return 126u;
}

static void dx7_sanitize_api(uint8_t *v)
{
    uint32_t i;
    for (i = 0; i < FP_SIZE; i++) {
        if (i >= FP_NAME)
            v[i] = v[i] < 32u || v[i] > 126u ? ' ' : v[i];
        else if (v[i] > dx7_max_byte(i))
            v[i] = (uint8_t)dx7_max_byte(i);
    }
    v[FP_SIZE] = 0;
}

void pidi_dx7_unpack(const uint8_t *b, uint8_t *v)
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
    dx7_sanitize_api(v);
}

size_t pidi_dx7_note_sizeof(void) { return sizeof(dx7_note_t); }
size_t pidi_dx7_lfo_sizeof(void) { return sizeof(dx7_lfo_t); }

void pidi_dx7_note_init(uint8_t *note, const uint8_t *patch155, int32_t midinote, int32_t vel, int fresh)
{
    dx7_note_init((dx7_note_t *)note, patch155, midinote, vel, fresh);
}

void pidi_dx7_note_key(uint8_t *note, const uint8_t *patch155, int down)
{
    dx7_note_key((dx7_note_t *)note, patch155, down);
}

int pidi_dx7_note_done(const uint8_t *note, const uint8_t *patch155, uint32_t alg)
{
    return dx7_note_done((const dx7_note_t *)note, patch155, alg);
}

int pidi_dx7_note_compute_block(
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
    static int32_t bus_pair[2][DX7_N];
    int32_t lf = dx7_note_logfreq(pitch16, fine);
    int32_t zero_dt[6] = {0, 0, 0, 0, 0, 0};
    const int32_t *d = dt ? dt : zero_dt;
    return dx7_note_compute(
        (dx7_note_t *)note, patch155, out_q24, bus_pair, lfo_val, lfo_delay, lf, alg, fb, d, modlvl);
}

void pidi_dx7_lfo_reset(uint8_t *lfo, const uint8_t *patch155)
{
    dx7_lfo_reset((dx7_lfo_t *)lfo, patch155);
}

int32_t pidi_dx7_lfo_sample(uint8_t *lfo) { return dx7_lfo_sample((dx7_lfo_t *)lfo); }
int32_t pidi_dx7_lfo_delay_ramp(uint8_t *lfo) { return dx7_lfo_delay((dx7_lfo_t *)lfo); }
void pidi_dx7_lfo_key(uint8_t *lfo) { dx7_lfo_key((dx7_lfo_t *)lfo); }

void pidi_dx7_spread(uint8_t *note, uint32_t r, int32_t pitch16, int32_t fine, int32_t trnsp)
{
    dx7_note_t *nt = (dx7_note_t *)note;
    int32_t lf = dx7_note_logfreq(pitch16 + (trnsp - 24) * 16, fine);
    int32_t f0 = dx7_freq(lf);
    uint32_t k;
    if (f0 <= 0)
        return;
    for (k = 0; k < 6u; k++) {
        int32_t f = dx7_freq((nt->fixed >> k) & 1u ? nt->base[k] : lf + nt->base[k]);
        nt->op[k].phase += (int32_t)((int64_t)(int32_t)r * f / f0);
    }
}

uint32_t pidi_dx7_nfactory(void) { return DX7_NFACTORY; }
const uint8_t *pidi_dx7_factory_packed(uint32_t i)
{
    if (i >= DX7_NFACTORY)
        i = 0;
    return DX7_FACTORY[i];
}
