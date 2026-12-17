// Fixed-input CPU counterfactual. Change only the first QSA layer's K/V
// before F16 storage. All other layers use the same llama.cpp CPU path.
#include "ggml-backend.h"
#include "llama.h"
#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <map>
#include <set>
#include <string>
#include <vector>

constexpr int N = 4096;
using Vec = std::vector<float>;
using Ids = std::vector<int32_t>;
static void check(bool ok, const char *why) {
    if (!ok) {
        std::cerr << why << std::endl;
        std::abort();
    }
}

struct Trial {
    std::string mode;
    std::map<std::string, Vec> x;
    std::map<std::string, Ids> ids;
    Vec logits;
};

static void write_q8(Vec &x, bool revised) {
    for (size_t j = 0; j < x.size(); j += 32) {
        float peak = 0;
        for (int i = 0; i < 32; ++i)
            peak = std::max(peak, std::abs(x[j + i]));
        float d = peak / 127.f;
        float stored = ggml_fp16_to_fp32(ggml_fp32_to_fp16(d));
        float unit = revised ? stored : d;
        float inv = unit == 0 ? 0 : 1.f / unit;
        for (int i = 0; i < 32; ++i) {
            float y = x[j + i] * inv;
            float q = revised ? std::clamp(std::nearbyint(y), -127.f, 127.f)
                              : std::copysign(std::floor(std::abs(y) + 0.5f), y);
            x[j + i] = q * stored;
        }
    }
}

static bool observe(ggml_tensor *t, bool ask, void *ptr) {
    auto &run = *static_cast<Trial *>(ptr);
    std::string name = t->name;
    bool cell = (name == "Kcur-3" || name == "Vcur-3") && t->ne[0] == 256;
    bool activ = name == "attn_pregate-3" || name == "ffn_moe_logits-3";
    static const std::set<std::string> track = {
        "indexer_top_k-3",  "indexer_top_k-7", "indexer_top_k-15",
        "indexer_top_k-39", "ffn_moe_topk-3",  "ffn_moe_topk-4",
        "ffn_moe_topk-7",   "ffn_moe_topk-15", "ffn_moe_topk-31"};
    if (!cell && !activ && !track.count(name))
        return false;
    if (ask)
        return true;
    if (cell || activ) {
        check(t->type == GGML_TYPE_F32 && ggml_is_contiguous(t), "expected dense F32");
        auto &x = run.x[name];
        check(x.empty(), "duplicate tensor");
        x.resize(ggml_nelements(t));
        ggml_backend_tensor_get(t, x.data(), 0, x.size() * 4);
        if (cell) {
            check(x.size() == N * 512, "unexpected K/V size");
            Vec y = x;
            write_q8(y, run.mode.find(name[0]) != std::string::npos);
            ggml_backend_tensor_set(t, y.data(), 0, y.size() * 4);
        }
    } else {
        const int width = name[0] == 'i' ? 512 : 8;
        check(t->type == GGML_TYPE_I32 && t->ne[0] == width && t->ne[1] == N && t->nb[0] == 4,
              "expected expert or block IDs");
        auto &ids = run.ids[name];
        check(ids.empty(), "duplicate IDs");
        ids.resize(N * width);
        for (int j = 0; j < N; ++j) {
            auto out = ids.begin() + j * width;
            ggml_backend_tensor_get(t, &*out, j * t->nb[1], width * 4);
            std::sort(out, out + width);
        }
    }
    return true;
}

static double lse(const float *z, int n) {
    double max = *std::max_element(z, z + n);
    double sum = 0;
    for (int j = 0; j < n; ++j)
        sum += std::exp(z[j] - max);
    return max + std::log(sum);
}

