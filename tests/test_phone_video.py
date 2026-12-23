"""The computer's own pictures on a phone, a stream of H.264: Libre Panel's engine as it encodes
for somebody who watches from afar (`libre-panel-engine encode --live`, engine/src/live.rs), read
back with ffmpeg, and the page that shows it (data/phone/video.js) in a browser, both ways it has
(WebCodecs, Media Source Extensions). The PC's part between them, when a picture is asked for and
with how many bytes, is rust/app/src/phone_video.rs, tested there; here a stand-in plays it.

The page's tests need a browser that plays H.264: Google Chrome has it, Chromium does not."""

from __future__ import annotations

import contextlib
import http.server
import io
import json
import queue
import select
import shutil
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import numpy as np
import pytest
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
SIZE = (320, 208)  # (thirteen blocks high)
KEY, FINER = 1, 2


@pytest.fixture
def engine() -> str:
    from test_rust_app import _engine

    found = _engine()
    can = b""
    if found:
        said = subprocess.run([found, "version"], capture_output=True, check=True).stdout
        can = said.split(b"(")[-1]
    if b"live" not in can:
        pytest.skip("needs libre-panel-engine (cargo build --release in engine/)")
    return found


def _head(kind: int, a: int, b: int) -> bytes:
    return b"LPE1" + bytes((kind, 0, 0, 0)) + struct.pack("<II", a, b)


