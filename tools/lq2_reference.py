"""Replay the pinned Qwen4 segment encoder with its own regex and BPE ranks."""

import ast
import base64
import json
import re
import sys

from lq2_cases import ROOT, SPLITS, agents, probes, replay, suite

EVIDENCE = ROOT / "bench/results/lq2-xtx-20261213"


class Reference:
    def __init__(self, path):
        for line in (EVIDENCE / "reference.sha256").read_text().splitlines():
            sha, name = line.split()
            if suite.sha((path / name).read_bytes()) != sha:
                raise ValueError(f"unverified {name}")
        sys.path.insert(0, str(path / "deps"))
        import importlib.util

        import tiktoken

        spec = importlib.util.spec_from_file_location(
            "encoding_qwen4", path / "encoding_qwen4.py"
        )
        module = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = module
        spec.loader.exec_module(module)
        if tiktoken.__version__ != "0.14.0":
            raise ValueError("expected tiktoken 0.14.0")
        self.compat = (path / "chat_template.jinja").read_bytes()
        tree = ast.parse((path / "tokenization_qwen4.py").read_text())
        settings = {
            n.targets[0].id: ast.literal_eval(n.value)
            for n in ast.walk(tree)
            if isinstance(n, ast.Assign)
            and isinstance(n.targets[0], ast.Name)
            and n.targets[0].id in ("pat_str", "num_reserved_special_tokens")
        }
        ranks = {
            base64.b64decode(a): int(b)
            for a, b in (
                line.split()
                for line in (path / "tiktoken.model").read_bytes().splitlines()
            )
        }
        known = json.loads((path / "tokenizer_config.json").read_bytes())[
            "added_tokens_decoder"
        ]
        self.known = {int(i): v["content"] for i, v in known.items()}
        specials = {
            self.known.get(i, f"<|reserved_token_{i}|>"): i
            for i in range(
                len(ranks), len(ranks) + settings["num_reserved_special_tokens"]
            )
        }
        self.bpe = tiktoken.Encoding(
            name="qwen4",
            pat_str=settings["pat_str"],
            mergeable_ranks=ranks,
            special_tokens=specials,
            explicit_n_vocab=248320,
        )
        self.encoder = module.Qwen4ChatEncoder(self)
        example = (
            (path / "README-tokenizer.md")
            .read_text()
            .split("The following content should be printed:")[1]
            .split("```")[1]
        )
        self.golden = [
            int(x) for x in re.findall(r"^ *(\d+) '", example, flags=re.MULTILINE)
        ]

    def tokenize_segment(self, text, *, allow_special=False):
        if allow_special:
            return self.bpe.encode(text, allowed_special="all")
        return self.bpe.encode(text, disallowed_special=())

    def encode(self, body):
        msgs = body["messages"]
        part = body.get("continue_final_message")
        segments = self.encoder.encode(
            msgs[:-1] if part else msgs,
            body.get("tools"),
            add_generation_prompt=True,
            enable_thinking=body.get("chat_template_kwargs", {}).get("enable_thinking"),
            reasoning_effort=body.get("reasoning_effort"),
        )
        # Continuation is a server extension. Derive a prefix from a native open turn.
        if part:
            if segments[-1].text != "<think>":
                raise ValueError("expected open thought")
            last = msgs[-1]
            self.encoder._dt(segments, last["reasoning_content"], "partial")
            if part == "content":
                self.encoder._sp(segments, "</think>", "partial")
                self.encoder._dt(segments, last["content"], "partial")
        text = "".join(s.text for s in segments)
        ids = self.encoder.to_tokens(segments)
        if self.bpe.decode_bytes(ids) != text.encode():
            raise ValueError("reference roundtrip failed")
        return [[s.text, s.allow_special] for s in segments], ids

    def cases(self):
        yield from probes(self.known)
        # One numeric character per token. Place a literal tag on both sides of each cut.
        for edge in (512, 1024, 2048):
            for i in (edge - 1, edge, edge + 1):
                body = {"messages": [{"role": "user", "content": "7<think>."}]}
                _, sample = self.encode(body)
                start = sample.index(self.bpe.encode_single_token("7")) + 1
                body["messages"][0]["content"] = "7" * (i - start + 1) + "<think>."
                _, ids = self.encode(body)
                if self.bpe.decode_bytes(ids[i:])[:7] != b"<think>":
                    raise ValueError("marker offset drift")
                yield "edge", f"edge-{i}", body, None
        for split in SPLITS:
            yield from replay(split)
        yield from agents()


def wire(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()


def prepare(ref, work):
    (work / "chat_template.jinja").write_bytes(ref.compat)
    with (
        (work / "requests.jsonl").open("xb") as inputs,
        (work / "native.jsonl").open("xb") as expected,
    ):
        for i, (group, name, body, frozen) in enumerate(ref.cases()):
            # The order of object keys can change tool rendering. Both paths consume the same bytes.
            if frozen:
                body = json.loads(suite.canonical(body))
            segments, ids = ref.encode(body)
            if name == "readme" and (len(ids) != 36 or ids != ref.golden):
                raise ValueError("published token example changed")
            inputs.write(
                wire({"name": name, "body": body, "segments": segments}) + b"\n"
            )
            flat = ref.tokenize_segment(
                "".join(s[0] for s in segments), allow_special=True
            )
            expected.write(
                suite.canonical(
                    {
                        "name": name,
                        "group": group,
                        "ids": ids,
                        "flat_hash": suite.ids_hash(flat),
                        "frozen": frozen,
                    }
                )
                + b"\n"
            )
            if i % 50 == 0:
                print(i, name, flush=True)
