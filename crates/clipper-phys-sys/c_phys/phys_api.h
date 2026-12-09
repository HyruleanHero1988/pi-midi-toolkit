#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
size_t clipper_px_modal_sizeof(void);
size_t clipper_px_string_sizeof(void);
size_t clipper_px_symp_sizeof(void);
size_t clipper_px_modal_blk_sizeof(void);
size_t clipper_px_string_blk_sizeof(void);
void clipper_px_modal_reset(void *M, uint32_t seed);
void clipper_px_string_reset(void *S, uint32_t seed);
void clipper_px_symp_reset(void *Y, uint32_t seed);
void clipper_px_modal_trig(void *M);
void clipper_px_string_trig(void *S);
void clipper_px_modal_block(void *B, void *M, uint32_t f0, int32_t structure, int32_t brightness,
                            int32_t damping, int32_t accent, int32_t pos, int32_t bow);
void clipper_px_memb_block(void *B, void *M, uint32_t f0, int32_t harm, int32_t brightness,
                           int32_t damping, int32_t accent, int32_t pos, int32_t bend);
void clipper_px_modal_run(const void *B, void *M, int32_t *out, int32_t *aux, uint32_t n);
void clipper_px_string_block(void *B, void *S, uint32_t f0, int32_t structure, int32_t brightness,
                             int32_t damping, int32_t accent, int32_t bow, int32_t pos);
void clipper_px_string_excite(const void *B, void *S, int32_t *aux, uint32_t n);
void clipper_px_string_run(const void *B, void *S, const int32_t *in, int32_t *out, uint32_t n);
void clipper_px_symp_block(void *Y, const uint32_t *f, int32_t brightness, int32_t damping, int32_t amount);
void clipper_px_symp_run(void *Y, const int32_t *in, int32_t *out, uint32_t n);
int32_t clipper_px_m(int32_t a, int32_t b, int sh);
#ifdef __cplusplus
}
#endif