class Live:
    """The engine as it encodes a stream: frames in, a picture whenever one is asked for."""

    def __init__(self, engine: str, size: tuple[int, int] = SIZE) -> None:
        self.size = size
        self.process = subprocess.Popen(
            [engine, "encode", "--live", "--size", f"{size[0]}x{size[1]}", "--fps", "60",
             "--preset", "ultrafast", "--profile", "baseline"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )  # fmt: skip
        # (read by a thread: Windows cannot wait for a pipe for a while only)
        self.said: queue.Queue[tuple[int, int, bytes]] = queue.Queue()
        self.next: tuple[int, int, bytes] | None = None
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()

    def read(self) -> None:
        """What the engine says: each record's kind, its number, what is in it."""
        out = self.process.stdout
        assert out
        while head := out.read(16):
            assert head[:4] == b"LPE1", head
            number, length = struct.unpack_from("<II", head, 8)
            self.said.put((head[4], number, out.read(length)))

    def tell(self, data: bytes) -> None:
        assert self.process.stdin
        self.process.stdin.write(data)
        self.process.stdin.flush()

    def frame(self, image: Image.Image) -> None:
        box = struct.pack("<4H", 0, 0, *self.size)
        self.tell(_head(1, 0, 1) + box + image.tobytes())

    def ask(self, most: int = 200_000, anyway: bool = False) -> None:
        self.tell(_head(30, most, int(anyway)))

    def picture(self) -> tuple[int, int, bytes]:
        """The next picture, waited for: its quantizer, what it is, its H.264."""
        kind, _, data = self.record()
        assert kind == 69, (kind, data)
        return data[12], data[13], data[16:]

    def record(self) -> tuple[int, int, bytes]:
        assert self.comes(20), "the engine says nothing"
        record, self.next = self.next, None
        assert record
        return record

    def comes(self, seconds: float) -> bool:
        """Whether the engine says something within so many seconds."""
        with contextlib.suppress(queue.Empty):
            self.next = self.next or self.said.get(timeout=seconds)
        return self.next is not None

    def close(self) -> None:
        assert self.process.stdin and self.process.stdout
        self.process.stdin.close()
        assert self.process.wait(timeout=20) == 0
        self.reader.join(timeout=20)
        self.process.stdout.close()


def _screen(size: tuple[int, int] = SIZE, typed: int = 0, ground=(30, 34, 46)) -> Image.Image:
    """A screen: three colours to know it by, lines of letters, and ``typed`` letters more."""
    image = Image.new("RGB", size, ground)
    draw = ImageDraw.Draw(image)
    for n, colour in enumerate(((220, 40, 40), (40, 200, 60), (50, 80, 230))):
        draw.rectangle([n * 64, 0, n * 64 + 63, 47], fill=colour)
    for line in range(6):
        draw.text((8, 60 + line * 14), "The quick brown fox jumps over it", fill=(235, 235, 235))
    draw.text((8, 150), "x" * typed, fill=(255, 220, 90))
    return image


def _decoded(data: bytes, size: tuple[int, int]) -> list[np.ndarray]:
    ffmpeg = shutil.which("ffmpeg")
    if ffmpeg is None:
        pytest.skip("needs ffmpeg")
    done = subprocess.run(
        [ffmpeg, "-v", "error", "-f", "h264", "-i", "-", "-fps_mode", "passthrough", "-vf",
         "scale=in_color_matrix=auto:in_range=auto", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
        input=data, capture_output=True, check=True,
    )  # fmt: skip
    assert not done.stderr, done.stderr
    return list(np.frombuffer(done.stdout, np.uint8).reshape(-1, size[1], size[0], 3))


def _off(shown: np.ndarray, image: Image.Image) -> float:
    """How far a picture is from the screen: the mean of how far each level is."""
    return float(np.abs(shown.astype(int) - np.asarray(image).astype(int)).mean())


# -- the engine ------------------------------------------------------------------------------------


def test_the_stream_is_the_screen_and_becomes_fine_at_rest(engine) -> None:
    live = Live(engine)
    pictures = []
    live.ask(2500)  # (before there is any frame: it waits for one)
    live.frame(_screen())
    pictures.append(live.picture())
    assert pictures[0][1] == KEY and pictures[0][0] > 18
    # finer and finer, in a few pictures of about as many bytes as they may have; then no more
    live.ask(2500)
    while live.comes(0.5):
        pictures.append(live.picture())
        assert pictures[-1][:2] == (18, FINER) and len(pictures) < 40
        live.ask(2500)
    assert len(pictures) > 2
    # a letter: at once as fine as the rest, and only it
    live.frame(_screen(typed=1))
    letter = live.picture()
    assert (letter[0], letter[1]) == (18, 0) and len(letter[2]) < 400
    # one anyway, though nothing changed: next to nothing, and the same picture
    live.ask(anyway=True)
    again = live.picture()
    assert len(again[2]) < 200
    pictures += [letter, again]
    live.close()
    shown = _decoded(b"".join(data for _, _, data in pictures), SIZE)
    assert len(shown) == len(pictures)  # (none of them waits for a later one)
    offs = [_off(picture, _screen()) for picture in shown[:-2]]
    assert offs[-1] < offs[0] and offs[-1] < 3
    assert _off(shown[-2], _screen(typed=1)) < 3
    assert np.array_equal(shown[-1], shown[-2])
    for n, colour in enumerate(((220, 40, 40), (40, 200, 60), (50, 80, 230))):
        assert np.abs(shown[-1][24, n * 64 + 32].astype(int) - colour).max() <= 3


def test_nothing_is_made_while_nothing_changes(engine) -> None:
    live = Live(engine)
    live.ask()
    live.frame(_screen())
    live.picture()
    live.ask()
    for _ in range(5):  # (the same frame again and again is no change)
        live.frame(_screen())
        assert not live.comes(0.05)
    live.frame(_screen(typed=2))
    assert live.picture()[1] == 0
    live.close()


def test_a_program_gives_the_frames(engine) -> None:
    """The way a captured screen takes: a program the engine starts writes raw frames (blue,
    green, red, nothing), another passes them on; when it ends the engine says so."""
    live = Live(engine)
    shows = """if True:
        import sys, time
        for _ in range(5):
            sys.stdout.buffer.write(bytes((0, 0, 255, 0)) * (320 * 208))
            sys.stdout.flush()
            time.sleep(0.1)"""
    passes = "import shutil, sys; shutil.copyfileobj(sys.stdin.buffer, sys.stdout.buffer)"
    programs = [[sys.executable, "-c", program] for program in (shows, passes)]
    text = b"".join(b"".join(a.encode() + b"\0" for a in line) + b"\0" for line in programs)
    live.ask()
    live.tell(_head(29, 3, len(text)) + text)
    _, what, data = live.picture()
    assert what == KEY
    assert np.abs(_decoded(data, SIZE)[0].astype(int) - (254, 0, 0)).max() <= 3
    kind, what, why = live.record()
    assert (kind, what) == (67, 3) and b"ended" in why
    live.close()


def test_the_recorded_stream_shows_what_it_says() -> None:
    """The one the app for Android is tried with, where there is no engine (phone_stream.py)."""
    import phone_stream

    recorded = phone_stream.pictures()
    assert [what for what, _, _ in recorded] == [KEY | 2] + [0] * (phone_stream.COUNT - 1)
    assert recorded[0][1] == phone_stream.SIZE
    shown = _decoded(b"".join(data for _, _, data in recorded), phone_stream.SIZE)
    assert len(shown) == phone_stream.COUNT
    for number in (1, 2, 3, phone_stream.COUNT):
        for (x, y), colour in phone_stream.places(number).items():
            seen = shown[number - 1][int(1920 * y), int(864 * x)].astype(int)
            assert np.abs(seen - colour).max() <= 4, (number, x, y)


# -- the page --------------------------------------------------------------------------------------

PAGE = """<!doctype html><meta charset="utf-8">
<style>html, body { margin: 0; height: 100%; background: #000 }
  #stream { position: fixed; inset: 0 }</style>
<div id="stream"></div>
<script type="module">
  const way = new URLSearchParams(location.search).get("way");
  if (way !== "codecs") delete globalThis.VideoDecoder;
  if (way === "none") { delete globalThis.MediaSource; delete globalThis.ManagedMediaSource; }
  const { open } = await import("/video.js");
  window.told = { shown: 0, failed: 0, pictures: [], gone: 0 };
  const place = document.querySelector("#stream");
  // (once something is seen there, something is always seen there)
  const seen = () => [...place.children].some((child) => child.style.visibility !== "hidden");
  new MutationObserver(() => { if (told.shown && !seen()) told.gone++; })
    .observe(place, { childList: true, subtree: true, attributes: true });
  window.player = await open({ place, url: "video", headers: { "X-Test": "yes" },
    shown: () => told.shown++, failed: () => told.failed++,
    watch: (picture) => told.pictures.push(picture.number) });
</script>"""


WHERE = """(() => {
  const { left, top, width, height } =
    document.querySelector("#stream > :last-child").getBoundingClientRect();
  return [left, top, width, height];
})()"""


class Pc:
    """The PC's part: /video, a stream of the engine's pictures of ``self.image``, a new one
    when that changes; and what the page says of them."""

    def __init__(self, engine: str) -> None:
        self.engine = engine
        self.size = SIZE
        self.image = _screen()
        self.changed = threading.Condition()
        self.said: list[dict] = []
        self.asked: list[dict] = []
        self.headers: list[str] = []
        self.sent = 0
        self.over = 0
        self.ends = False  # the streams there are now are to end
        self.breaks = False  # what is sent is no H.264
        self.keyframe = False  # the next picture is to be one
        pc = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args) -> None:
                pass

            def answer(self, body: bytes, kind: str) -> None:
                self.send_response(200)
                self.send_header("Content-Type", kind)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self) -> None:
                path = urlsplit(self.path).path
                if path == "/video":
                    pc.headers.append(self.headers.get("X-Test", ""))
                    pc.asked.append(
                        {k: v[0] for k, v in parse_qs(urlsplit(self.path).query).items()}
                    )
                    self.send_response(200)
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.close_connection = True
                    with contextlib.suppress(OSError):
                        pc.stream(self.connection)
                    pc.over += 1
                elif path == "/video.js":
                    script = (ROOT / "data" / "phone" / "video.js").read_bytes()
                    self.answer(script, "text/javascript")
                else:
                    self.answer(PAGE.encode() if path == "/" else b"", "text/html")

            def do_POST(self) -> None:
                body = self.rfile.read(int(self.headers["Content-Length"]))
                pc.headers.append(self.headers.get("X-Test", ""))
                pc.said.append(json.loads(body))
                self.answer(b"{}", "application/json")

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/"

    def show(self, image: Image.Image) -> None:
        with self.changed:
            self.image, self.size = image, image.size
            self.changed.notify_all()

    def end(self) -> None:
        with self.changed:
            self.ends = True
            self.changed.notify_all()

    def stream(self, wire) -> None:
        """The format of rust/app/src/phone_video.rs."""
        wire.sendall(b"LPV1")
        self.sent, self.ends = 0, False
        live = None
        shown = None
        try:
            while not self.ends:
                with self.changed:
                    if self.image is shown and not self.ends:
                        self.changed.wait(0.1)
                        if select.select([wire], [], [], 0)[0]:
                            return  # (the page is gone)
                        continue
                    if self.ends:
                        return
                    shown = self.image
                if live is None or live.size != shown.size:
                    if live:
                        live.close()
                    live = Live(self.engine, shown.size)
                if self.keyframe:
                    self.keyframe = False
                    live.tell(_head(3, 0, 0))
                live.ask()
                live.frame(shown)
                _, what, data = live.picture()
                if self.breaks:
                    data = data[:40] + b"\x55" * 200
                key = what & KEY
                self.sent += 1
                now = int(time.time() * 1e6)
                size = struct.pack("<HH", *shown.size) if key else b""
                head = struct.pack("<IIQB3x", len(data), self.sent, now, key | (2 if key else 0))
                wire.sendall(head + size + data)
        finally:
            if live:
                live.close()


