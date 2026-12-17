"""T10. Run in a Windows console with an idle test GPU and a same-volume TMP."""

import os
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def main():
    if sys.platform != "win32":
        raise SystemExit("BLOCKED: T10 requires a Windows console")
    from gpu import MODEL, SERVER, answer, emit, port_for_test, request

    suffix = "-00001-of-00002.gguf"
    if not MODEL.name.endswith(suffix):
        raise SystemExit("select the first shard")
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        tmp = root / "temp"
        tmp.mkdir()
        files = []
        # Never rename or remove the selected source entries. No model copies.
        for n in (1, 2):
            end = f"-{n:05}-of-00002.gguf"
            path = root / ("模型 test" + end)
            os.link(MODEL.with_name(MODEL.name.removesuffix(suffix) + end), path)
            files.append(path)
        port = port_for_test()
        env = dict(
            os.environ,
            HOME=work,
            USERPROFILE=work,
            TEMP=str(tmp),
            TMP=str(tmp),
            AMD_ENGINE_MODEL=str(files[0]),
        )
        for name in ("AMD_ENGINE_NGRAM", "AMD_DECISION", "AMD_SWARM"):
            env.pop(name, None)
        p = subprocess.Popen(
            [
                SERVER,
                "--host",
                "127.0.0.1",
                "--port",
                str(port),
                "--offline",
                "--seqs",
                "1",
                "--ctx",
                "65536",
                "--kv",
                "q8",
            ],
            creationflags=subprocess.CREATE_NEW_PROCESS_GROUP,
            cwd=root,
            env=env,
        )
        try:
            end = time.monotonic() + 45
            while p.poll() is None and time.monotonic() < end:
                try:
                    if request(port)["status"] == "ok":
                        break
                except ConnectionRefusedError:
                    time.sleep(0.05)
            else:
                raise RuntimeError("no healthy server")
            answer(port)
            assert request(port)["loaded"]
            p.send_signal(signal.CTRL_BREAK_EVENT)
            assert p.wait(timeout=45) == 0
            for path in files:
                path.rename(path.with_suffix(".closed")).unlink()
            tmp.rename(root / "closed").rmdir()
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
    emit(test="T10", loaded=True, renamed=True, removed=True)


if __name__ == "__main__":
    main()
