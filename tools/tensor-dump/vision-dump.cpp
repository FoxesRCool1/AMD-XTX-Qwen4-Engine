// vision-dump: run llama.cpp's mtmd (CPU) on one image and write the vision tower's output, optionally
// its graph tensors, and the language model's logits after the image prompt (TODO V2).
//
// Built against the reference build in ~/llama.cpp-qwen4/build-ref (see build.sh); nothing in that tree is
// modified. Uses only the public llama.h / mtmd.h / ggml API (llama.cpp is MIT).
//
// usage: vision-dump -m MODEL --mmproj MMPROJ -o OUTDIR --image FILE.rgb W H
//                    [--min-tokens N] [--max-tokens N] [--fa]  [--threads N]
//                    [-f REGEX]...      vision graph tensors to OUTDIR/v/<name>#<occurrence>.bin
//                    [-p PROMPT]        text with one "<__media__>"; special tokens are parsed, no BOS logic
//                    [--kv f32|f16|q8] [--no-llm]
//                    [--lf REGEX]...    language model graph tensors to OUTDIR/c<chunk>/<name>#<occurrence>.bin
//   FILE.rgb: W * H * 3 bytes, RGB, row-major
//   --fa: flash attention in the tower (K and V in f16, what llama-server does by default); off = f32
//   OUTDIR/embd.bin    TDMP f32 [n_embd, n_tokens]  the image embeddings
//   OUTDIR/seq.txt     one line per chunk: "T id id ..." or "I n_tokens n_pos"
//   OUTDIR/pos.bin     TDMP i32 [4, n_cells]  (t, y, x, extra) of every cell as given to llama_decode
//   OUTDIR/logits.bin  TDMP f32 [n_vocab, n_text_tokens]  logits of every text token, in order
//   TDMP layout: see tensor-dump.cpp
#include "vision-dump-hooks.h"

