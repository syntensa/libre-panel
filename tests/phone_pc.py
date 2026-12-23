"""A stand-in for the PC a phone is a panel of: the server of rust/app/src/phones.rs as the
phone's page sees it (its routes, its line of messages), which a test speaks through, lets go
silent or takes away. The page itself is the one the app serves (data/phone), with the stand-in
program (phone_program.js) where ``program`` is false, and a stand-in for the stream's player
(phone_video.js) where there is no ``stream``: the recorded one of phone_stream.py."""

from __future__ import annotations

import hashlib
import json
import queue
import re
import select
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

import phone_stream

ROOT = Path(__file__).resolve().parent.parent
PAGE = ROOT / "data" / "phone"
HEADER = "X-Libre-Panel-Phone"
KINDS = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".json": "application/json",
    ".png": "image/png",
    ".ttf": "font/ttf",
    ".mp4": "video/mp4",
    ".webm": "video/webm",
    ".gz": "application/wasm",
}
OVER = object()


class Pc:
    """``visits``: each /live as (its number, the screen it told); ``asked``: every other
    request as (method, path, body); ``held``: seconds a file's answer takes. ``under``: a folder
    the page is served in, as nothing in it may count on being at the top; ``constants``: what
    phone.js has switched off until its other half is there, as {name: value}. ``stream``: the
    pictures of a real stream, sent up to number ``upto``, each once the page has shown the one
    before; ``sent`` and ``seen`` say when (time.perf_counter()) each went and the word came that
    it was shown, ``took`` how long the page needed for it, ``wishes`` what each GET /video asked
    for."""

    def __init__(self, code="ABCDEFGH", token=None, language="en", words=None, program=False,
                 under="", constants=None, stream=()):  # fmt: skip
        self.code, self.token, self.build = code, token, "one"
        self.under, self.constants = under, constants or {}
        self.pictures = b"pictures"  # what /video begins with; it then stays open
        self.visits_over, self.videos, self.videos_over = 0, 0, 0
        self.recorded, self.upto, self.wishes = list(stream), 0, []
        self.sent, self.seen, self.took = {}, {}, {}
        self.language, self.words, self.program = language, words or {}, program
        self.visits, self.asked, self.files, self.held = [], [], {}, 0.0
        self.silent = False  # says nothing at all, not even that it is there
        self.away = False  # every connection is closed at once
        self.fetching, self.most_at_once = 0, 0
        self.lock = threading.Lock()
        self.line = queue.Queue()
        self.start()

    def start(self, port=0):
        pc = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"
            disable_nagle_algorithm = True  # (as phones.rs: nothing small waits for an answer)

            def log_message(self, *_):
                pass

            def do_GET(self):
                pc.get(self)

            def do_POST(self):
                pc.post(self)

        class Server(ThreadingHTTPServer):
            daemon_threads = True

            def handle_error(self, request, client_address):
                pass  # (a page that left)

        self.server = Server(("127.0.0.1", port), Handler)
        self.port = self.server.server_address[1]
        self.url = f"http://127.0.0.1:{self.port}{self.under}/"
        threading.Thread(target=self.server.serve_forever, args=(0.05,), daemon=True).start()

    def stop(self):
        self.away = True
        self.line.put(OVER)
        self.server.shutdown()
        self.server.server_close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop()

    # -- what the test says ---------------------------------------------------------------------

    def tell(self, kind, **more):
        self.line.put(json.dumps({"t": kind, **more}))

    def look(self, width=480, height=320, colour=(200, 40, 60), **more):
        self.tell("look", v=1, width=width, height=height, colour=list(colour), **more)

    def name(self, data: bytes) -> str:
        sha = hashlib.sha256(data).hexdigest()
        self.files[sha] = data
        return sha

    def end(self):
        """This visit's answer ends without a word, as when a Wi-Fi goes."""
        self.line.put(OVER)

    def told(self):
        """What the page said of itself last."""
        said = [json.loads(body) for _, path, body in list(self.asked) if path == "/told"]
        return said[-1] if said else None

    # -- the server -----------------------------------------------------------------------------

    def answer(self, handler, status, body, kind="application/json", **headers):
        handler.send_response(status)
        handler.send_header("Content-Type", kind)
        handler.send_header("Content-Length", str(len(body)))
        for name, value in headers.items():
            handler.send_header(name.replace("_", "-"), value)
        handler.end_headers()
        handler.wfile.write(body)

    def page(self, handler, name):
        if name == "words.json":
            told = {"language": self.language, "words": self.words}
            return self.answer(handler, 200, json.dumps(told).encode())
        path = PAGE / (name or "index.html")
        if name == "icon.png":
            path = ROOT / "data" / "assets" / "libre-panel.png"
        elif name.endswith(".ttf"):
            path = ROOT / "data" / "fonts" / name
        elif name == "wasi.js" and not self.program:
            path = ROOT / "tests" / "phone_program.js"
        elif name == "video.js" and not self.recorded:
            path = ROOT / "tests" / "phone_video.js"
        if not path.is_file():
            return self.answer(handler, 404, b"{}")
        more = {"Content_Encoding": "gzip"} if path.suffix == ".gz" else {}
        data, status = path.read_bytes(), 200
        for old, new in getattr(self, "changes", ()) if name == "video.js" else ():
            assert data.count(old.encode()) == 1, old
            data = data.replace(old.encode(), new.encode())
        for constant, value in self.constants.items() if name == "phone.js" else ():
            data, found = re.subn(
                rf"^const {constant} = .*;$".encode(),
                f"const {constant} = {json.dumps(value)};".encode(),
                data,
                flags=re.M,
            )
            assert found == 1, constant
        asked = re.fullmatch(r"bytes=(\d+)-(\d*)", handler.headers.get("Range") or "")
        if asked:  # (a part of a video: without it none can be set to another moment)
            first, last = int(asked[1]), int(asked[2] or len(data) - 1)
            more["Content_Range"] = f"bytes {first}-{min(last, len(data) - 1)}/{len(data)}"
            data, status = data[first : last + 1], 206
        return self.answer(handler, status, data, KINDS[path.suffix], **more)

    def get(self, handler):
        url = urlparse(handler.path)
        if self.away:
            handler.close_connection = True
            handler.connection.close()
            return None
        path = url.path.removeprefix(self.under)
        if self.under and path == url.path:
            return self.answer(handler, 404, b"{}")
        if path == "/" or path.startswith("/phone/"):
            return self.page(handler, path.removeprefix("/phone/").strip("/"))
        if path == "/here" and self.token is not None:  # (whether it is the PC that knows it)
            asked = {k: v[0] for k, v in parse_qs(url.query).items()}
            if asked["phone"] == "1":
                kept = hashlib.sha256(self.token.encode()).hexdigest()
                proof = hashlib.sha256(f"{kept}:{asked['ask']}".encode()).hexdigest()
                return self.answer(handler, 200, json.dumps({"here": proof}).encode())
        if self.token is None or handler.headers.get(HEADER) != self.token:
            return self.answer(handler, 403, b'{"reason": "token", "error": "no"}')
        if path == "/video":
            self.wishes.append({k: v[0] for k, v in parse_qs(url.query).items()})
            return self.video(handler)
        if path == "/live":
            return self.live(handler, {k: float(v[0]) for k, v in parse_qs(url.query).items()})
        name = path.removeprefix("/file/")
        with self.lock:
            self.asked.append(("GET", path, ""))
            self.fetching += 1
            self.most_at_once = max(self.most_at_once, self.fetching)
        time.sleep(self.held)
        with self.lock:
            self.fetching -= 1
        if name not in self.files:
            return self.answer(handler, 404, b"{}")
        return self.answer(handler, 200, self.files[name], "font/ttf")

    def live(self, handler, screen):
        self.line = line = queue.Queue()
        self.visits.append((len(self.visits) + 1, screen))
        handler.send_response(200)
        handler.send_header("Content-Type", "application/x-ndjson")
        handler.send_header("Connection", "close")
        handler.send_header("X-Libre-Panel-Build", self.build)
        handler.end_headers()
        handler.close_connection = True
        try:
            self.speak(handler, line)
        finally:
            self.visits_over += 1

    def speak(self, handler, line):
        handler.wfile.write(b'{"t": "alive"}' + b" " * 2048 + b"\n")
        while True:
            try:
                said = line.get(timeout=1)
            except queue.Empty:
                if self.away:
                    return
                if self.silent:
                    continue
                said = '{"t": "alive"}'
            if said is OVER:
                return
            handler.wfile.write(said.encode() + b"\n")

    def video(self, handler):
        """The stream: its first bytes, then nothing more until the page closes it."""
        self.videos += 1
        handler.send_response(200)
        handler.send_header("Content-Type", "application/octet-stream")
        handler.send_header("Connection", "close")
        handler.end_headers()
        handler.close_connection = True
        time.sleep(self.held)
        wire = handler.connection
        try:
            if self.recorded:
                self.play(wire)
            else:
                wire.sendall(self.pictures)
                while not self.left(wire, 0.05):
                    pass
        except OSError:
            pass
        self.videos_over += 1

    def left(self, wire, wait):
        """Whether the page has closed it, or does within ``wait`` seconds."""
        return self.away or (select.select([wire], [], [], wait)[0] and not wire.recv(1))

    def play(self, wire):
        """The real stream, from its first picture, to a page that says which it has shown."""
        wire.sendall(b"LPV1")
        self.sent, self.seen, self.took = {}, {}, {}
        for number, picture in enumerate(self.recorded, 1):
            # (one that is not seen is followed by the next after a second, as phone_video.rs
            # nudges a player that keeps the last one back)
            while number > self.upto or not (
                number == 1
                or number - 1 in self.seen
                or time.perf_counter() - self.sent[number - 1] > 1
            ):
                if self.left(wire, 0.001):
                    return
            self.sent[number] = time.perf_counter()
            wire.sendall(phone_stream.sent(number, *picture))
        while not self.left(wire, 0.05):
            pass

    def post(self, handler):
        body = handler.rfile.read(int(handler.headers.get("Content-Length", 0))).decode()
        if self.away:
            handler.close_connection = True
            handler.connection.close()
            return None
        path = handler.path.removeprefix(self.under)
        if self.under and path == handler.path:
            return self.answer(handler, 404, b"{}")
        with self.lock:
            self.asked.append(("POST", path, body))
        if path == "/pair":
            told = json.loads(body)
            given = told["code"].replace("-", "").upper()
            if given != self.code:
                said = {"reason": "code", "error": "That is not the code."}
                return self.answer(handler, 403, json.dumps(said).encode())
            self.token = "token-of-the-phone-0123456789"
            return self.answer(handler, 200, json.dumps({"id": "1", "token": self.token}).encode())
        if handler.headers.get(HEADER) != self.token:
            return self.answer(handler, 403, b'{"reason": "token"}')
        if path == "/video":
            now, word = time.perf_counter(), json.loads(body)
            for number in list(self.sent):
                if number <= word["seen"] and number not in self.seen:
                    self.seen[number], self.took[number] = now, word["took"]
        return self.answer(handler, 200, b"{}")
