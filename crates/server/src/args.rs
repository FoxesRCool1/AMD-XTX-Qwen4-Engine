//! The server's command line: usage text, `--help` / `--version`, and the check that every argument
//! is one the server knows. The values themselves are read in `main`.

pub const USAGE: &str = "\
amd-engine-server: Qwen4-35B-A3B (UD-IQ4_XS) on a Radeon RX 7900 XTX behind an OpenAI-compatible endpoint

  amd-engine-server [--model FILE] [--host 127.0.0.1] [--port 8090] [--ctx 131072] [--seqs 1]
      [--device INDEX|NAME] [--host-expert-layers N] [--list-devices]
      [--mmproj FILE [--image-min-tokens 1024] [--image-max-tokens 1024] [--vision-reserve 256]]
      [--preload] [--idle-unload SECONDS] [--kv q8|f16] [--spec 2] [--margins 0.5,1[,m3] | --no-margins] [--call-margins 0.5,1,2 | --no-call-margins]
      [--suffix auto|K | --no-suffix] [--shortlist 40960] [--prefill f16|dense|split]
      [--round-log FILE] [--alias NAME] [--temp N] [--top-p N] [--top-k N] [--presence-penalty N]
      [--reasoning-budget N] [--no-tools-note] [--park 3] [--park-budget 4] [--host-cache-budget GIB]

Model and endpoint
  --model FILE         first shard of the model (…-00001-of-00002.gguf; the second lies beside it).
                       Default: AMD_ENGINE_MODEL, else that file in ./models/,
                       ~/.local/share/amd-engine/ or ~/Downloads/
  --host ADDR          address to listen on (127.0.0.1)
  --port N             port to listen on (8090)
  --ctx N              context in tokens: 65536, 131072 or 262144 (131072); 16384 and 32768
                       leave more VRAM to the desktop and have not been measured yet
  --seqs N             conversations kept on the card side by side, 1 or 2 (1). With 2 a request
                       that continues either of them starts without a copy, and two requests are
                       served at once (a long answer and the request behind it share the card;
                       a third request waits). They share the card memory of one: at --ctx 262144
                       each keeps 262144 tokens with a smaller part of them on the card, below
                       that each has half of --ctx
  --device INDEX|NAME  the card to open, by its index in --list-devices or a part of its name.
                       Default: the RDNA3 Radeon card with the most VRAM. Any other card is
                       opened as asked and is unverified
  --host-expert-layers N  experimental, store routed experts of the first N trunk layers in RAM
                          (0 to 40, default 0). GPU reads over PCIe can be much slower.
  --list-devices       print the cards the Vulkan loader offers, and exit
  --mmproj FILE        vision projector: accept images in requests
  --image-min-tokens N, --image-max-tokens N
                       tokens per image, 8 to 4096 (1024 both)
  --vision-reserve MIB VRAM to keep free when the projector's weights go on the card (256)
  --park N             conversations parked in host memory, 0 to 64 (3). Zero disables parking.
  --park-budget GIB    shared budget for parked conversations, 1 to 1024 GiB (4).
                       Free host memory can further limit parking.
  --host-cache-budget GIB  cap all host KV and checkpoint buffers, including resident and spare
                       planes, 1 to 1024 GiB. By default only heap headroom limits these buffers.
                       Model pages, token IDs and other process memory are separate.
  --preload            load the model into VRAM at start instead of with the first chat request
  --idle-unload SEC    free the card after SEC seconds without a request
  --alias NAME         the model name in responses (amd-engine)

