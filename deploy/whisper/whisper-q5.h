// Included by ggml-cpu/arch/x86/quants.c after the AVX2 unpacking helpers.
static inline __m256i whisper_unpack_q5(const block_q5_1 * x) {
    return _mm256_or_si256(bytes_from_nibbles_32(x->qs),
                           _mm256_and_si256(bytes_from_bits_32(x->qh), _mm256_set1_epi8(0x10)));
}

// Specialize each group size so that each dot product has its own register.
static inline __attribute__((always_inline)) void
whisper_q5_groups(int n, int64_t rows, int groups, int count, float * GGML_RESTRICT dst, size_t dst_stride,
                  const void * GGML_RESTRICT vx, size_t bx, const void * GGML_RESTRICT vy, size_t by) {
    const int nb = n / QK5_1;
    // The 21 KiB buffer holds four groups at width 768 or one at width 3072.
    struct {
        __m256i q[5];
        float d[5], s[8];
    } y[3072 / QK5_1];
    for (int g = 0; g < groups; ++g) {
        for (int k = 0; k < nb; ++k) {
            const int a = g * nb + k;
            _mm256_storeu_ps(y[a].s, _mm256_setzero_ps());
            for (int j = 0; j < count; ++j) {
                const block_q8_1 * b = (const block_q8_1 *)((const char *)vy + (g * count + j) * by) + k;
                y[a].q[j] = _mm256_loadu_si256((const __m256i *)b->qs);
                y[a].d[j] = GGML_CPU_FP16_TO_FP32(b->d);
                y[a].s[j] = GGML_CPU_FP16_TO_FP32(b->s);
            }
        }
    }

    for (int64_t i = 0; i < rows; ++i) {
        const block_q5_1 * x = (const block_q5_1 *)((const char *)vx + i * bx);
        __m256i packed[768 / QK5_1];
        float scales[768 / QK5_1], offsets[768 / QK5_1];
        if (groups > 1) {
            for (int k = 0; k < nb; ++k) {
                packed[k] = whisper_unpack_q5(x + k);
                scales[k] = GGML_CPU_FP16_TO_FP32(x[k].d);
                offsets[k] = GGML_CPU_FP16_TO_FP32(x[k].m);
            }
        }

        // Preserve the original dot product and bias summation order. The
        // product of two finite half values is exact in single precision.
        for (int g = 0; g < groups; ++g) {
            __m256 acc[5] = {0};
            __m256 sums = _mm256_setzero_ps();
            for (int k = 0; k < nb; ++k) {
                const int a = g * nb + k;
                const __m256i qx = groups > 1 ? packed[k] : whisper_unpack_q5(x + k);
                const __m256 dx = _mm256_set1_ps(groups > 1 ? scales[k] : GGML_CPU_FP16_TO_FP32(x[k].d));
                const __m256 mx = _mm256_set1_ps(groups > 1 ? offsets[k] : GGML_CPU_FP16_TO_FP32(x[k].m));
                sums = _mm256_fmadd_ps(mx, _mm256_loadu_ps(y[a].s), sums);
                for (int j = 0; j < count; ++j) {
                    const __m256 q = mul_sum_us8_pairs_float(qx, y[a].q[j]);
                    const __m256 dy = _mm256_set1_ps(y[a].d[j]);
                    acc[j] = _mm256_fmadd_ps(q, _mm256_mul_ps(dx, dy), acc[j]);
                }
            }
            float add[8];
            _mm256_storeu_ps(add, sums);
            for (int j = 0; j < count; ++j) {
                dst[(g * count + j) * dst_stride + i] = hsum_float_8(acc[j]) + add[j];
            }
        }
    }
}

int ggml_q5_1_tile(int n, int64_t rows, int64_t cols, float * GGML_RESTRICT dst, size_t dst_stride,
                   const void * GGML_RESTRICT vx, size_t bx, const void * GGML_RESTRICT vy, size_t by) {
    assert(n <= 3072 && n % QK5_1 == 0 && cols >= 2);
    // Large encoder tiles reuse one decoded row. Smaller batches, including
    // the five default beams, need only one pass and can shrink as beams end.
    if (n <= 768 && cols >= 16) {
        whisper_q5_groups(n, rows, 4, 4, dst, dst_stride, vx, bx, vy, by);
        return 16;
    }
    if (cols == 5) {
        whisper_q5_groups(n, rows, 1, 5, dst, dst_stride, vx, bx, vy, by);
        return 5;
    }
    if (cols >= 4) {
        whisper_q5_groups(n, rows, 1, 4, dst, dst_stride, vx, bx, vy, by);
        return 4;
    }
    if (cols == 3) {
        whisper_q5_groups(n, rows, 1, 3, dst, dst_stride, vx, bx, vy, by);
        return 3;
    }
    whisper_q5_groups(n, rows, 1, 2, dst, dst_stride, vx, bx, vy, by);
    return 2;
}
