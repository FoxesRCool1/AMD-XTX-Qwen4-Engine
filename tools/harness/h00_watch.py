#!/usr/bin/env python3
"""Observer and fault barrier for todo/2026-12-16-h00.md (step 04). Linux on x86_64, no root, no install.

  python3 -IB tools/harness/h00_watch.py --log FILE [--block] [--rules JSON] -- COMMAND...

Replaces itself with COMMAND, so pid, terminal, signals and exit code are those of the program under test.
A separate tracer follows every child and thread with ptrace and writes one JSON line per file change, open,
program start, exit, signal and connection. A seccomp filter stops only these calls, the rest runs at full
speed. If the tracer dies, the kernel kills the observed programs: nothing continues unobserved.

--block   external connections and name lookups fail inside the kernel call. They still count as attempts.
--rules   [{"name", "calls", "path", "access", "nth", "keep", "when", "do"}]. `path` is a glob over the paths
          or the address of a call. The nth match (or every one from there with `keep`) does one of
            hold     stop this thread until the file LOG.NAME exists
            kill     SIGKILL for the process
            ENOSPC   or another errno name: the call does not run and returns this error
          `when` is enter (default) or exit. The calls in EXTRA (h00_calls.py) are traced only if a rule names them.
--skip    do not report these calls. Only for the control run, which has to notice the gap. They are still
          traced and refused, so nothing gets out that way.

The last line is {"kind": "end"}. Without it the log is incomplete. {"kind": "blind"} marks activity the
observer cannot follow (io_uring, 32-bit calls): the test is OPEN then, not passed. Sends over an already
connected socket, reads, writes and shared memory are not listed. Logs hold arguments and paths: keep them
in the private directory.
"""

import argparse
import contextlib
import ctypes
import errno
import fnmatch
import json
import os
import platform
import shutil
import signal
import struct
import sys
import time
import traceback

# Isolated mode leaves out the directory of the script.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import h00_calls as calls

libc = ctypes.CDLL(None, use_errno=True)
libc.ptrace.argtypes = [ctypes.c_long, ctypes.c_long, ctypes.c_void_p, ctypes.c_void_p]
libc.ptrace.restype = ctypes.c_long
CONT, GETREGS, SETREGS, SYSCALL, GETEVENTMSG = 7, 12, 13, 24, 0x4201
SEIZE, LISTEN, GET_SYSCALL_INFO = 0x4206, 0x4208, 0x420E
FORK, VFORK, CLONE, EXEC, SECCOMP, STOP = 1, 2, 3, 4, 7, 128
OPTIONS = 1 | sum(1 << e for e in (FORK, VFORK, CLONE, EXEC, SECCOMP)) | 1 << 20
RET_TRACE, RET_ALLOW = 0x7FF00000, 0x7FFF0000
BLOCKED = {"external": "ENETUNREACH", "name": "ECONNREFUSED"}


def ptrace(request, tid, address=0, data=0):
    """None if the thread is gone, which can happen between any two steps."""
    ctypes.set_errno(0)
    result = libc.ptrace(request, tid, address, data)
    if result == -1 and (code := ctypes.get_errno()):
        if code == errno.ESRCH:
            return None
        raise OSError(code, f"ptrace {request:#x} on {tid}: {os.strerror(code)}")
    return result


def message(tid):
    value = ctypes.c_ulong()
    ptrace(GETEVENTMSG, tid, 0, ctypes.addressof(value))
    return value.value


def syscall(tid):
    """Call number and arguments at the start, the result at the end. None if the thread is gone."""
    info = (ctypes.c_ulonglong * 11)()
    size = ctypes.sizeof(info)
    return ptrace(GET_SYSCALL_INFO, tid, size, ctypes.addressof(info)) and info[3:10]


