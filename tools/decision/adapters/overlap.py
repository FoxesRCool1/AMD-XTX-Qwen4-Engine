"""Private operator only. Counts are the sole public result."""

import hashlib
import re
from collections import Counter


def shingles(text):
    words = re.findall(r"\w+", text.casefold())
    parts = {" ".join(words[i : i + 5]) for i in range(max(1, len(words) - 4))}
    return {hashlib.sha256(s.encode()).digest() for s in parts if s}


def collisions(development, private, aliases):
    def item(r):
        repo = r["repo"].lower().removesuffix(".git")
        repo = aliases.get(repo, repo)
        if not repo or not r["commit_family"] or not r["statement"] or not r["patch"]:
            raise ValueError("unverified provenance")
        return repo, r["commit_family"], shingles(r["statement"]), shingles(r["patch"])

    reference = [item(r) for r in development]
    dev_count = len(reference)
    counts = Counter()
    for r in private:
        a = item(r)
        flags = set()
        for idx, b in enumerate(reference):
            for j, name in enumerate(("repo", "commit_family")):
                if a[j] == b[j] and (j != 0 or idx < dev_count):
                    flags.add(name)
            for j, name in enumerate(("statement", "patch"), start=2):
                if not a[j] or not b[j]:
                    raise ValueError("unfingerprintable content")
                if len(a[j] & b[j]) >= 0.8 * len(a[j] | b[j]):
                    flags.add(name)
        counts.update(flags)
        counts["overlap"] += int(bool(flags))
        reference.append(a)
    return dict(counts)
