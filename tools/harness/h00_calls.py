"""System calls the observer h00_watch.py stops, and how to read their arguments. Linux on x86_64."""

import contextlib
import ctypes
import fcntl
import ipaddress
import os
import struct
import time


def table(text):
    """`name number directory:path ...`. Both are argument positions. `-` as directory means the working
    directory, a path `-` means the descriptor itself. `flags=N` is the position of the open flags."""
    out = {}
    for line in text.split("\n"):
        if fields := line.split():
            specs = [
                tuple(None if x == "-" else int(x) for x in f.split(":"))
                for f in fields[2:]
                if ":" in f
            ]
            flags = next((int(f[6:]) for f in fields if f.startswith("flags=")), None)
            out[fields[0]] = (int(fields[1]), specs, flags)
    return out


OPENS = table("""
    open 2 -:0 flags=1
    openat 257 0:1 flags=2
    openat2 437 0:1 flags=2
    creat 85 -:0
""")
CHANGES = table("""
    rename 82 -:0 -:1
    renameat 264 0:1 2:3
    renameat2 316 0:1 2:3
    link 86 -:0 -:1
    linkat 265 0:1 2:3
    symlink 88 -:1
    symlinkat 266 1:2
    unlink 87 -:0
    unlinkat 263 0:1
    mkdir 83 -:0
    mkdirat 258 0:1
    rmdir 84 -:0
    mknod 133 -:0
    mknodat 259 0:1
    truncate 76 -:0
    ftruncate 77 0:-
    chmod 90 -:0
    fchmod 91 0:-
    fchmodat 268 0:1
    fchmodat2 452 0:1
    chown 92 -:0
    fchown 93 0:-
    lchown 94 -:0
    fchownat 260 0:1
    utime 132 -:0
    utimes 235 -:0
    futimesat 261 0:1
    utimensat 280 0:1
    setxattr 188 -:0
    lsetxattr 189 -:0
    fsetxattr 190 0:-
    setxattrat 463 0:1
    removexattr 197 -:0
    lremovexattr 198 -:0
    fremovexattr 199 0:-
""")
# Frequent calls. Traced only when a rule names them.
EXTRA = table("""
    write 1 0:-
    pwrite64 18 0:-
    writev 20 0:-
    pwritev 296 0:-
    pwritev2 328 0:-
    copy_file_range 326 2:-
    fallocate 285 0:-
    fsync 74 0:-
    fdatasync 75 0:-
    flock 73 0:-
    fcntl 72 0:-
""")
NETWORK = table("""
    connect 42
    bind 49
    sendto 44
    sendmsg 46
    sendmmsg 307
""")
STARTS = table("""
    execve 59 -:0
    execveat 322 0:1
""")
SIGNALS = table("""
    kill 62
    tkill 200
    tgkill 234
    pidfd_send_signal 424
""")
BLIND = table("io_uring_setup 425")
FILES = OPENS | CHANGES | EXTRA
ALWAYS = OPENS | CHANGES | NETWORK | STARTS | SIGNALS | BLIND
RESOLVERS = ("/run/systemd/resolve/", "/run/nscd/", "/var/run/nscd/", "/run/avahi-")
NAMESPACE = os.readlink("/proc/self/ns/mnt")


def signed(value):
    return ctypes.c_int(value & 0xFFFFFFFF).value


def memory(tid, address, size):
    with open(f"/proc/{tid}/mem", "rb", buffering=0) as f:
        f.seek(address)
        return f.read(size) or b""


def string(tid, address, limit=65536):
    out = b""
    while len(out) < limit:
        at = address + len(out)
        # Never read over a page border: the next page may not exist.
        part = memory(tid, at, 4096 - at % 4096)
        if not part or b"\0" in part:
            return out + part.split(b"\0")[0]
        out += part
    return out


def strings(tid, address, limit=4096):
    out = []
    while address and len(out) < limit:
        (pointer,) = struct.unpack("Q", memory(tid, address + 8 * len(out), 8))
        if not pointer:
            break
        out.append(os.fsdecode(string(tid, pointer)))
    return out


def path(tid, args, spec):
    base, name = spec
    raw = b"" if name is None or not args[name] else string(tid, args[name])
    if not raw.startswith(b"/"):
        at = -100 if base is None else signed(args[base])
        folder = f"/proc/{tid}/cwd" if at == -100 else f"/proc/{tid}/fd/{at}"
        start = os.readlink(folder.encode())
        raw = os.path.join(start, raw) if raw else start
    return os.fsdecode(os.path.normpath(raw))