static void compare(const Trial &a, const Trial &b, int vocab, std::ofstream &detail) {
    if (a.mode == b.mode) {
        check(a.logits == b.logits && a.x == b.x && a.ids == b.ids, "replay drift");
    }
    std::cout << b.mode << " compared to " << a.mode << std::endl;
    for (auto &[key, x] : a.x) {
        auto &y = b.x.at(key);
        check(x.size() == y.size(), "tensor size changed");
        double err = 0, base = 0;
        size_t first = x.size();
        for (size_t i = 0; i < x.size(); ++i) {
            if (x[i] != y[i])
                first = std::min(first, i);
            double diff = double(x[i]) - y[i];
            err += diff * diff;
            base += double(x[i]) * x[i];
        }
        check(std::isfinite(err) && base > 0, "invalid activations");
        if (key == "Kcur-3" || key == "Vcur-3")
            check(err == 0, "K/V input mismatch");
        std::cout << key << " relative L2 " << std::sqrt(err / base) << " first token "
                  << (first == x.size() ? -1 : int(first / (x.size() / N))) << '\n';
    }
    for (auto &[key, x] : a.ids) {
        auto &y = b.ids.at(key);
        int width = x.size() / N;
        int start = width == 512 ? 2051 : 0;
        int first = -1, count = 0;
        for (int i = start; i < N; ++i) {
            if (!std::equal(x.begin() + i * width, x.begin() + (i + 1) * width,
                            y.begin() + i * width)) {
                if (first < 0)
                    first = i;
                ++count;
            }
        }
        std::cout << key << " set flips " << count << "/" << N - start << " first " << first
                  << '\n';
    }
    check(a.logits.size() == b.logits.size() && a.logits.size() == size_t(vocab) * (N / 32),
          "bad logits size");
    double total = 0, worst = 0;
    int flips = 0;
    for (int i = 0; i < N / 32; ++i) {
        auto x = a.logits.data() + i * vocab, y = b.logits.data() + i * vocab;
        double u = lse(x, vocab), v = lse(y, vocab), kl = 0;
        for (int j = 0; j < vocab; ++j)
            kl += std::exp(x[j] - u) * (x[j] - u - y[j] + v);
        check(std::isfinite(kl), "invalid KL");
        total += kl;
        worst = std::max(worst, kl);
        auto left = std::max_element(x, x + vocab) - x;
        auto right = std::max_element(y, y + vocab) - y;
        flips += left != right;
        detail << b.mode << ' ' << (i + 1) * 32 - 1 << ' ' << left << ' ' << right << ' ' << kl
               << '\n';
    }
    std::cout << "logits KL mean " << total / (N / 32) << " max " << worst << " top flips " << flips
              << "/" << N / 32 << std::endl;
}

int main(int argc, char **argv) {
    check(argc == 4, "usage: lq4_intervene MODEL prefix.tok positions.txt");
    std::ifstream in(argv[2]);
    std::string field;
    Ids tokens;
    while (std::getline(in, field, ','))
        tokens.push_back(std::stoi(field));
    check(tokens.size() == N, "expected 4096 tokens");
    llama_backend_init();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    auto model = llama_model_load_from_file(argv[1], mp);
    check(model, "load");
    int vocab = llama_vocab_n_tokens(llama_model_get_vocab(model));
    check(vocab == 248320, "unexpected vocabulary");
    auto run = [&](std::string mode) {
        Trial r;
        r.mode = mode;
        auto cp = llama_context_default_params();
        cp.n_ctx = cp.n_batch = cp.n_ubatch = N;
        cp.type_k = cp.type_v = GGML_TYPE_F16;
        cp.n_threads = cp.n_threads_batch = 10;
        cp.offload_kqv = false;
        cp.cb_eval = observe;
        cp.cb_eval_user_data = &r;
        auto ctx = llama_init_from_model(model, cp);
        check(ctx, "context");
        auto b = llama_batch_init(N, 0, 1);
        b.n_tokens = N;
        for (int i = 0; i < N; ++i) {
            b.token[i] = tokens[i];
            b.pos[i] = i;
            b.n_seq_id[i] = 1;
            b.seq_id[i][0] = 0;
            b.logits[i] = i % 32 == 31;
        }
        check(llama_decode(ctx, b) == 0, "decode failed");
        check(r.ids.size() == 9 && r.x.size() == 4, "missing observations");
        for (int i = 31; i < N; i += 32) {
            auto z = llama_get_logits_ith(ctx, i);
            check(z, "missing logits");
            r.logits.insert(r.logits.end(), z, z + vocab);
        }
        llama_batch_free(b);
        llama_free(ctx);
        std::cerr << "done " << mode << std::endl;
        return r;
    };
    std::ofstream detail(argv[3]);
    detail << std::setprecision(12);
    auto base = run("old");
    for (auto mode : {"KV", "K", "V", "old"})
        compare(base, run(mode), vocab, detail);
    detail.flush();
    check(bool(detail), "write diagnostic");
    llama_model_free(model);
    llama_backend_free();
}