int main(int argc, char ** argv) {
    std::string model, mmproj, outdir, image;
    std::string prompt = "<|im_start|>user\n<__media__>Describe this image.<|im_end|>\n<|im_start|>assistant\n";
    std::vector<std::string> filt, lfilt;
    int w = 0, h = 0, threads = 16, min_tok = -1, max_tok = -1;
    bool fa = false, llm = true;
    ggml_type kv = GGML_TYPE_F16;
    for (int i = 1; i < argc; ++i) {
        std::string a = argv[i];
        auto next = [&]() -> std::string {
            if (i + 1 >= argc) {
                fprintf(stderr, "missing value for %s\n", a.c_str());
                exit(2);
            }
            return argv[++i];
        };
        if (a == "-m") model = next();
        else if (a == "--mmproj") mmproj = next();
        else if (a == "-o") outdir = next();
        else if (a == "--image") { image = next(); w = std::stoi(next()); h = std::stoi(next()); }
        else if (a == "-f") filt.push_back(next());
        else if (a == "--lf") lfilt.push_back(next());
        else if (a == "-p") prompt = next();
        else if (a == "--threads") threads = std::stoi(next());
        else if (a == "--min-tokens") min_tok = std::stoi(next());
        else if (a == "--max-tokens") max_tok = std::stoi(next());
        else if (a == "--fa") fa = true;
        else if (a == "--no-llm") llm = false;
        else if (a == "--kv") {
            std::string v = next();
            kv = v == "f32" ? GGML_TYPE_F32 : v == "q8" ? GGML_TYPE_Q8_0 : GGML_TYPE_F16;
        } else {
            fprintf(stderr, "unknown argument %s\n", a.c_str());
            return 2;
        }
    }
    if (model.empty() || mmproj.empty() || outdir.empty() || image.empty() || w <= 0 || h <= 0) {
        fprintf(stderr, "usage: vision-dump -m MODEL --mmproj MMPROJ -o OUTDIR --image FILE.rgb W H [...]\n");
        return 2;
    }
    std::vector<unsigned char> rgb((size_t) w * h * 3);
    {
        FILE * f = fopen(image.c_str(), "rb");
        if (!f || fread(rgb.data(), 1, rgb.size(), f) != rgb.size()) {
            fprintf(stderr, "cannot read %zu bytes from %s\n", rgb.size(), image.c_str());
            return 2;
        }
        fclose(f);
    }

    llama_log_set(quiet_log, nullptr);
    mtmd_log_set(quiet_log, nullptr);
    mtmd_helper_log_set(quiet_log, nullptr);
    llama_backend_init();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    llama_model * mdl = llama_model_load_from_file(model.c_str(), mp);
    if (!mdl) {
        fprintf(stderr, "load failed\n");
        return 1;
    }

    fs::create_directories(outdir);
    dump_state st;
    for (auto & f : filt) st.filters.emplace_back(f);
    st.dir = fs::path(outdir) / "v";
    fs::create_directories(st.dir);

    auto vp = mtmd_context_params_default();
    vp.use_gpu = false;
    vp.n_threads = threads;
    vp.warmup = false;
    vp.flash_attn_type = fa ? LLAMA_FLASH_ATTN_TYPE_ENABLED : LLAMA_FLASH_ATTN_TYPE_DISABLED;
    if (min_tok > 0) vp.image_min_tokens = min_tok;
    if (max_tok > 0) vp.image_max_tokens = max_tok;
    vp.batch_max_tokens = 8192;
    vp.cb_eval = filt.empty() ? nullptr : cb_eval;
    vp.cb_eval_user_data = &st;
    mtmd_context * vctx = mtmd_init_from_file(mmproj.c_str(), mdl, vp);
    if (!vctx) {
        fprintf(stderr, "mmproj load failed\n");
        return 1;
    }

    mtmd_bitmap * bmp = mtmd_bitmap_init(w, h, rgb.data());
    mtmd_input_chunks * chunks = mtmd_input_chunks_init();
    mtmd_input_text text = { prompt.c_str(), prompt.size(), false, true };
    const mtmd_bitmap * bmps[1] = { bmp };
    if (int32_t r = mtmd_tokenize(vctx, chunks, &text, bmps, 1); r != 0) {
        fprintf(stderr, "mtmd_tokenize failed: %d\n", r);
        return 1;
    }

    const int n_embd = llama_model_n_embd_inp(mdl);
    const int n_vocab = llama_vocab_n_tokens(llama_model_get_vocab(mdl));
    llama_context * ctx = nullptr;
    dump_state lst;
    for (auto & f : lfilt) lst.filters.emplace_back(f);
    if (llm) {
        auto cp = llama_context_default_params();
        cp.n_ctx = 8192;
        cp.n_batch = 4096;
        cp.n_ubatch = 4096;
        cp.n_threads = threads;
        cp.n_threads_batch = threads;
        cp.type_k = kv;
        cp.type_v = kv;
        cp.no_perf = true;
        cp.cb_eval = lfilt.empty() ? nullptr : cb_eval;
        cp.cb_eval_user_data = &lst;
        ctx = llama_init_from_model(mdl, cp);
        if (!ctx) {
            fprintf(stderr, "context failed\n");
            return 1;
        }
    }

    FILE * seq = fopen((fs::path(outdir) / "seq.txt").c_str(), "w");
    std::vector<int32_t> pos;
    std::vector<float> logits;
    llama_pos n_past = 0;
    llama_batch b = llama_batch_init(4096, 0, 1);
    for (size_t c = 0; c < mtmd_input_chunks_size(chunks); ++c) {
        const mtmd_input_chunk * ch = mtmd_input_chunks_get(chunks, c);
        lst.dir = fs::path(outdir) / ("c" + std::to_string(c));
        lst.occ.clear();
        if (!lfilt.empty()) fs::create_directories(lst.dir);
        if (mtmd_input_chunk_get_type(ch) == MTMD_INPUT_CHUNK_TYPE_TEXT) {
            size_t n = 0;
            const llama_token * t = mtmd_input_chunk_get_tokens_text(ch, &n);
            fprintf(seq, "T");
            for (size_t j = 0; j < n; ++j) {
                fprintf(seq, " %d", t[j]);
                for (int s = 0; s < 4; ++s) pos.push_back(s < 3 ? n_past + (int) j : 0);
            }
            fprintf(seq, "\n");
            if (llm) {
                b.n_tokens = (int32_t) n;
                for (size_t j = 0; j < n; ++j) {
                    b.token[j] = t[j];
                    b.pos[j] = n_past + (llama_pos) j;
                    b.n_seq_id[j] = 1;
                    b.seq_id[j][0] = 0;
                    b.logits[j] = 1;
                }
                if (llama_decode(ctx, b) != 0) {
                    fprintf(stderr, "decode failed at chunk %zu\n", c);
                    return 1;
                }
                for (size_t j = 0; j < n; ++j) {
                    const float * l = llama_get_logits_ith(ctx, (int32_t) j);
                    logits.insert(logits.end(), l, l + n_vocab);
                }
            }
            n_past += (llama_pos) n;
        } else if (mtmd_input_chunk_get_type(ch) == MTMD_INPUT_CHUNK_TYPE_IMAGE) {
            const size_t n = mtmd_input_chunk_get_n_tokens(ch);
            fprintf(seq, "I %zu %d\n", n, (int) mtmd_input_chunk_get_n_pos(ch));
            if (mtmd_encode_chunk(vctx, ch) != 0) {
                fprintf(stderr, "encode failed\n");
                return 1;
            }
            std::vector<float> embd(n * n_embd);
            memcpy(embd.data(), mtmd_get_output_embd(vctx), embd.size() * sizeof(float));
            const int64_t ne[4] = { n_embd, (int64_t) n, 1, 1 };
            write_file(fs::path(outdir) / "embd.bin", 0u, ne, embd.data(), embd.size());
            if (llm) {
                llama_pos np = n_past;
                if (mtmd_helper_decode_image_chunk(vctx, ctx, ch, embd.data(), n_past, 0, 4096, &np, keep_pos, &pos) != 0) {
                    fprintf(stderr, "image decode failed\n");
                    return 1;
                }
                n_past = np;
            } else {
                std::vector<mtmd_decoder_pos> dp(n);
                mtmd_helper_image_get_decoder_pos(mtmd_input_chunk_get_tokens_image(ch), n_past, dp.data());
                for (size_t j = 0; j < n; ++j) {
                    const int32_t p4[4] = { (int32_t) dp[j].t, (int32_t) dp[j].y, (int32_t) dp[j].x, 0 };
                    pos.insert(pos.end(), p4, p4 + 4);
                }
                n_past += mtmd_input_chunk_get_n_pos(ch);
            }
        } else {
            fprintf(stderr, "unexpected chunk type\n");
            return 1;
        }
    }
    fclose(seq);
    {
        const int64_t ne[4] = { 4, (int64_t) (pos.size() / 4), 1, 1 };
        write_file(fs::path(outdir) / "pos.bin", 1u, ne, pos.data(), pos.size());
    }
    if (llm) {
        const int64_t ne[4] = { n_vocab, (int64_t) (logits.size() / n_vocab), 1, 1 };
        write_file(fs::path(outdir) / "logits.bin", 0u, ne, logits.data(), logits.size());
    }
    fprintf(stderr, "%zu cells, %d vision tensors, %zu logit rows written to %s\n", pos.size() / 4, st.n_written,
            logits.size() / (size_t) n_vocab, outdir.c_str());
    llama_batch_free(b);
    mtmd_input_chunks_free(chunks);
    mtmd_bitmap_free(bmp);
    mtmd_free(vctx);
    if (ctx) llama_free(ctx);
    llama_model_free(mdl);
    return 0;
}
