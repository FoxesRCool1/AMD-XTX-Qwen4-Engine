"""CPU-only GGUF v3 tokenizer identity from the pinned first shard. Do not log vocabulary."""

import hashlib
import json
import struct
import sys
from pathlib import Path


def identity(path):
    sizes = {0: 1, 1: 1, 2: 2, 3: 2, 4: 4, 5: 4, 6: 4, 7: 1, 10: 8, 11: 8, 12: 8}
    h = hashlib.sha256()
    keys = []
    template = None
    with path.open("rb") as f:

        def number(fmt):
            return struct.unpack("<" + fmt, f.read(struct.calcsize("<" + fmt)))[0]

        def string():
            n = number("Q")
            if n > 64 * 2**20:
                raise ValueError("unexpected GGUF string")
            v = f.read(n)
            if len(v) != n:
                raise ValueError("short string")
            return v

        def skip(typ, n=1):
            if typ == 8:
                for _ in range(n):
                    string()
            elif typ == 9 and n == 1:
                child = number("I")
                count = number("Q")
                if child == 9 or count > 2**24:
                    raise ValueError("unexpected GGUF array")
                skip(child, count)
            else:
                f.seek(sizes[typ] * n, 1)

        if f.read(4) != b"GGUF" or number("I") != 3:
            raise ValueError("expected GGUF v3")
        number("Q")
        count = number("Q")
        if count > 2**20:
            raise ValueError("unexpected metadata size")
        for _ in range(count):
            start = f.tell()
            k = string().decode()
            typ = number("I")
            if k == "tokenizer.chat_template" and typ == 8:
                template = hashlib.sha256(string()).hexdigest()
                continue
            skip(typ)
            if k.startswith("tokenizer."):
                size = f.tell() - start
                if size > 128 * 2**20:
                    raise ValueError("oversized tokenizer")
                f.seek(start)
                h.update(f.read(size))
                keys.append(k)
    if not keys or template != "50383841da44f207c2963a785171af043576cd160e905140878537cf72dd4e78":
        raise ValueError("unapproved template or missing tokenizer")
    return {"tokenizer_metadata_sha256": h.hexdigest(), "fields": keys, "template_sha256": template}


if __name__ == "__main__":
    print(json.dumps(identity(Path(sys.argv[1])), indent=2))