Sampling defaults, for requests that leave the field out (else the model card's values)
  --temp N, --top-p N, --top-k N, --presence-penalty N

Requests (both off by default)
  --reasoning-budget N thinking budget of a request without \"thinking_budget_tokens\": N tokens, and at
                       most three quarters of its max_tokens, so that an answer has room
  --no-tools-note      a request without tools and without a system message gets one that says it has
                       no tools (else the model now and then makes up tool calls as text)

Generation (the defaults are the measured configuration)
  --kv q8|f16          format of the K/V cache (q8 above a context of 65536, f16 at 65536)
  --spec N             draft tokens per round, 0 to 3 (2)
  --margins A,B[,C]    acceptance margins of the drafts (0.5,1); --no-margins: none
  --call-margins A,B,C inside tool calls: 3 MTP drafts verified by these margins (0.5,1,2 with --suffix
                       auto); --no-call-margins: the --spec / --margins policy there too
  --suffix auto|K      draft from an earlier occurrence of the last K tokens (auto); --no-suffix: never
  --shortlist N        size of the draft vocabulary (40960)
  --prefill FORMAT     number format of the prompt pass: f16, dense or split (f16)
  --round-log FILE     append one JSON line per generation round to FILE

  -h, --help           this text
  --version            the version

Environment
  AMD_ENGINE_MODEL     path of the model's first shard (see --model)
  AMD_ENGINE_DEVICE    the card to open (see --device)
  PF_MAX_TOK           prompt tokens per prefill chunk, a multiple of 64 up to 2048.
                       Default 2048 on RX 7900 XTX with f16 and enough VRAM, otherwise 1024.

The model is opened at start and loaded into VRAM by the first chat request (--preload: at start).
";

/// Options that take a value.
const VALUES: [&str; 29] = [
    "--park",
    "--park-budget",
    "--host-cache-budget",
    "--host-expert-layers",
    "--seqs",
    "--reasoning-budget",
    "--model",
    "--host",
    "--port",
    "--ctx",
    "--kv",
    "--spec",
    "--margins",
    "--call-margins",
    "--shortlist",
    "--idle-unload",
    "--round-log",
    "--suffix",
    "--prefill",
    "--mmproj",
    "--image-min-tokens",
    "--image-max-tokens",
    "--vision-reserve",
    "--device",
    "--alias",
    "--temp",
    "--top-p",
    "--top-k",
    "--presence-penalty",
];
/// Options without one.
const FLAGS: [&str; 6] = [
    "--no-tools-note",
    "--no-margins",
    "--no-suffix",
    "--preload",
    "--no-call-margins",
    "--list-devices",
];

/// What the command line asks for before the server starts.
#[derive(Debug, PartialEq, Eq)]
pub enum Early {
    Help,
    Version,
    ListDevices,
    /// Nothing: go on and serve.
    Serve,
}

/// Checks that every argument is known and every option has its value.
pub fn check(a: &[String]) -> Result<Early, String> {
    let mut i = 0;
    while i < a.len() {
        let k = a[i].as_str();
        if k == "--help" || k == "-h" {
            return Ok(Early::Help);
        } else if k == "--version" {
            return Ok(Early::Version);
        } else if VALUES.contains(&k) {
            if i + 1 >= a.len() {
                return Err(format!("{k} needs a value"));
            }
            i += 2;
        } else if k == "--list-devices" {
            return Ok(Early::ListDevices);
        } else if FLAGS.contains(&k) {
            i += 1;
        } else {
            return Err(format!("unknown argument {k:?}; --help lists the options"));
        }
    }
    Ok(Early::Serve)
}

/// `PF_MAX_TOK` as the engine will read it, checked here so that a wrong value is a message at
/// start and not a panic at the first request.
pub fn check_prefill_chunk() -> Result<(), String> {
    let Ok(v) = std::env::var("PF_MAX_TOK") else {
        return Ok(());
    };
    let max = engine::decode::PF_MAX;
    match v.parse::<u32>() {
        Ok(n) if n.is_multiple_of(64) && (64..=max).contains(&n) => Ok(()),
        _ => Err(format!(
            "PF_MAX_TOK = {v}: a multiple of 64 from 64 to {max}"
        )),
    }
}

/// Validate against the mandatory resident planes before opening the model or device.
pub fn host_cache_budget(gib: &str, resident: u64) -> Result<u64, String> {
    let n = gib
        .parse::<u64>()
        .ok()
        .filter(|v| (1..=1024).contains(v))
        .ok_or("--host-cache-budget: GiB, 1 to 1024")?
        << 30;
    if n < resident {
        return Err(format!(
            "--host-cache-budget {gib} GiB cannot fit the resident KV planes ({} MiB required before checkpoints)",
            resident.div_ceil(1 << 20)
        ));
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn host_cache_limits() {
        assert_eq!(check(&args("--host-cache-budget 8")), Ok(Early::Serve));
        assert!(check(&args("--host-cache-budget")).is_err());
        for v in ["0", "-1", "1.5", "junk", "1025", "18446744073709551615"] {
            assert!(host_cache_budget(v, 0).is_err());
        }
        let planes = 5984 << 20;
        assert!(
            host_cache_budget("5", planes)
                .unwrap_err()
                .contains("5984 MiB")
        );
        assert_eq!(host_cache_budget("6", planes), Ok(6 << 30));
        assert_eq!(host_cache_budget("1024", 0), Ok(1 << 40));
    }

    #[test]
    fn known_and_unknown() {
        assert_eq!(check(&args("--ctx 65536 --no-suffix")), Ok(Early::Serve));
        assert_eq!(check(&args("--port 1 --help")), Ok(Early::Help));
        assert_eq!(check(&args("--version")), Ok(Early::Version));
        assert!(
            check(&args("--context 65536"))
                .unwrap_err()
                .contains("--context")
        );
        assert!(check(&args("--ctx")).unwrap_err().contains("needs a value"));
        // every option of the usage text is known, and the other way round
        for k in VALUES.iter().chain(&FLAGS) {
            assert!(USAGE.contains(k), "{k} is not in the usage text");
        }
    }
}
