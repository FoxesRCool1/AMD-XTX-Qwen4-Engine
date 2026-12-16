"""Offline checks for the G3 cancel-and-retry workload. Run python3 -IB tools/test_soak.py."""
import contextlib
import http.client
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import soak

DELTA = b'data: {"choices":[{"delta":{"content":"x"},"finish_reason":null}]}\n\n'
FINISH = b'data: {"choices":[{"delta":{},"finish_reason":"stop"}]}\n\n'
ANSWER = b'{"choices":[{"message":{"content":"ok"}}]}'


def response(payload, status=200, mime="text/event-stream", split=False):
    """Feed the standard HTTP parser real chunk framing, including split data lines."""
    pieces = [payload[:3], payload[3:]] if split else [payload]
    raw = f"HTTP/1.1 {status} test\r\nContent-Type: {mime}\r\nTransfer-Encoding: chunked\r\n\r\n".encode()
    for part in pieces:
        raw += b"%x\r\n" % len(part) + part + b"\r\n"
    buf = io.BufferedReader(io.BytesIO(raw + b"0\r\n\r\n"))
    r = http.client.HTTPResponse(SimpleNamespace(makefile=lambda *_: buf))
    r.begin()
    return r


class Cancellation(unittest.TestCase):
    def exercise(self, stream, retry=200, answer=ANSWER):
        """Stop after the first scheduled cancellation and the following turn."""
        with tempfile.TemporaryDirectory() as tmp:
            args = SimpleNamespace(out=tmp, url="http://localhost", minutes=120, seed=7,
                                   tokens=1024, timeout=1, model="test", max_prompt=200000, images=False)
            with patch.object(soak, "Card"):
                client = soak.Soak(args, io.StringIO())
            Path(tmp, "samples.csv").write_text("t,vram_mib,gtt_mib,server_rss_mib\n")
            client.base = client.memory = {"messages": []}
            client.chunk = lambda: "test"
            sent = []

            def request(method, path, body, headers):
                sent.append(json.loads(body))

            def getresponse():
                if sent[-1].get("stream"):
                    if isinstance(stream, Exception):
                        raise stream
                    return stream
                if len(sent) == 12:  # eight turns, two memory requests, cut and retry
                    client.stop.set()
                    return response(answer, retry, "application/json")
                return response(ANSWER, mime="application/json")

            with (patch.object(soak.http.client, "HTTPConnection") as conn,
                  patch.object(soak.time, "sleep"),
                  contextlib.redirect_stdout(io.StringIO())):
                conn.return_value.request.side_effect = request
                conn.return_value.getresponse.side_effect = getresponse
                passed = client.summary(client.run())
            rows = list(map(json.loads, client.rows.getvalue().splitlines()))
            self.assertEqual(len(rows), 12)
            self.assertEqual(sent[-2], dict(sent[-1], stream=True))
            self.assertEqual(rows[-2]["kind"], "cancel")
            self.assertEqual(rows[-1]["kind"], "turn")
            return passed, client.count, rows[-2], rows[-1]

    def test_disconnect_and_retry(self):
        stream = response(b": keep-alive\n\n" + DELTA * 24 + FINISH, split=True)
        passed, count, cut, turn = self.exercise(stream)
        self.assertTrue(passed)
        self.assertTrue(stream.isclosed())
        self.assertEqual(cut["events"], 24)
        self.assertTrue(turn["after_cancel"])
        self.assertEqual(count["recovered"], 1)

    def test_bad_stream_cannot_be_recovered_by_a_good_reply(self):
        for name, stream in [
            ("transport", ConnectionResetError()),
            ("unavailable", response(b"busy", 503)),
            ("wrong type", response(DELTA * 24, mime="application/json")),
            ("eof", response(DELTA * 23)),
            ("done", response(DELTA * 23 + b"data: [DONE]\n\n")),
            ("finished", response(DELTA * 23 + FINISH)),
            ("error", response(DELTA * 23 + b'data: {"error":{}}\n\n')),
            ("bad data", response(DELTA * 23 + b"data: {\n\n")),
        ]:
            with self.subTest(name=name):
                passed, count, cut, turn = self.exercise(stream)
                self.assertFalse(passed)
                self.assertEqual(count["failed"], 1)
                self.assertEqual(count["recovered"], 0)
                self.assertIn("error", cut)
                self.assertFalse(turn["after_cancel"])

    def test_failed_retry(self):
        for status, answer in [(500, ANSWER), (200, b'{"error":"failed"}'), (200, b'{"choices":[]}')]:
            with self.subTest(status=status, answer=answer):
                passed, count, _, turn = self.exercise(response(DELTA * 24), status, answer)
                self.assertFalse(passed)
                self.assertTrue(turn["after_cancel"])
                self.assertEqual(count["failed"], 1)
                self.assertEqual(count["recovered"], 0)


if __name__ == "__main__":
    unittest.main()
