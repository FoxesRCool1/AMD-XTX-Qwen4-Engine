// CPU reference for the 50 LQ1 80K development tails. Link only with build-ref.
#include "llama.h"
#include <algorithm>
#include <cmath>
#include <cstring>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <sstream>
#include <stdexcept>
#include <vector>

using Tokens = std::vector<llama_token>;

static void check(bool ok, const char *why) {
    if (!ok)
        throw std::runtime_error(why);
}

static Tokens tokens(std::istream &in) {
    Tokens ids;
    int id;
    while (in >> id) {
        check(id >= 0 && id < 248320, "invalid token");
        ids.push_back(id);
    }
    check(in.eof() && !ids.empty(), "invalid input");
    return ids;
}

int main(int argc, char **argv) {
    check(argc == 3, "usage: lq4_cpu MODEL batch.tok");
    std::ifstream in(argv[2]);
    std::string line;
    std::getline(in, line);
    std::istringstream first(line);
    auto prefix = tokens(first);
    check(prefix.size() == 79872, "prefix size");
    std::vector<std::pair<std::string, Tokens>> tails;
    while (std::getline(in, line)) {
        std::istringstream row(line);
        std::string name;
        row >> name;
        tails.emplace_back(name, tokens(row));
    }
    check(tails.size() == 50, "missing tails");
    llama_backend_init();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    auto model = llama_model_load_from_file(argv[1], mp);
    check(model != nullptr, "model load");
    const auto *vocab = llama_model_get_vocab(model);
    const int n = llama_vocab_n_tokens(vocab);
    check(n == 248320, "wrong vocabulary");
    auto cp = llama_context_default_params();
    cp.n_ctx = 81920;
    cp.n_batch = cp.n_ubatch = 2048;
    cp.n_threads = cp.n_threads_batch = 16;
    cp.type_k = cp.type_v = GGML_TYPE_F16;
    cp.offload_kqv = false;
    auto ctx = llama_init_from_model(model, cp);
    check(ctx != nullptr, "context");
    auto batch = llama_batch_init(cp.n_batch, 0, 1);
    auto decode = [&](const llama_token *ids, int size, int pos) {
        check(size > 0 && size <= int(cp.n_batch), "batch size");
        batch.n_tokens = size;
        for (int j = 0; j < size; ++j) {
            batch.token[j] = ids[j];
            batch.pos[j] = pos + j;
            batch.n_seq_id[j] = 1;
            batch.seq_id[j][0] = 0;
            batch.logits[j] = j == size - 1;
        }
        check(llama_decode(ctx, batch) == 0, "decode failed");
        auto *z = llama_get_logits_ith(ctx, -1);
        check(z && std::all_of(z, z + n, [](float v) { return std::isfinite(v); }),
              "missing or non-finite logits");
        return z;
    };
    for (size_t t = 0; t < prefix.size(); t += cp.n_batch) {
        decode(prefix.data() + t, cp.n_batch, t);
        std::cerr << "prefix " << t + cp.n_batch << std::endl;
    }
    std::vector<uint8_t> state(llama_state_get_size(ctx));
    check(!state.empty() && llama_state_get_data(ctx, state.data(), state.size()) == state.size(),
          "incomplete checkpoint");
    std::vector<float> control;
    std::cout << std::setprecision(12);
    for (size_t i = 0; i <= tails.size(); ++i) {
        const auto &[name, ids] = tails[i % tails.size()];
        if (i) {
            check(llama_state_set_data(ctx, state.data(), state.size()) == state.size(),
                  "restore failed");
            check(llama_memory_seq_pos_max(llama_get_memory(ctx), 0) == int(prefix.size()) - 1,
                  "restore depth");
        }
        auto *z = decode(ids.data(), ids.size(), prefix.size());
        if (!i)
            control.assign(z, z + n);
        if (i == tails.size()) {
            check(std::memcmp(z, control.data(), n * sizeof(float)) == 0, "replay drift");
            std::cerr << "verified restored first logits" << std::endl;
            break;
        }
        int top = std::max_element(z, z + n) - z;
        double sum = 0;
        for (int v = 0; v < n; ++v)
            sum += std::exp(double(z[v]) - z[top]);
        std::cout << name << ' ' << top;
        for (int id : {1143, 1249}) {
            int rank = 1;
            for (int v = 0; v < n; ++v)
                rank += z[v] > z[id];
            std::cout << ' ' << rank << ' ' << (double(z[id]) - z[top] - std::log(sum));
        }
        for (int j = 0; j < 48; ++j) {
            llama_token next = std::max_element(z, z + n) - z;
            std::cout << ' ' << next;
            if (llama_vocab_is_eog(vocab, next) || j == 47)
                break;
            z = decode(&next, 1, prefix.size() + ids.size() + j);
        }
        std::cout << std::endl;
    }
    llama_batch_free(batch);
    llama_free(ctx);
    llama_model_free(model);
    llama_backend_free();
}
