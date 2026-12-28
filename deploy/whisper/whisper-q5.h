// Included by ggml-cpu/arch/x86/quants.c after the AVX2 unpacking helpers.
void ggml_q5_1_tile(int n, int64_t rows, float * GGML_RESTRICT dst, size_t dst_stride,
                    const void * GGML_RESTRICT vx, size_t bx, const void * GGML_RESTRICT vy, size_t by) {
    const int nb = n / QK5_1;
    // Pack four activation columns once per row group. The caller bounds
    // this scratch space to 15 KiB, including float scales.
    struct {
        __m256i q[4];
        float d[4], s[4];
    } y[3072 / QK5_1];
    for (int k = 0; k < nb; ++k) {
        for (int j = 0; j < 4; ++j) {
            const block_q8_1 * b = (const block_q8_1 *)((const char *)vy + j * by) + k;
            y[k].q[j] = _mm256_loadu_si256((const __m256i *)b->qs);
            y[k].d[j] = GGML_CPU_FP16_TO_FP32(b->d);
            y[k].s[j] = GGML_CPU_FP16_TO_FP32(b->s);
        }
    }

    // Keep the original block order and per-lane dot product. The product
    // of two finite half values is exact in float, including the bias term.
    for (int64_t i = 0; i < rows; ++i) {
        const block_q5_1 * x = (const block_q5_1 *)((const char *)vx + i * bx);
        __m256 acc[4] = {0};
        __m128 sums = _mm_setzero_ps();
        for (int k = 0; k < nb; ++k) {
            const __m256 dx = _mm256_set1_ps(GGML_CPU_FP16_TO_FP32(x[k].d));
            const __m128 mx = _mm_set1_ps(GGML_CPU_FP16_TO_FP32(x[k].m));
            sums = _mm_fmadd_ps(mx, _mm_loadu_ps(y[k].s), sums);
            const __m256i qx =
                _mm256_or_si256(bytes_from_nibbles_32(x[k].qs),
                                _mm256_and_si256(bytes_from_bits_32(x[k].qh), _mm256_set1_epi8(0x10)));
            for (int j = 0; j < 4; ++j) {
                const __m256 dy = _mm256_set1_ps(y[k].d[j]);
                const __m256 q = mul_sum_us8_pairs_float(qx, y[k].q[j]);
                acc[j] = _mm256_fmadd_ps(q, _mm256_mul_ps(dx, dy), acc[j]);
            }
        }
        float add[4];
        _mm_storeu_ps(add, sums);
        for (int j = 0; j < 4; ++j) {
            dst[j * dst_stride + i] = hsum_float_8(acc[j]) + add[j];
        }
    }
}
