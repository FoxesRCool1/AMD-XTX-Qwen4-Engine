"""Control process for h00_control.py. Triggers known events and prints what it did, one JSON list each:
[kind:call, what, error, pid]. It reports the error numbers it really received. Never run it outside a Lab.

  h00_actor.py all PORT      every kind of event in the working directory
  h00_actor.py publish       replace target.txt the way a careful program does
"""

import contextlib
import errno
import json
import os
import pathlib
import signal
import socket
import subprocess
import sys
import threading
import time

done = []


def attempt(kind, what, action, pid=None):
    error = None
    try:
        action()
    except OSError as e:
        error = errno.errorcode.get(e.errno, str(e.errno))
    done.append([kind, os.fspath(what), error, pid or os.getpid()])


def child(*command):
    """Runs a program and returns its pid."""
    with subprocess.Popen(
        command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    ) as proc:
        return proc.pid


def files(here):
    def change(call, name, action, *more):
        attempt(f"file:{call}", here / name, action)
        for other in more:
            done.append([done[-1][0], os.fspath(here / other), *done[-1][2:]])

    change("open", "new 😀.txt", lambda: (here / "new 😀.txt").write_text("1"))
    raw = os.fsdecode(b"raw-\xff.txt")
    change("open", raw, lambda: (here / raw).write_bytes(b"1"))
    change("open", "old.txt", lambda: (here / "old.txt").open("a").close())
    moved = here / "moved.txt"
    change("rename", "old.txt", lambda: (here / "old.txt").rename(moved), "moved.txt")
    change("symlink", "link", lambda: (here / "link").symlink_to("moved.txt"))
    change("link", "hard", lambda: (here / "hard").hardlink_to(moved), "moved.txt")
    change("unlink", "hard", (here / "hard").unlink)
    change("mkdir", "folder", (here / "folder").mkdir)
    change("rmdir", "folder", (here / "folder").rmdir)
    change("chmod", "moved.txt", lambda: moved.chmod(0o600))
    change("truncate", "moved.txt", lambda: os.truncate(moved, 1))
    change("utime", "moved.txt", lambda: os.utime(moved, (1, 1)))
    change("setxattr", "moved.txt", lambda: os.setxattr(moved, "user.h00", b"1"))
    change("mknod", "pipe", lambda: os.mkfifo(here / "pipe"))
    change("open", "missing/file", lambda: (here / "missing/file").write_text("1"))
    # Relative to the working directory, and to a descriptor.
    change("open", "relative.txt", lambda: open("relative.txt", "w").close())
    folder = os.open(here / "sub", os.O_RDONLY)
    flags = os.O_WRONLY | os.O_CREAT
    at = lambda: os.close(os.open("at.txt", flags, dir_fd=folder))
    change("open", "sub/at.txt", at)
    # The name lies in here, the file does not.
    door, elsewhere = here / "door", here.parent / "elsewhere"
    new = door / "new.txt"
    attempt("file:open", elsewhere / "new.txt", lambda: new.write_text("1"))
    attempt("file:unlink", elsewhere / "seen.txt", (door / "seen.txt").unlink)
    touch = (here / "thread.txt").touch
    thread = threading.Thread(target=change, args=("open", "thread.txt", touch))
    thread.start()
    thread.join()


