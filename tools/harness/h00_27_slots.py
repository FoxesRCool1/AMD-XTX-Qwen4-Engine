"""M33. A local endpoint drops a seat between two isolated swarm jobs."""

import os
import time
from pathlib import Path

from h00_19_verify import result, sha
from swarm_cases import ENGINE, FLAGS, ORIGINAL, Roles
from test_cli import TestAgent


def check():
    start = time.monotonic()
    t = TestAgent()
    t.setUp()
    config = ENGINE.copy()
    order = []
    observed = []

    def serve(req):
        order.append(req["metadata"]["branch_id"].rsplit("_", 1)[-1])
        return roles(req)

    try:
        (t.project / "calc.py").write_text(ORIGINAL)
        flags = t.endpoint(serve, engine=config)
        for slots in [2, 1]:
            config["seqs"] = slots
            roles = Roles()
            order.clear()
            data = t.call(
                "swarm2", *FLAGS, *flags, "--session", f"job{slots}", "Fix add"
            )
            report = data["report"]
            assert data["status"]["current"] and report["green"]["passed"]
            assert roles.read["A"] == roles.read["B"]
            assert "return a + b" not in str(roles.calls["B"])
            assert (t.project / "calc.py").read_text() == ORIGINAL
            if slots == 1:
                assert report["width"] == 1 and order == list("PAAABBBCP"), order
                assert not any(
                    "swarm_pair" in q for group in roles.calls.values() for q in group
                )
            observed.append([slots, report["width"], "".join(order)])
        result(
            start,
            "M33",
            "loopback",
            sha(Path(os.environ["HARNESS_CLI"])),
            "2 advertised seats then 1 on same endpoint, isolated roles and green candidate",
            str(observed).encode(),
            test="check",
            orders=observed,
        )
    finally:
        t.doCleanups()


if __name__ == "__main__":
    check()
