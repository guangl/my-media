// Exercise both paths in the same ggml build, including the actual CPU scheduler.
#include "ggml.h"
#include "ggml-cpu.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

static void fill(ggml_tensor * tensor) {
    std::vector<float> values(ggml_nelements(tensor));
    for (float & value : values) {
        value = (std::rand() % 8192 - 4096) / 1024.0f;
    }
    ggml_get_type_traits_cpu(tensor->type)->from_float(values.data(), tensor->data, values.size());
}

static void compare(ggml_context * ctx, ggml_tensor * actual, ggml_tensor * reference, int threads) {
    auto * graph = ggml_new_graph(ctx);
    ggml_build_forward_expand(graph, actual);
    ggml_build_forward_expand(graph, reference);
    if (ggml_graph_compute_with_ctx(ctx, graph, threads) != GGML_STATUS_SUCCESS ||
        ggml_nbytes(actual) > ggml_nbytes(reference) ||
        std::memcmp(actual->data, reference->data, ggml_nbytes(actual)) != 0) {
        std::fprintf(stderr, "%s mismatch with %d threads, output %lld x %lld x %lld\n",
                     ggml_op_name(actual->op), threads, (long long)actual->ne[0], (long long)actual->ne[1],
                     (long long)actual->ne[2]);
        std::exit(1);
    }
}

static void attention(int queries, int keys, int heads, int threads) {
    auto * ctx = ggml_init({16u << 20, nullptr, false});
    auto * q = ggml_new_tensor_3d(ctx, GGML_TYPE_F32, 64, heads, queries);
    auto * k = ggml_new_tensor_3d(ctx, GGML_TYPE_F16, 64, heads, keys);
    auto * v = ggml_new_tensor_3d(ctx, GGML_TYPE_F16, 64, heads, keys);
    fill(q);
    fill(k);
    fill(v);
    // Match Whisper's interleaved heads. A zero mask forces the original kernel.
    q = ggml_permute(ctx, q, 0, 2, 1, 3);
    k = ggml_permute(ctx, k, 0, 2, 1, 3);
    v = ggml_permute(ctx, v, 0, 2, 1, 3);
    auto * mask = ggml_new_tensor_2d(ctx, GGML_TYPE_F16, keys, queries);
    ggml_set_zero(mask);
    auto * actual = ggml_flash_attn_ext(ctx, q, k, v, nullptr, 0.125f, 0, 0);
    auto * reference = ggml_flash_attn_ext(ctx, q, k, v, mask, 0.125f, 0, 0);
    compare(ctx, actual, reference, threads);
    ggml_free(ctx);
}

static void matmul(int rows, int cols, int width, int threads, bool padded = false) {
    auto * ctx = ggml_init({16u << 20, nullptr, false});
    int stride = width + (padded ? 32 : 0);
    auto * x = ggml_new_tensor_2d(ctx, GGML_TYPE_Q5_1, stride, rows);
    auto * y = ggml_new_tensor_3d(ctx, padded ? GGML_TYPE_Q8_1 : GGML_TYPE_F32, stride, cols, 2);
    fill(x);
    fill(y);
    if (padded) {
        // Already quantized inputs can have a gap after every row or column.
        x = ggml_view_2d(ctx, x, width, rows, x->nb[1], 0);
        y = ggml_view_3d(ctx, y, width, cols, 2, y->nb[1], y->nb[2], 0);
    }
    // Broadcasting x over two matrices takes the generic path. Compare its
    // first result with a view of exactly the same input columns.
    auto * first = ggml_view_2d(ctx, y, width, cols, y->nb[1], 0);
    compare(ctx, ggml_mul_mat(ctx, x, first), ggml_mul_mat(ctx, x, y), threads);
    ggml_free(ctx);
}

int main() {
    ggml_cpu_init();
    for (int threads : {1, 4}) {
        for (int n : {1, 2, 3, 4, 5, 7, 13, 15, 16, 17, 23, 24, 25, 32, 33, 65}) {
            attention(n, 3 * n + 1, 3, threads);
            matmul(n + 15, n, n % 2 ? 768 : 3072, threads);
        }
    }
    // Decoder batches lose beams as sequences end. Encoder tiles can
    // reuse a row across 16 columns when the inner width is at most 768.
    for (int n : {2, 3, 4, 5, 6, 9, 16, 17, 21, 32, 37}) {
        matmul(17, n, 768, 1, true);
        matmul(41, n, 800, 4, true);
        matmul(23, n, 3072, 2, true);
    }
    for (int n : {1, 2, 3, 4, 5, 16, 17}) {
        attention(n, 1536, 12, 4);
    }
    attention(5, 1536, 12, 2);
    matmul(37, 21, 768, 2, true);
    matmul(17, 19, 32, 3);
    matmul(17, 19, 3200, 3);
}