@contextlib.contextmanager
def plays_h264():
    """A browser that plays H.264."""
    playwright = pytest.importorskip("playwright.sync_api")
    plays = "MediaSource.isTypeSupported('video/mp4; codecs=\"avc1.42e028\"')"
    with playwright.sync_playwright() as p:
        for channel in (None, "chrome"):
            try:
                browser = p.chromium.launch(channel=channel)
            except playwright.Error:
                continue
            page = browser.new_page()
            if page.evaluate(plays):
                page.close()
                yield browser
                browser.close()
                return
            browser.close()
        pytest.skip("needs a browser with H.264 (Google Chrome; Chromium has none)")


@pytest.fixture(scope="module")
def chrome():
    with plays_h264() as browser:
        yield browser


@contextlib.contextmanager
def _watching(chrome, engine, way: str, viewport=(640, 416), ratio: float = 1):
    pc = Pc(engine)
    context = chrome.new_context(
        viewport={"width": viewport[0], "height": viewport[1]}, device_scale_factor=ratio
    )
    page = context.new_page()
    errors: list[str] = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(f"{pc.url}?way={way}")
    try:
        yield pc, page
        assert not errors
    finally:
        context.close()
        pc.end()
        pc.server.shutdown()


def _until(page, holds, seconds: float = 15) -> None:
    end = time.monotonic() + seconds
    while not holds():
        assert time.monotonic() < end, page.evaluate("window.told")
        page.wait_for_timeout(20)