class Tracer:
    def __init__(self, log, main, rules, block, skip, names):
        self.log, self.main, self.rules, self.block = log, main, rules, block
        self.skip = skip
        self.names, self.count = names, 0
        self.pending, self.held, self.groups = {}, {}, {main: main}
        self.alive = {main}

    def write(self, **event):
        if event.get("call") in self.skip:
            return
        self.count += 1
        event = {"t": round(time.monotonic(), 6), **event}
        self.log.write((json.dumps(event) + "\n").encode())

    def group(self, tid):
        """The process a thread belongs to."""
        if tid not in self.groups:
            self.groups[tid] = tid
            with contextlib.suppress(OSError), open(f"/proc/{tid}/status") as f:
                found = (int(x.split()[1]) for x in f if x.startswith("Tgid:"))
                self.groups[tid] = next(found)
            self.alive.add(self.groups[tid])
        return self.groups[tid]

    def rule(self, event, when):
        names = [*event.get("paths", ()), *event.get("real", ()), event.get("to", "")]
        for rule in self.rules:
            if (
                rule.get("when", "enter") == when
                and event["call"] in rule["calls"]
                and rule.get("access", event.get("access")) == event.get("access")
                and any(fnmatch.fnmatchcase(n, rule.get("path", "*")) for n in names)
            ):
                rule["seen"] = rule.get("seen", 0) + 1
                nth = rule.get("nth", 1)
                if rule["seen"] == nth or (rule.get("keep") and rule["seen"] > nth):
                    return rule
        return None

    def resume(self, tid, number=0):
        ptrace(SYSCALL if tid in self.pending else CONT, tid, 0, number)

    def act(self, tid, event, rule):
        """Returns True if the thread has to stay where it is."""
        event["rule"] = rule["name"]
        about = {k: event[k] for k in ("pid", "call")}
        self.write(kind="rule", name=rule["name"], do=rule["do"], **about)
        if rule["do"] == "hold":
            self.held[tid] = f"{self.log.name}.{rule['name']}"
        else:
            with contextlib.suppress(ProcessLookupError):
                os.kill(event["pid"], signal.SIGKILL)
        return rule["do"] == "hold"

    def refuse(self, tid, event, name):
        """Skips the call and lets it return an error."""
        regs = (ctypes.c_ulonglong * 27)()
        if ptrace(GETREGS, tid, 0, ctypes.addressof(regs)) is None:
            return
        # rax is the result. Without a number in orig_rax the kernel runs nothing.
        regs[10], regs[15] = 2**64 - getattr(errno, name), 2**64 - 1
        ptrace(SETREGS, tid, 0, ctypes.addressof(regs))
        self.write(**event, error=name, refused=True)
        ptrace(CONT, tid)

    def enter(self, tid):
        if message(tid):
            self.write(kind="blind", pid=self.group(tid), call="foreign call table")
            return self.resume(tid)
        if not (found := syscall(tid)):
            return None
        name, pid = self.names[found[0]], self.group(tid)
        try:
            event = calls.describe(tid, name, found[1:])
        except (OSError, struct.error) as e:
            if not syscall(tid):
                # Killed in the meantime. The call never runs, `gone` reports the end.
                return None
            # Bad addresses make the call fail as well, but the process may also hide its memory.
            event = {"kind": "blind", "call": name, "why": str(e)}
        if event is None:
            return self.resume(tid)
        event["pid"] = pid
        if "target" in event:
            target = event["target"]
            if self.groups.get(target) == pid:
                return self.resume(tid)
            event["own"] = self.groups.get(abs(target), abs(target)) in self.alive
        rule = self.rule(event, "enter")
        if name in calls.EXTRA and not rule:
            late = (r for r in self.rules if r.get("when") == "exit")
            if not any(name in r["calls"] for r in late):
                return self.resume(tid)
            event["quiet"] = True
        if rule and rule["do"] not in ("hold", "kill"):
            event["rule"] = rule["name"]
            return self.refuse(tid, event, rule["do"])
        if self.block and event.get("scope") in BLOCKED and name != "bind":
            return self.refuse(tid, event, BLOCKED[event["scope"]])
        self.pending[tid] = event
        if not (rule and self.act(tid, event, rule)):
            self.resume(tid)

    def leave(self, tid):
        event = self.pending.pop(tid, None)
        if event is None or not (found := syscall(tid)):
            return self.resume(tid)
        result = ctypes.c_longlong(found[0]).value
        quiet, event["error"] = event.pop("quiet", False), None
        if -4096 < result < 0:
            event["error"] = errno.errorcode.get(-result, f"restart {-result}")
        elif event["call"] in calls.OPENS and "sandbox" not in event:
            with contextlib.suppress(OSError):
                real = os.readlink(f"/proc/{tid}/fd/{result}")
                if real != event["paths"][0]:
                    event["real"] = [real]
        rule = self.rule(event, "exit")
        held = rule and self.act(tid, event, rule)
        if rule or not quiet:
            self.write(**event)
        if not held:
            self.resume(tid)

    def gone(self, tid, status):
        self.held.pop(tid, None)
        if event := self.pending.pop(tid, None):
            event.pop("quiet", None)
            self.write(**event, error="DIED")
        group = self.groups.pop(tid, tid)
        if group != tid:
            return
        self.alive.discard(tid)
        event = {"kind": "process", "call": "exit", "pid": tid}
        if os.WIFSIGNALED(status):
            event["signal"] = os.WTERMSIG(status)
        else:
            event["code"] = os.WEXITSTATUS(status)
        if tid == self.main:
            event |= {"main": True, "left": sorted(self.alive)}
        self.write(**event)

    def stopped(self, tid, status):
        number, event = os.WSTOPSIG(status), status >> 16
        if event == SECCOMP:
            return self.enter(tid)
        if number == signal.SIGTRAP | 0x80:
            return self.leave(tid)
        if event == STOP:
            self.group(tid)
            stops = (signal.SIGSTOP, signal.SIGTSTP, signal.SIGTTIN, signal.SIGTTOU)
            # A stopped process group stays stopped. Otherwise a new thread reports here.
            return ptrace(LISTEN, tid) if number in stops else self.resume(tid)
        if event == EXEC:
            if (former := message(tid)) != tid:
                # A thread called exec and took over the number of its process.
                self.pending.pop(tid, None)
                if event := self.pending.pop(former, None):
                    self.pending[tid] = event
                self.groups.pop(former, None)
            return self.resume(tid)
        if event in (FORK, VFORK, CLONE):
            new, parent = message(tid), self.group(tid)
            if self.group(new) == new:
                self.write(kind="process", call="start", pid=new, parent=parent)
            else:
                self.write(kind="thread", call="start", pid=parent)
            return self.resume(tid)
        return self.resume(tid, number)

    def run(self):
        while True:
            try:
                wait = 0x40000000 | (os.WNOHANG if self.held else 0)
                tid, status = os.waitpid(-1, wait)
            except ChildProcessError:
                break
            if not tid:
                for held in [t for t, f in self.held.items() if os.path.exists(f)]:
                    del self.held[held]
                    self.resume(held)
                time.sleep(0.001)
            elif os.WIFSTOPPED(status):
                self.stopped(tid, status)
            else:
                self.gone(tid, status)
        self.write(kind="end", events=self.count)


