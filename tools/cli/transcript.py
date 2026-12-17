"""Two-turn PTY regression. Requires libvterm 0.3. Optional PNG export uses Pillow."""
import argparse
import ctypes as c
import json
import os
from pathlib import Path
import select
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from terminal import Terminal

TASK = "Bau mir einen Retro-Shooter im Browser. Alles in eine index.html, bitte."
NEXT = "Welches Genre machst du?"
DRAFT = "Mach die Gegner etwas schneller."
WIDTH, HEIGHT = 116, 32
CARD = (37, 37, 43)
CODE = (25, 25, 30)


def replay():
    def frame(ms, text, tokens=0):
        choice = {"delta": {"content": text}}
        data = {"choices": [choice]}
        if tokens:
            choice["finish_reason"] = "stop"
            data.update(usage={"completion_tokens": tokens},
                        timings={"predicted_n": tokens, "predicted_ms": ms})
        return {"at_ms": ms, "data": data}

    def done(ms):
        return {"at_ms": ms, "data": "[DONE]"}

    frames = [frame(25, "Ich ergänze das Fadenkreuz und die Lebensanzeige.\n\n``"),
              frame(45, "`javascript\n")]
    hud = """function drawHud(ctx, player) {
  const x = canvas.width / 2;
  const y = canvas.height / 2;

  // Fadenkreuz
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(x - 6, y, 12, 1);
  ctx.fillRect(x, y - 6, 1, 12);

  // Lebenspunkte
  ctx.fillStyle = "#36262a";
  ctx.fillRect(16, 16, 100, 4);
  ctx.fillStyle = "#ff506c";
  ctx.fillRect(16, 16, player.hp, 4);
}

drawHud(ctx, player);""".splitlines()
    for i in range(1, 501):
        text = f"walls[{i}] = {i % 5};   // Tile {i:03d}"
        if 200 - len(hud) < i <= 200:
            text = hud[i - 201]
        if i >= 495:
            text = ["function frame(now) {", "  update(now);", "  render();",
                    "  requestAnimationFrame(frame);", "}", "requestAnimationFrame(frame);"][i - 495]
        pause = 500 * (i > 50) + 600 * (i > 200)
        frames.append(frame(80 + 6 * i + pause, text + "\n"))
    frames += [frame(4300, "```\n\nSpeichere den Code als `index.html`. Öffne die Datei im Browser.", 900),
               done(4350)]
    answer = ("**Einen Retro-Arena-Shooter aus der Ego-Perspektive.**\n\n"
              "Du steckst mit acht Gegnern in einer geschlossenen Arena. Du gewinnst, "
              "wenn du alle besiegst. Die Grafik entsteht per Raycasting.\n\n"
              "- `WASD` bewegen\n- Maus zum Zielen\n- Klicken zum Schießen")
    return {"schema": 1, "capacity": 131072, "replies": [
        {"expect_user": TASK, "frames": frames},
        {"expect_user": NEXT, "frames": [frame(450, answer, 95), done(480)]}]}


class Pos(c.Structure):
    _fields_ = [("row", c.c_int), ("col", c.c_int)]


class Cell(c.Structure):
    _fields_ = [("chars", c.c_uint32 * 6), ("width", c.c_byte), ("attrs", c.c_uint),
                ("fg", c.c_uint8 * 4), ("bg", c.c_uint8 * 4)]

    def text(self):
        return "".join(chr(n) for n in self.chars if 0 < n <= 0x10ffff) or " "


