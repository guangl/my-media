// Handle Whisper's unmasked 64-wide heads in small blocks. Each query still visits
// keys in order, rounding the running sum to half after each scale and add.
static void ggml_whisper_attention(const ggml_tensor * q, const ggml_tensor * k, const ggml_tensor * v,
                                   ggml_tensor * dst, float scale, int ir0, int ir1) {
    static_assert(GGML_F16_ARR == 4 && GGML_F16_EPR == 8, "expected the AVX2 reduction order");
    constexpr int rows = 16;
    constexpr int keys = 24;
    const int n = (int)q->ne[1];
    for (int ir = ir0; ir < ir1;) {
        const int head = ir / n;
        const int offset = ir % n;
        const int count = std::min(rows, std::min(ir1 - ir, n - offset));
        __m256 query[rows][8];
        __m128i acc[rows][8] = {};
        float maxs[rows], sums[rows] = {};
        for (int r = 0; r < count; ++r) {
            maxs[r] = -INFINITY;
            const float * src =
                (const float *)((const char *)q->data + head * q->nb[2] + (offset + r) * q->nb[1]);
            ggml_fp16_t tmp[64];
            ggml_cpu_fp32_to_fp16(src, tmp, 64);
            for (int d = 0; d < 8; ++d) {
                query[r][d] = GGML_F16_VEC_LOAD(tmp + 8 * d, d);
            }
        }

        // Convert the shared keys and values once for adjacent queries in
        // this head. Scratch storage is local to this thread and this call.
        for (int64_t first = 0; first < k->ne[1]; first += keys) {
            const int size = (int)std::min<int64_t>(keys, k->ne[1] - first);
            __m256 key[keys][8], value[keys][8];
            for (int i = 0; i < size; ++i) {
                const char * kp = (const char *)k->data + head * k->nb[2] + (first + i) * k->nb[1];
                const char * vp = (const char *)v->data + head * v->nb[2] + (first + i) * v->nb[1];
                for (int d = 0; d < 8; ++d) {
                    key[i][d] = GGML_F16_VEC_LOAD((const ggml_fp16_t *)kp + 8 * d, d);
                    value[i][d] = GGML_F16_VEC_LOAD((const ggml_fp16_t *)vp + 8 * d, d);
                }
            }
            for (int r = 0; r < count; ++r) {
                float scores[keys], rescale[keys], weights[keys];
                for (int i = 0; i < size; ++i) {
                    __m256 sum[4] = {};
                    for (int d = 0; d < 8; ++d) {
                        sum[d % 4] = GGML_F16_VEC_FMA(sum[d % 4], key[i][d], query[r][d]);
                    }
                    GGML_F16_VEC_REDUCE(scores[i], sum);
                }
                for (int i = 0; i < size; ++i) {
                    const float s = scores[i] * scale;
                    if (s > maxs[r]) {
                        rescale[i] = expf(maxs[r] - s);
                        weights[i] = 1.0f;
                        maxs[r] = s;
                    } else {
                        rescale[i] = 1.0f;
                        weights[i] = expf(s - maxs[r]);
                    }
                    sums[r] = sums[r] * rescale[i] + weights[i];
                }
                // Do not combine the rescale and the add. The original online
                // softmax rounds the accumulator to FP16 between them.
                for (int i = 0; i < size; ++i) {
                    if (rescale[i] != 1.0f) {
                        const __m256 m = _mm256_set1_ps(rescale[i]);
                        for (int d = 0; d < 8; ++d) {
                            acc[r][d] = _mm256_cvtps_ph(_mm256_mul_ps(_mm256_cvtph_ps(acc[r][d]), m), 0);
                        }
                    }
                    const __m256 w = _mm256_set1_ps(weights[i]);
                    for (int d = 0; d < 8; ++d) {
                        acc[r][d] =
                            _mm256_cvtps_ph(_mm256_fmadd_ps(value[i][d], w, _mm256_cvtph_ps(acc[r][d])), 0);
                    }
                }
            }
        }
        for (int r = 0; r < count; ++r) {
            const __m256 inv = _mm256_set1_ps(sums[r] == 0 ? 0 : 1.0f / sums[r]);
            float * out = (float *)((char *)dst->data + head * dst->nb[1] + (offset + r) * dst->nb[2]);
            for (int d = 0; d < 8; ++d) {
                _mm256_storeu_ps(out + 8 * d, _mm256_mul_ps(_mm256_cvtph_ps(acc[r][d]), inv));
            }
        }
        ir += count;
    }
}