def install(numbers):
    """Stops these calls for the tracer, and everything from another system call table."""
    program = [(0x20, 0, 0, 4), (0x15, 1, 0, 0xC000003E), (0x06, 0, 0, RET_TRACE | 1)]
    program += [(0x20, 0, 0, 0), (0x35, 0, 1, 1 << 30), (0x06, 0, 0, RET_TRACE | 1)]
    program += [(0x15, len(numbers) - i, 0, n) for i, n in enumerate(numbers)]
    program += [(0x06, 0, 0, RET_ALLOW), (0x06, 0, 0, RET_TRACE)]
    code = ctypes.create_string_buffer(
        b"".join(struct.pack("HBBI", *i) for i in program)
    )
    header = struct.pack("HxxxxxxP", len(program), ctypes.addressof(code))
    zero = ctypes.c_ulong(0)
    for option, value, data in ((38, 1, zero), (22, 2, ctypes.c_char_p(header))):
        if libc.prctl(option, ctypes.c_ulong(value), data, zero, zero):
            raise OSError(ctypes.get_errno(), "seccomp filter refused")


def trace(args, main, names, log, hear, tell):
    """The tracer process. It shares neither session nor descriptors with the program under test."""
    null = os.open("/dev/null", os.O_RDWR)
    for fd in range(3):
        os.dup2(null, fd)
    keep = sorted({0, 1, 2, log.fileno(), hear, tell})
    for low, high in zip(keep, [*keep[1:], 1 << 16], strict=True):
        os.closerange(low + 1, high)
    os.chdir("/")
    os.write(tell, struct.pack("i", os.getpid()))
    os.read(hear, 1)
    skip = args.skip.split(",")
    tracer = Tracer(log, main, args.rules, args.block, skip, names)
    ptrace(SEIZE, main, 0, OPTIONS)
    tracer.write(kind="begin", pid=main, observer=os.getpid(), argv=args.command)
    os.write(tell, b"!")
    os.close(tell)
    tracer.run()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--log", required=True)
    parser.add_argument("--block", action="store_true")
    parser.add_argument("--rules", type=json.loads, default=[])
    parser.add_argument("--skip", default="")
    parser.add_argument("command", nargs="+")
    args = parser.parse_args()
    if platform.machine() != "x86_64" or sys.platform != "linux":
        sys.exit("OPEN: the observer knows only Linux on x86_64")
    command = shutil.which(args.command[0]) or sys.exit(f"not found: {args.command[0]}")
    wanted = {c for r in args.rules for c in r["calls"]}
    if unknown := wanted - {*calls.ALWAYS, *calls.EXTRA, "exec"}:
        sys.exit(f"unknown calls: {', '.join(sorted(unknown))}")
    chosen = calls.ALWAYS | {n: v for n, v in calls.EXTRA.items() if n in wanted}
    names = {v[0]: n for n, v in chosen.items()}
    log = open(os.path.abspath(args.log), "xb", buffering=0)  # noqa: SIM115
    (hear, to_tracer), (from_tracer, tell) = os.pipe(), os.pipe()
    this = os.getpid()
    if not os.fork():
        # Forked twice, so that the program under test does not get an extra child.
        os.setsid()
        if os.fork():
            os._exit(0)
        try:
            trace(args, this, names, log, hear, tell)
        except BaseException:  # noqa: BLE001
            broken = {"kind": "broken", "why": traceback.format_exc()}
            log.write((json.dumps(broken) + "\n").encode())
            os._exit(1)
        os._exit(0)
    os.close(tell)
    os.wait()
    # The tracer is no ancestor, so Yama needs this permission.
    (tracer,) = struct.unpack("i", os.read(from_tracer, 4))
    libc.prctl(0x59616D61, ctypes.c_ulong(tracer), *[ctypes.c_ulong(0)] * 3)
    os.write(to_tracer, b"!")
    if os.read(from_tracer, 1) != b"!":
        sys.exit(f"OPEN: the observer could not attach, see {args.log}")
    # Python ignores these two, the program under test must not inherit that.
    for ignored in (signal.SIGPIPE, signal.SIGXFSZ):
        signal.signal(ignored, signal.SIG_DFL)
    install(sorted(names))
    os.execv(command, args.command)


if __name__ == "__main__":
    main()