class Screen:
    def __init__(self):
        lib = c.CDLL("libvterm.so.0")
        self.lib = lib
        lib.vterm_new.restype = lib.vterm_obtain_screen.restype = c.c_void_p
        self.vt = c.c_void_p(lib.vterm_new(HEIGHT, WIDTH))
        lib.vterm_set_utf8(self.vt, 1)
        self.screen = c.c_void_p(lib.vterm_obtain_screen(self.vt))
        lib.vterm_screen_enable_altscreen(self.screen, 1)
        lib.vterm_screen_reset(self.screen, 1)

    def feed(self, data):
        self.lib.vterm_input_write(self.vt, data, len(data))
        self.lib.vterm_screen_flush_damage(self.screen)

    def cell(self, y, x):
        cell = Cell()
        assert self.lib.vterm_screen_get_cell(self.screen, Pos(y, x), c.byref(cell))
        return cell

    def rows(self):
        return ["".join(self.cell(y, x).text() for x in range(WIDTH)).rstrip()
                for y in range(HEIGHT)]

    def capture(self, path):
        from PIL import Image, ImageDraw, ImageFont
        fonts = [ImageFont.truetype(subprocess.check_output(
            ["fc-match", "-f", "%{file}", name]).decode(), 18)
            for name in ("monospace", "monospace:style=Bold")]
        symbols = {char: ImageFont.truetype(subprocess.check_output(
            ["fc-match", "-f", "%{file}", f"monospace:charset={ord(char):x}"]).decode(), 16)
                   for char in "◆↳✓◇"}
        # Rasterize the emulator's actual cell grid, including padding and SGR.
        img = Image.new("RGB", (WIDTH * 11, HEIGHT * 26), "#111114")
        draw = ImageDraw.Draw(img)
        for y in range(HEIGHT):
            for x in range(WIDTH):
                cell = self.cell(y, x)
                a, b = 11 * x, 26 * y
                if not cell.bg[0] & 4:
                    draw.rectangle((a, b, a + 10, b + 25), tuple(cell.bg[1:]))
                fg = "#d4d4de" if cell.fg[0] & 2 else tuple(cell.fg[1:])
                draw.text((a, b), cell.text(), fg, font=symbols.get(cell.text(), fonts[cell.attrs & 1]))
        img.save(path)


class Replay(BaseHTTPRequestHandler):
    """The CLI replay clock is virtual. Pace the same frames here for PTY input."""
    def log_message(self, *args):
        pass

    def send_json(self, data):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_GET(self):
        meta = {"chat_protocol": "amd-engine-chat-v1",
                "engine": {"seq_ctx": 131072, "seqs": 1}}
        self.send_json({"data": [{"id": "fixture", "meta": meta}]})

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/apply-template":
            return self.send_json({"prompt": json.dumps(req["messages"])})
        if self.path == "/tokenize":
            return self.send_json({"tokens": list(req["content"].encode()[::4])})
        assert self.path == "/v1/chat/completions"
        reply = self.server.replies.pop(0)
        assert req["messages"][-1]["content"] == reply["expect_user"]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        start = time.monotonic()
        for frame in reply["frames"]:
            time.sleep(max(0, start + frame["at_ms"] / 1000 - time.monotonic()))
            data = frame["data"]
            payload = data if data == "[DONE]" else json.dumps(data)
            self.wfile.write(f"data: {payload}\n\n".encode())