def _seen(page) -> np.ndarray:
    return np.asarray(Image.open(io.BytesIO(page.screenshot())).convert("RGB"))


def _told(page) -> dict:
    nothing = "{ shown: 0, failed: 0, pictures: [], gone: 0 }"
    return page.evaluate(f"window.told || ({nothing})")


@pytest.mark.parametrize("way", ["codecs", "pieces"])
def test_the_page_shows_each_picture_as_it_comes_and_says_so(chrome, engine, way) -> None:
    with _watching(chrome, engine, way) as (pc, page):
        _until(page, lambda: _told(page)["shown"])
        # twice as large as it is sent: asked for is the room there is, in this screen's pixels
        keeps = {} if way == "codecs" else {"way": "file"}
        assert pc.asked == [{"width": "640", "height": "416", "fps": "60", **keeps}]
        shown = _seen(page)
        assert shown.shape == (416, 640, 3)
        for n, colour in enumerate(((220, 40, 40), (40, 200, 60), (50, 80, 230))):
            assert np.abs(shown[48, n * 128 + 64].astype(int) - colour).max() <= 8
        # letter by letter, each there before the next comes: none is held back
        for typed in range(1, 8):
            pc.show(_screen(typed=typed))
            _until(page, lambda number=typed + 1: number in _told(page)["pictures"], 5)
            right = np.asarray(_screen(typed=typed).resize((640, 416), Image.Resampling.BILINEAR))
            line = (slice(300, 330), slice(16, 16 + 12 * typed))
            assert np.abs(_seen(page)[line].astype(int) - right[line]).mean() < 25
        _until(page, lambda: pc.said and pc.said[-1]["seen"] == 8)
        assert set(pc.said[-1]) == {"seen", "since", "took"}
        assert 0 <= pc.said[-1]["took"] <= pc.said[-1]["since"] + 1
        assert set(pc.headers) == {"yes"}
        assert _told(page)["shown"] == 1 and not _told(page)["failed"]
        # closed: the request ends, and nothing is left of it
        page.evaluate("player.close()")
        _until(page, lambda: pc.over == 1)
        assert page.evaluate("document.querySelector('#stream').children.length") == 0


