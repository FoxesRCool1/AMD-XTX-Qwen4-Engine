"""M42. Repeat the step 07 syscall fault matrix with real packed projections."""

import sys
import time
from pathlib import Path

from h00_19_verify import result, sha
from h00_checks import finish, rows
from h00_store_upgrade import back, failing, interrupted, reading, writing

if __name__ == "__main__":
    cli, old, output = (Path(a).resolve() for a in sys.argv[1:])
    start = time.monotonic()
    reading(cli, "v6")
    writing(cli, "v6")
    back(cli, "v6", old)
    interrupted(cli, "v6")
    failing(cli, "v6")
    if code := finish(output):
        sys.exit(code)
    counts = [sum(row["steps"].values()) for row in rows if "steps" in row]
    assert len(rows) == 6 and len(counts) == 3 and min(counts) > 40
    result(
        start,
        "M42",
        "format-6",
        sha(cli),
        "retry after SIGKILL, ENOSPC and EIO preserved the original and unique event IDs",
        output.read_bytes(),
        test="interrupted+failing",
        seed=None,
        counts=counts,
        prior=sha(old / "v6"),
    )