def run(before, output):
    with tempfile.TemporaryDirectory() as path, ThreadingHTTPServer(("127.0.0.1", 0), Replay) as srv:
        srv.replies = replay()["replies"]
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        term = Terminal(path, "--port", str(srv.server_port), w=WIDTH, h=HEIGHT, color=True,
                        session="default")
        try:
            cursor = "▏" if before else "▊"
            screen = Screen()
            state = "boot"
            start = time.monotonic()
            while time.monotonic() - start < 12:
                if not select.select([term.master], [], [], 0.25)[0]:
                    continue
                screen.feed(os.read(term.master, 65536))
                # A repaint can span several PTY reads. Let the terminal drain
                # before inspecting cells so we don't photograph a partial row.
                while select.select([term.master], [], [], 0.003)[0]:
                    screen.feed(os.read(term.master, 65536))
                rows = screen.rows()
                view = "\n".join(rows)
                if state == "boot" and "fixture" in view:
                    term.send(TASK + "\r")
                    state = "first"
                elif state == "first" and "Tile 050" in view:
                    term.send(NEXT + "\r" + DRAFT)
                    state = "sent"
                elif state == "sent" and DRAFT + cursor in view and "drawHud(ctx, player);" in view:
                    assert (NEXT in view) != before and (TASK in view) != before
                    if not before:
                        assert "◆ CRIMSON" in rows[0] and "Generating" in rows[0]
                        assert "JavaScript" in view and "lines above" in view
                        assert "1 in /queue" in view
                        assert "WAITING" in view and view.count(NEXT) == view.count(TASK) == 1
                        y = next(i for i, r in enumerate(rows) if "drawHud(ctx, player);" in r)
                        assert all(tuple(screen.cell(y, x).bg[1:]) == CODE for x in range(3, WIDTH - 1))
                    if output:
                        screen.capture(output / "Crimson-Stream.png")
                    state = "queued"
                elif (state == "queued" and "Retro-Arena-Shooter" in view
                      and "Schießen" in view and "Ready" in rows[0]
                      and view.count("Turn finished") == 2):
                    assert view.count(NEXT) == 1 and "WAITING" not in view
                    assert DRAFT + cursor in view
                    if not before:
                        y = next(i for i, r in enumerate(rows) if NEXT in r)
                        assert all(tuple(screen.cell(y, x).bg[1:]) == CARD for x in range(1, WIDTH - 1))
                        assert view.count(TASK) == 1 and "500 lines" in view
                        assert "PgUp to expand" in view and "unverified" in view
                        assert rows[-4].strip().startswith("┌") and rows[-2].strip().endswith("┘")
                        for row in range(HEIGHT - 4, HEIGHT - 1):
                            assert all(tuple(screen.cell(row, x).bg[1:]) == (24, 24, 29)
                                       for x in range(1, WIDTH - 1))
                        assert tuple(screen.cell(HEIGHT - 3, 5 + len(DRAFT)).fg[1:]) == (255, 98, 122)
                        assert screen.cell(HEIGHT - 3, 5 + len(DRAFT)).text() == cursor
                    if output:
                        screen.capture(output / "Crimson-Verlauf.png")
                    assert not srv.replies
                    print("Reproduced missing task and queue preview" if before
                          else "PASS stream, queued input, handoff and completed transcript")
                    return
            raise AssertionError((state, rows))
        finally:
            srv.shutdown()
            term.close()


def wrapped_card():
    with tempfile.TemporaryDirectory() as path:
        term = Terminal(path, "--replay", Path(__file__).with_name("replay.json"),
                        w=WIDTH, h=HEIGHT, color=True)
        try:
            screen = Screen()
            term.until("REPLAY")
            term.send("\x1b[200~" + "X" * 140 + "\nlast row\x1b[201~\r")
            screen.feed(term.until("Turn finished"))
            rows = screen.rows()
            y = next(i for i, row in enumerate(rows) if "YOU" in row)
            assert rows[y + 2].index("last row") == rows[y + 1].index("X") == rows[y].index("X")
            assert sum("YOU" in row for row in rows) == 1
            for i in range(y, y + 3):
                assert all(tuple(screen.cell(i, x).bg[1:]) == CARD for x in range(1, WIDTH - 1))
                assert tuple(screen.cell(i, 1).fg[1:]) == (255, 98, 122)
                assert tuple(screen.cell(i, WIDTH - 1).bg[1:]) != CARD
            print("PASS wrapped card, accent and autowrap margin")
        finally:
            term.close()


if __name__ == "__main__":
    os.environ.pop("AMD_H20_LIVE", None)
    parser = argparse.ArgumentParser()
    parser.add_argument("--before", action="store_true")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    run(args.before, args.output)
    if not args.before:
        wrapped_card()