@pytest.mark.parametrize("way", ["codecs", "pieces"])
def test_another_size_and_another_stream_take_over_without_a_gap(chrome, engine, way) -> None:
    with _watching(chrome, engine, way, viewport=(400, 400), ratio=2) as (pc, page):
        _until(page, lambda: _told(page)["shown"])
        assert (pc.asked[0]["width"], pc.asked[0]["height"]) == ("800", "800")
        assert page.evaluate(WHERE) == [0, 70, 400, 260]
        # upright from now on: in the middle, as large as it goes
        pc.show(_screen((208, 320)))
        _until(page, lambda: 2 in _told(page)["pictures"])
        assert page.evaluate(WHERE) == [70, 0, 260, 400]
        assert np.abs(_seen(page)[20, 160].astype(int) - (220, 40, 40)).max() <= 8
        # the stream ends (the network, Libre Panel anew): the page asks again, and what it
        # shows stays until the next one is there
        pc.image = _screen((208, 320), ground=(250, 250, 250))
        pc.end()
        _until(page, lambda: len(pc.asked) == 2 and _told(page)["pictures"][-1] == 1)
        assert _seen(page)[790, 400].min() > 240
        told = _told(page)
        assert (told["shown"], told["failed"], told["gone"]) == (1, 0, 0)
        assert page.evaluate("document.querySelector('#stream').children.length") == 1


def test_a_film_that_goes_on_keeps_what_came_since_its_last_keyframe(chrome, engine) -> None:
    """A player that is fed throws all of a film away where it is asked to forget more than
    there is a keyframe after: after four seconds of it the page took it for a broken one."""
    held = """(() => {
      const { buffered } = document.querySelector("video");
      return [buffered.length, buffered.start(0), buffered.end(0)];
    })()"""
    with _watching(chrome, engine, "pieces") as (pc, page):
        _until(page, lambda: _told(page)["shown"])

        def typed(first: int, last: int) -> None:
            for number in range(first, last):
                pc.show(_screen(typed=number % 30))
                _until(page, lambda number=number: _told(page)["pictures"][-1] >= number + 1, 5)

        typed(1, 260)
        assert page.evaluate(held)[:2] == [1, 0]  # (nothing it could do without)
        pc.keyframe = True
        typed(260, 266)
        pieces, start, end = page.evaluate(held)
        assert pieces == 1
        assert abs(start - 260 / 60) < 0.02 and abs(end - 266 / 60) < 0.02
        assert len(pc.asked) == 1 and not _told(page)["failed"]


def test_a_browser_that_cannot_says_so(chrome, engine) -> None:
    with _watching(chrome, engine, "none") as (pc, page):
        _until(page, lambda: _told(page)["failed"])
        assert (_told(page)["shown"], pc.asked) == (0, [])


def test_a_decoder_that_fails_is_asked_for_less_and_then_given_up(chrome, engine) -> None:
    pc = None
    with _watching(chrome, engine, "none") as (first, page):
        pc = first
        pc.breaks = True
        pc.size = SIZE
        page.goto(f"{pc.url}?way=codecs")
        _until(page, lambda: _told(page)["failed"], 40)
        assert _told(page)["shown"] == 0
        # (smaller and fewer, each way it has, before it gives up)
        assert [asked["fps"] for asked in pc.asked] == ["60", "30", "30"] * 2
        assert ["way" in asked for asked in pc.asked] == [False] * 3 + [True] * 3
        page.wait_for_timeout(500)
        assert (_told(page)["failed"], len(pc.asked)) == (1, 6)