def destination(raw):
    """Where a socket address leads: name (a lookup), loopback, unix, external or a local family."""
    family = struct.unpack_from("H", raw)[0] if len(raw) >= 2 else 0
    if family == 1:
        abstract = raw[2:3] == b"\0"
        name = raw[3:].rstrip(b"\0") if abstract else raw[2:].split(b"\0")[0]
        name = "@" * abstract + os.fsdecode(name)
        return {"scope": "name" if name.startswith(RESOLVERS) else "unix", "to": name}
    if family in (2, 10) and len(raw) >= (8 if family == 2 else 24):
        (port,) = struct.unpack_from(">H", raw, 2)
        ip = ipaddress.ip_address(raw[4:8] if family == 2 else raw[8:24])
        to = f"{ip}:{port}" if family == 2 else f"[{ip}]:{port}"
        ip = getattr(ip, "ipv4_mapped", None) or ip
        if port in (53, 853, 5353, 5355):
            return {"scope": "name", "to": to}
        local = ip.is_loopback or ip.is_unspecified
        return {"scope": "loopback" if local else "external", "to": to}
    scope = {0: "unspecified", 16: "netlink"}.get(family, "other")
    return {"scope": scope, "to": f"family {family}"}


def network(tid, name, args):
    if name in ("connect", "bind", "sendto"):
        address, size = args[4:6] if name == "sendto" else args[1:3]
        return destination(memory(tid, address, min(size, 128))) if address else None
    found = []
    for i in range(min(args[2], 1024) if name == "sendmmsg" else 1):
        address, size = struct.unpack("QI", memory(tid, args[1] + 64 * i, 12))
        if address:
            found.append(destination(memory(tid, address, min(size, 128))))
    worst = ("external", "name", "other")
    return min(
        found,
        key=lambda d: worst.index(d["scope"]) if d["scope"] in worst else 9,
        default=None,
    )


def file(tid, name, args):
    _, specs, where = FILES[name]
    event = {
        "kind": "file",
        "access": "write",
        "paths": [path(tid, args, s) for s in specs],
    }
    if name in OPENS:
        flags = os.O_CREAT | os.O_WRONLY | os.O_TRUNC if where is None else args[where]
        if name == "openat2":
            (flags,) = struct.unpack("Q", memory(tid, flags, 8))
        temporary = flags & os.O_TMPFILE == os.O_TMPFILE
        changing = flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC)
        event["access"] = "write" if changing or temporary else "read"
        event["create"] = bool(flags & os.O_CREAT or temporary)
    return event


def real(paths):
    """A name behind a linked directory is somewhere else than it looks."""
    found = [
        os.path.join(os.path.realpath(os.path.dirname(p)), os.path.basename(p))
        for p in paths
    ]
    return {} if found == paths else {"real": found}


def describe(tid, name, args):
    """One event without its result, or None if there is nothing to report. OSError if unreadable."""
    event = {"t": round(time.monotonic(), 6), "call": name}
    with contextlib.suppress(OSError):
        if os.readlink(f"/proc/{tid}/ns/mnt") != NAMESPACE:
            # Paths mean something else in there.
            event["sandbox"] = True
    if name == "fcntl" and args[1] != fcntl.F_SETLEASE:
        return None
    if name in FILES:
        event |= file(tid, name, args)
        if name in CHANGES and "sandbox" not in event:
            event |= real(event["paths"])
    elif name in NETWORK:
        if not (found := network(tid, name, args)):
            return None
        event |= {"kind": "net", **found}
    elif name in STARTS:
        at = 2 if name == "execveat" else 1
        event |= {"kind": "process", "call": "exec", "argv": strings(tid, args[at])}
        event["paths"] = [path(tid, args, STARTS[name][1][0])]
        event["env"] = sorted(v.split("=")[0] for v in strings(tid, args[at + 1]))
    elif name in SIGNALS:
        target = signed(args[0])
        if name == "pidfd_send_signal":
            with open(f"/proc/{tid}/fdinfo/{target}") as f:
                target = next(int(x.split()[1]) for x in f if x.startswith("Pid:"))
        number = signed(args[2 if name == "tgkill" else 1])
        event |= {"kind": "signal", "target": target, "signal": number}
    else:
        event["kind"] = "blind"
    return event
