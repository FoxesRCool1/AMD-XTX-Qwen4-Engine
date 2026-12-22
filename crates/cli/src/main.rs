//! crimson developer CLI: what the model file says, without the GPU (`USAGE`).
#[macro_use]
extern crate stdio;

use std::io::{IsTerminal, Read};
mod companion;
mod storage;

const USAGE: &str = "\
Crimson local inference and coding agent

  crimson                                             open this folder in the TUI and start or reuse the local engine
  crimson server [--help]                             run the local inference server only
  crimson bench-env                                     benchmark environment (optional)
  crimson bench-endpoint --help                         endpoint benchmark (optional)

  crimson --offline COMMAND                          same result: these commands use no network.
                                                          Before `agent` it limits the agent to status
  crimson agent --help                                isolated coding sessions
  crimson [--model FILE|DIR] [--ngram FILE] quant-check   check the model and host table
  crimson [--model FILE|DIR] [--ngram FILE] info          the model's configuration
  crimson [--model FILE|DIR] tokenize [--special] TEXT token ids of TEXT (TEXT - reads stdin)
  crimson [--model FILE|DIR] render < request.json     an OpenAI chat request as the rendered prompt
                                                          and its token ids
  crimson [--model FILE|DIR] storage|doctor|cache list [--json]
  crimson cache clean [--dry-run|--apply] [--json]     preview unless --apply
  crimson --help | --version

--model FILE|DIR  first shard or directory. Default: AMD_ENGINE_MODEL, else look for a compatible
                  pair in ./models/, the checkout's models/ or ~/.local/share/amd-engine/,
                  then the original name in ~/Downloads/
--ngram FILE      host table for info or quant-check (IQ4_NL, Q8_0, or BF16). Overrides AMD_ENGINE_NGRAM.
";

fn fail(msg: &str) -> ! {
    eprintln!("crimson: {msg}");
    std::process::exit(2)
}

fn main() {
    companion::run();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        return agent::interactive().unwrap_or_else(|e| fail(&format!("{e:#}")));
    }
    let offline = args.first().is_some_and(|s| s == "--offline");
    if offline {
        args.remove(0);
    }
    if args.first().is_some_and(|x| x == "agent") {
        if offline {
            args.insert(2.min(args.len()), "--offline".into());
        }
        return agent::main(&args[1..]).unwrap_or_else(|e| fail(&format!("{e:#}")));
    }
    let mut model_arg = None;
    let mut ngram_arg = None;
    while matches!(
        args.first().map(String::as_str),
        Some("--model" | "--ngram")
    ) {
        let key = args.remove(0);
        let slot = if key == "--model" {
            &mut model_arg
        } else {
            &mut ngram_arg
        };
        if slot.is_some() {
            fail(&format!("duplicate {key}"));
        }
        if args.first().is_none_or(|v| v.starts_with("--")) {
            fail(&format!("{key} needs a value"));
        }
        *slot = Some(std::path::PathBuf::from(args.remove(0)));
    }
    match args.first().map(String::as_str) {
        Some("storage" | "doctor" | "cache") => {
            return storage::run(&args, model_arg, ngram_arg).unwrap_or_else(|e| fail(&e));
        }
        Some("info" | "tokenize" | "render" | "quant-check") => {}
        Some("--help" | "-h") => return println!("{}", USAGE.trim_end()),
        Some("--version") => return println!("crimson {}", env!("ENGINE_VERSION")),
        Some(other) => fail(&format!("unknown command {other:?}; --help lists them")),
        None => {
            eprintln!("{}", USAGE.trim_end());
            std::process::exit(2)
        }
    }
    let ngram = if matches!(args[0].as_str(), "info" | "quant-check") {
        if args.len() != 1 {
            fail("put --model and --ngram before the command");
        }
        model::ngram::resolve(ngram_arg).unwrap_or_else(|e| fail(&e.to_string()))
    } else {
        if ngram_arg.is_some() {
            fail("--ngram applies to info or quant-check");
        }
        None
    };
    let source = model::model_source(model_arg.is_some());
    let model_path = model::resolve_model(model_arg).unwrap_or_else(|e| {
        eprintln!("crimson: {e}");
        std::process::exit(1)
    });
    eprintln!("crimson: {} via {source}", model_path.display());
    let weights = if args[0] == "quant-check" {
        let m = model::gguf::Model::open(&model_path).unwrap_or_else(|e| fail(&e.to_string()));
        let mut count = 0;
        for diff in m.tensors().iter().filter_map(model::verify::mismatch) {
            println!("{diff}");
            count += 1;
        }
        println!(
            "base model: {} tensors, {count} layout mismatches",
            m.tensors().len()
        );
        model::Weights::from_gguf(m, ngram.as_deref())
    } else {
        model::Weights::open_with_ngram(&model_path, ngram.as_deref())
    };
    let w = weights.unwrap_or_else(|e| {
        eprintln!("cannot open model: {e}");
        std::process::exit(1)
    });
    let model_path = model_path.display();
    match args.first().map(String::as_str) {
        Some("quant-check") => {
            println!("ngram    {}", w.ngram);
            println!("UD-IQ4_XS layout matches. Weight contents and inference were not tested.");
        }
        Some("info") => {
            let c = &w.cfg;
            println!("model    {model_path}");
            println!("profile  {}", w.layout.name());
            println!("ngram    {}", w.ngram);
            let census: Vec<String> = model::verify::census(&w.model)
                .iter()
                .map(|(ty, n)| format!("{n} {ty:?}"))
                .collect();
            println!("tensors  {}", census.join(", "));
            println!(
                "mtp      {}",
                model::verify::mtp_revision(&w.model, c.n_layer).name()
            );
            println!(
                "layers   {} trunk ({} GDN, {} attention) + MTP",
                c.n_layer,
                c.recurrent.iter().filter(|&&r| r).count(),
                c.recurrent.iter().filter(|&&r| !r).count()
            );
            println!(
                "embd     {}  heads {}/{} x {}  experts {} top-{} ff {}",
                c.n_embd,
                c.n_head,
                c.n_head_kv,
                c.head_dim,
                c.n_expert,
                c.n_expert_used,
                c.expert_ff
            );
            println!("tensors  {}  vocab {}", w.model.tensors().len(), c.vocab);
        }
        Some("tokenize") => {
            let special = args.iter().any(|a| a == "--special");
            let text = args
                .iter()
                .skip(1)
                .find(|a| *a != "--special")
                .cloned()
                .unwrap_or_else(|| "-".into());
            let text = if text == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).unwrap();
                s
            } else {
                text
            };
            let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
            println!("{:?}", tok.encode(&text, special));
        }
        Some("render") => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).unwrap();
            let req: serde_json::Value = serde_json::from_str(&s).expect("request JSON");
            let effort = req
                .get("reasoning_effort")
                .and_then(|e| e.as_str())
                .map(|e| {
                    template::Effort::parse(e).unwrap_or_else(|m| {
                        eprintln!("{m}");
                        std::process::exit(2)
                    })
                });
            let t = template::ChatTemplate::from_gguf(&w.model).unwrap();
            let tools = req.get("tools").map(template::normalize_tools);
            let prompt = t
                .render(
                    &template::normalize_messages(&req["messages"]),
                    tools.as_ref(),
                    effort,
                    true,
                )
                .unwrap_or_else(|e| {
                    eprintln!("template error: {e}");
                    std::process::exit(2)
                });
            let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
            let ids = tok.encode(&prompt, true);
            println!("{prompt}\n---\n{} tokens: {ids:?}", ids.len());
        }
        _ => unreachable!("commands are checked above"),
    }
}
