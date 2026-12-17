"""Both the released Python API and an independent NumPy sum over the pinned I8 rows."""

import numpy as np
from collect import encode
from common import assets

FIXTURES = [
    "",
    "Grüße, Öl & Äpfel",
    "Chcek die Tests nochmal 😅",
    "def add(a,b):\n    return a+b",
    "Ist this working?",
    "ich sehe dich",
    "dich sehe ich",
    "Start " + "test " * 800 + "Schluss",
    "no",
    "a" * 3000,
]


def check(cfg):
    from model2vec import StaticModel

    base = assets(cfg)
    model = StaticModel.from_pretrained(str(base.resolve()))
    if model.embedding.dtype != np.int8 or model.embedding.shape != (250000, 256):
        raise ValueError("unexpected reference")
    vectors = encode(
        cfg, [{"text": t, "previous": t if i % 2 else None} for i, t in enumerate(FIXTURES)]
    )
    maxabs = 0.0
    cosine = 1.0
    for i, (text, v) in enumerate(zip(FIXTURES, vectors, strict=True)):
        ids = model.tokenizer.encode(text, add_special_tokens=False).ids
        ids = [t for t in ids if t != model.tokenizer.token_to_id("[UNK]")]
        if len(ids) > 256:
            ids = ids[:128] + ids[-128:]
            ref = model.embedding[ids].astype(np.float32).mean(axis=0)
            ref /= np.linalg.norm(ref) or 1
        else:
            ref = model.encode([text], max_length=None)[0] if ids else np.zeros(256)
        x = np.array(v["values"][:256])
        if len(v["values"]) != 544 or not np.isfinite(x).all() or not np.isfinite(ref).all():
            raise ValueError("nonfinite or dimension")
        if not np.allclose(v["values"][256:512], x if i % 2 else 0):
            raise ValueError("previous")
        if not np.isclose(np.linalg.norm(x), 1 if ids else 0, atol=1.0e-5):
            raise ValueError("norm")
        if ids:
            cosine = min(cosine, float(x @ ref / np.linalg.norm(x) / np.linalg.norm(ref)))
        maxabs = max(maxabs, float(abs(x - ref).max()))
    if maxabs > cfg["policy"]["embedding_atol"] or cosine < cfg["policy"]["cosine_min"]:
        raise ValueError((maxabs, cosine))
    return {"status": "passed", "n": len(vectors), "max_abs": maxabs, "min_cosine": cosine}
