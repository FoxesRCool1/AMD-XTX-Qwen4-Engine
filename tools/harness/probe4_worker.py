"""Private, synchronous client. Deadlines use the harness monotonic clock."""

import json
import os
import subprocess
import threading
from pathlib import Path
from time import monotonic_ns as now

from probe4_cases import ORDER, hashes, questions, verdict


def require(cond, reason):
    if not cond:
        raise ValueError(reason)


class Worker:
    def __init__(self, path, n, mtp, active):
        self.p = subprocess.Popen(
            [path, str(n), str(mtp)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            env=dict(os.environ, CRIMSON_PROBE4="shadow" if active else "off"),
        )
        self.ticket = 0
        self.lock = threading.Lock()
        try:
            self.info = json.loads(self.p.stdout.readline())
            expected = {
                "depth": n,
                "ctx": 262144,
                "hot": 106496,
                "mtp": mtp,
                "seqs": 1,
                "chunk": 2048,
                "kv": "q8",
                "shared": active,
                "raw_pair": active,
            }
            require(
                all(self.info[k] == v for k, v in expected.items())
                and "7900 XTX" in self.info["device"],
                "wrong worker profile",
            )
        except BaseException:
            self.close()
            raise

    def close(self):
        self.p.stdin.close()
        self.p.wait()
        self.p.stdout.close()

    def cancel(self):
        with self.lock:
            self.send("cancel", self.ticket - 1)

    def send(self, op, ticket, **kwargs):
        print(
            json.dumps(dict(epoch=self.info["epoch"], ticket=ticket, op=op, **kwargs)),
            file=self.p.stdin,
            flush=True,
        )

    def call(self, op, **kwargs):
        with self.lock:
            ticket = self.ticket
            self.ticket += 1
            self.send(op, ticket, **kwargs)
        receipt = json.loads(self.p.stdout.readline())
        require(
            receipt["ticket"] == ticket
            and (op == "follow" or receipt["epoch"] == self.info["epoch"]),
            "wrong release ticket",
        )
        return receipt

    def follow(self):
        r = self.call("follow")
        require(r["follow"] == self.info["reference"], "main continuation changed")
        return r["follow"]

    def group(self, op, case, order, cancel_after=None):
        start = now()
        views = questions(case, 29)
        digests = hashes(views)
        require(len(set(digests.values())) == 4 and order in ORDER, "bad fixture")
        build = now()
        receipts = []
        answers = {}
        scores = {}
        for batch in order if op == "serial" else [order]:
            r = self.call(
                op, questions=[views[k] for k in batch], cancel_after=cancel_after
            )
            released = now()
            if r.get("aborted"):
                require(
                    all(
                        r["after"][k] == self.info["warm"][k]
                        for k in ("bytes", "buffers")
                    ),
                    "aborted group leak",
                )
                return {"aborted": True, "release_ns": released, "start_ns": start}
            receipts.append(r)
            require(
                len(r["rows"]) == len(batch) and r["suffix"] == [128] * len(batch),
                "missing scores",
            )
            require(
                all(r["after"][k] == r["before"][k] for k in ("bytes", "buffers")),
                "leak",
            )
            for key, row in zip(batch, r["rows"]):
                if row["finish"] == "score":
                    a, b = row["scores"]
                    scores[key] = [a, b]
                    answers[key] = "A" if a > b else "B" if a < b else None
                else:
                    answers[key] = row["answer"]
        outcome = verdict(answers)
        elapsed = now() - start
        return {
            "start_ns": start,
            "build_ns": build - start,
            "release_ns": released,
            "elapsed_ns": elapsed,
            "hashes": digests,
            "answers": answers,
            "scores": scores,
            "verdict": outcome,
            "receipts": receipts,
        }


def smoke(path, n, mtp, count):
    w = Worker(path, n, mtp, True)
    try:
        print(json.dumps(w.info), flush=True)
        for i in range(count):
            order = ORDER[i % 24]
            ref = None
            for op in (
                "reference",
                "reference",
                "single",
                "shared",
                "fork",
                "serial",
                "text",
                "shared_text",
            ):
                r = w.group(op, i, order)
                r.update(op=op, case=i, order=order, follow=w.follow())
                print(json.dumps(r), flush=True)
                if op in ("reference", "single", "shared"):
                    if ref is None:
                        ref = r["scores"]
                    require(r["scores"] == ref, "raw score mismatch")
            for k in range(1, 5):
                r = w.group("shared", i, order, k)
                require(r.get("aborted"), "failure injection")
                print(json.dumps(dict(r, after=k, follow=w.follow())), flush=True)
    finally:
        w.close()


if __name__ == "__main__":
    import sys

    smoke(Path(sys.argv[1]), *map(int, sys.argv[2:]))