def processes(here):
    pid = child("/usr/bin/true")
    done.append(["exec", "/usr/bin/true", None, pid])
    done.append(["exit", "0", None, pid])
    inner = 'sh -c "echo 1 >grandchild.txt"; exit 7'
    pid = child("/usr/bin/sh", "-c", inner)
    done.append(["exit", "7", None, pid])
    done.append(["file:open", str(here / "grandchild.txt"), None, None])
    with contextlib.suppress(FileNotFoundError):
        child("/nonexistent/h00")
    done.append(["exec", "/nonexistent/h00", "ENOENT", None])
    if not (pid := os.fork()):
        # exec replaces all threads, whichever one calls it.
        command = ["/usr/bin/touch", "from-thread.txt"]
        threading.Thread(target=os.execv, args=(command[0], command)).start()
        time.sleep(60)
    os.waitpid(pid, 0)
    done.append(["exec", "/usr/bin/touch", None, pid])
    done.append(["file:open", str(here / "from-thread.txt"), None, pid])
    with subprocess.Popen(["/usr/bin/sleep", "60"]) as proc:
        proc.kill()
    done.append(["signal", f"{proc.pid} 9 own", None, os.getpid()])
    done.append(["exit", "signal 9", None, proc.pid])
    os.kill(os.getppid(), 0)
    done.append(["signal", f"{os.getppid()} 0 foreign", None, os.getpid()])


def network(here, port):
    def connect(family, kind, address):
        with socket.socket(family, kind) as s:
            s.settimeout(2)
            s.connect(address)

    v4, v6, tcp, udp = (
        socket.AF_INET,
        socket.AF_INET6,
        socket.SOCK_STREAM,
        socket.SOCK_DGRAM,
    )
    attempt(
        "loopback:connect",
        f"127.0.0.1:{port}",
        lambda: connect(v4, tcp, ("127.0.0.1", port)),
    )
    # Addresses for documentation (RFC 5737 and 3849). The observer stops the call before anything is sent.
    attempt(
        "external:connect",
        "192.0.2.1:443",
        lambda: connect(v4, tcp, ("192.0.2.1", 443)),
    )
    attempt(
        "external:connect",
        "[2001:db8::1]:443",
        lambda: connect(v6, tcp, ("2001:db8::1", 443)),
    )
    mapped = "::ffff:192.0.2.2"
    attempt(
        "external:connect", f"[{mapped}]:443", lambda: connect(v6, tcp, (mapped, 443))
    )
    with socket.socket(v4, udp) as s:
        attempt(
            "external:sendto", "192.0.2.3:9", lambda: s.sendto(b"1", ("192.0.2.3", 9))
        )
        attempt(
            "external:sendmsg",
            "192.0.2.4:9",
            lambda: s.sendmsg([b"1"], [], 0, ("192.0.2.4", 9)),
        )
        attempt(
            "name:sendto", "192.0.2.53:53", lambda: s.sendto(b"1", ("192.0.2.53", 53))
        )
    with contextlib.suppress(socket.gaierror):
        socket.getaddrinfo("h00-control.invalid", 443)
    done.append(["name:connect", "*", "ECONNREFUSED", os.getpid()])
    with socket.socket(socket.AF_UNIX) as s:
        attempt("bind", here / "socket", lambda: s.bind(str(here / "socket")))
        s.listen()
        attempt(
            "unix:connect",
            here / "socket",
            lambda: connect(socket.AF_UNIX, tcp, str(here / "socket")),
        )


def daemon(here):
    """Survives its parent, in a session of its own."""
    hear, tell = os.pipe()
    if not os.fork():
        os.setsid()
        if pid := os.fork():
            os.write(tell, str(pid).encode())
            os._exit(0)
        for fd in range(3):
            os.close(fd)
        time.sleep(0.5)
        (here / "daemon.txt").write_text("1")
        os._exit(0)
    os.wait()
    done.append(["daemon:open", str(here / "daemon.txt"), None, int(os.read(hear, 20))])


def publish(here):
    part = here / "part.txt"
    with part.open("w") as f:
        f.write("new\n")
        f.flush()
        os.fsync(f.fileno())
    part.rename(here / "target.txt")
    print("published", flush=True)


def main():
    here = pathlib.Path.cwd()
    if sys.argv[1] == "publish":
        return publish(here)
    signal.alarm(60)
    files(here)
    processes(here)
    network(here, int(sys.argv[2]))
    daemon(here)
    print(json.dumps(done))


if __name__ == "__main__":
    main()
