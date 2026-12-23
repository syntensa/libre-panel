"""The website's page that reads a USB capture (site/capture, docs/WEBSITE.md) in a real
browser: what it says of a panel, that it shows the pictures and writes the same report as
``libre-panel usb-capture``, and above all that nothing leaves it. Skipped without Playwright
or Chromium."""

import base64
import contextlib
import functools
import http.server
import io
import json
import re
import shutil
import struct
import threading
from pathlib import Path

import pytest

playwright = pytest.importorskip("playwright.sync_api")

from PIL import Image  # noqa: E402
from playwright.sync_api import expect  # noqa: E402
from usb_wire import BULK, CONTROL, Bus, thermaltake_panel, turing_panel, type_keys  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
FORM = "https://github.com/syntensa/libre-panel/issues/new?template=panel_support.yml"
LCD, SCREEN, KEYBOARD, STICK = 5, 6, 9, 12
RULE = re.compile(r'<meta http-equiv="Content-Security-Policy"[^>]*>')


class Kept(http.server.SimpleHTTPRequestHandler):
    """Serves a folder and keeps the address of everything it is asked for."""

    def __init__(self, *args, asked, **more):
        self.asked = asked
        super().__init__(*args, **more)

    def parse_request(self):
        fine = super().parse_request()
        if fine:
            self.asked.append(self.path)
        return fine

    def do_POST(self):
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):  # (the test's output is the test's)
        pass


@contextlib.contextmanager
def served(folder):
    """A server of ``folder`` on this machine: its address, and all it was asked for."""
    asked = []
    handler = functools.partial(Kept, directory=str(folder), asked=asked)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    yield f"http://127.0.0.1:{server.server_address[1]}/", asked
    server.shutdown()
    server.server_close()


@pytest.fixture(scope="module")
def folder(tmp_path_factory):
    """The pages with what they load, as tools/check_pages.py lays the website out (without
    the clips, so that this needs no release's files; tests/test_pages.py builds it whole)."""
    site = tmp_path_factory.mktemp("capture") / "site"
    shutil.copytree(ROOT / "site", site, ignore=shutil.ignore_patterns("live"))
    (site / "images").mkdir()
    shutil.copy2(ROOT / "data" / "assets" / "libre-panel.png", site / "images" / "icon.png")
    shutil.copytree(ROOT / "data" / "fonts", site / "fonts")
    return site


@contextlib.contextmanager
def opened(url, window=(1280, 900), errors_are=(), **context):
    with playwright.sync_playwright() as p:
        try:
            browser = p.chromium.launch()
        except Exception as exc:  # browser not installed
            pytest.skip(f"chromium not available: {exc}")
        page = browser.new_context(
            viewport={"width": window[0], "height": window[1]}, **context
        ).new_page()
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(url)
        yield page
        assert errors == list(errors_are)
        browser.close()


def pictures():
    """Four pictures of the LCD's size, that none is taken for another: red, green, yellow,
    blue on the left, white on the right."""
    made = []
    for colour in ((210, 30, 30), (30, 170, 60), (220, 200, 40), (40, 60, 220)):
        picture = Image.new("RGB", (1480, 720), colour)
        picture.paste((255, 255, 255), (740, 0, 1480, 720))
        made.append(picture)
    return made


def jpeg(picture):
    out = io.BytesIO()
    picture.save(out, "JPEG", quality=85)
    return out.getvalue()


@pytest.fixture(scope="module")
def capture():
    """Thermaltake's LCD shown four pictures; beside it a keyboard on which somebody types,
    and a stick that gets a file."""
    bus = Bus()
    bus.plug(KEYBOARD, (0x046D, 0xC31C), "USB Keyboard", "KB-7", [((3, 1, 1), [(0x81, 3, 8)])])
    bus.plug(STICK, (0x0781, 0x5581), "Ultra", "4C53-0001",
             [((8, 6, 80), [(0x01, 2, 512), (0x82, 2, 512)])])  # fmt: skip

    def meanwhile():
        type_keys(bus, KEYBOARD, "hunter")
        bus.put(STICK, 0x01, b"dear diary " * 40, BULK)

    thermaltake_panel(bus, LCD, [jpeg(picture) for picture in pictures()], meanwhile)
    return bus


def given(page, name, data):
    """The file chosen in the page, and read (or refused)."""
    page.locator("#file").set_input_files(
        {"name": name, "mimeType": "application/octet-stream", "buffer": data}
    )
    expect(page.locator("#part")).to_be_hidden(timeout=60_000)


# A file let go over the page, as from the desktop.
DROPPED = """([name, data]) => {
  const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
  const held = new DataTransfer();
  held.items.add(new File([bytes], name));
  const event = { dataTransfer: held, bubbles: true, cancelable: true };
  const at = document.getElementById("how");
  for (const name of ["dragover", "drop"]) at.dispatchEvent(new DragEvent(name, event));
}"""


def test_a_capture_is_read_and_nothing_is_asked_of_any_server_for_it(folder, capture):
    with served(folder) as (site, asked):
        with opened(site + "capture/", permissions=["clipboard-read", "clipboard-write"]) as page:
            seen = []
            page.context.on("request", lambda request: seen.append(request.url))
            expect(page.locator("#result")).to_be_hidden()
            page.wait_for_load_state("networkidle")
            before = list(asked)
            # what the page is made of, from its own site alone (its icon where a window has one)
            parts = {re.sub(r"[^/]+\.ttf$", "a font", path) for path in before}
            assert parts - {"/images/icon.png"} == {
                "/capture/", "/capture/capture.css", "/capture/capture.js", "/capture/program.js",
                "/site.css", "/fonts/a font",
            }  # fmt: skip

            data = base64.b64encode(capture.usbpcap()).decode()
            page.evaluate(DROPPED, ["my panel at home.pcapng", data])
            expect(page.locator("#result")).to_be_visible(timeout=60_000)
            expect(page.locator("#state")).to_have_text(
                re.compile(r"^[\d.]+ MB read in [\d.]+ s, here in your browser\.$")
            )
            # the plain sentence first, and what goes with it
            told = page.locator("#sentences")
            expect(told.locator("h2")).to_have_text(
                "This speaks Thermaltake's LCD protocol (HID, JPEG pictures)."
            )
            expect(told.locator("p")).to_have_text(re.compile(
                r'^It is the Thermaltake LCD 6"\. Its pictures: JPEG, 1480 × 720, about '
                r"[\d.]+ a second\. Nothing in it is new to Libre Panel\.$"
            ))  # fmt: skip
            expect(page.locator("#beside")).to_have_text(
                "Also on the bus, left out and not read: a keyboard and a storage device."
            )
            # a few of its pictures (the first, the second, the fourth, ever further apart), read
            # right: each one's colour on the left, white on the right
            shots = page.locator("#shots img")
            expect(shots).to_have_count(3)
            first, second, _, fourth = pictures()
            for shot, picture in zip(shots.all(), (first, second, fourth), strict=True):
                expect(shot).to_have_js_property("naturalWidth", 1480)
                shown = Image.open(io.BytesIO(shot.screenshot())).convert("RGB")
                left, right = (shown.getpixel((shown.width * n // 4, 60)) for n in (1, 3))
                assert all(
                    abs(a - b) < 12 for a, b in zip(left, picture.getpixel((9, 9)), strict=True)
                )
                assert min(right) > 240

            report = page.locator("#report").text_content()
            assert report.startswith("### A USB capture") and "264a:2347" in report
            for private in ("my panel at home", "TT-7Q55-A1", "KB-7", "4C53", "USB Keyboard",
                            "046d", "Ultra", "0781", "hunter", "diary", "blob:"):  # fmt: skip
                assert private not in report, private

            page.get_by_role("button", name="Copy the text").click()
            expect(page.locator("#copied")).to_have_text("Copied. Now paste it into the form.")
            assert page.evaluate("navigator.clipboard.readText()") == report
            form = page.get_by_role("link", name="Open the issue form")
            expect(form).to_have_attribute("href", FORM)  # (the bare form: no word of the report)

            page.wait_for_timeout(300)
            assert asked == before
            assert [url for url in seen if not url.startswith("blob:")] == []


# Every way a page has to say something to a server, tried from the page and from a worker
# made as the page makes its own: the last two words of each address say which.
TRIED = """async ([here, away]) => {
  const quiet = (work) => {
    try { return Promise.resolve(work()).catch(() => 0); } catch { return 0; }
  };
  const out = (to, from) => [
    quiet(() => fetch(`${to}${from}/fetch`, { mode: "no-cors" })),
    quiet(() => fetch(`${to}${from}/post`, { mode: "no-cors", method: "POST", body: "x" })),
    quiet(() => new Promise((done) => {
      const asked = new XMLHttpRequest();
      asked.onloadend = done;
      asked.open("GET", `${to}${from}/xhr`);
      asked.send();
    })),
    quiet(() => new Promise((done) => {
      const socket = new WebSocket(`${to.replace("http", "ws")}${from}/socket`);
      socket.onerror = socket.onclose = done;
    })),
    quiet(() => new Promise((done) => {
      const events = new EventSource(`${to}${from}/events`);
      events.onerror = () => { events.close(); done(); };
    })),
  ];
  const loaded = (tag, from, more) => new Promise((done) => {
    const made = Object.assign(document.createElement(tag), more);
    made.onload = made.onerror = done;
    document.body.append(made);
  });
  const tried = out(here, "page").concat(out(away, "page"));
  for (const to of [here, away]) quiet(() => navigator.sendBeacon(`${to}page/beacon`, "x"));
  tried.push(loaded("img", "page", { src: `${away}page/img` }));
  tried.push(loaded("script", "page", { src: `${away}page/script` }));
  tried.push(loaded("link", "page", { rel: "stylesheet", href: `${away}page/style` }));
  tried.push(loaded("iframe", "page", { src: `${away}page/frame` }));
  const frame = document.createElement("iframe");
  frame.name = "sent";
  document.body.append(frame);
  const form = Object.assign(document.createElement("form"),
    { action: `${away}page/form`, method: "post", target: "sent" });
  document.body.append(form);
  form.submit();
  const text = `const quiet = ${quiet}; const out = ${out};
    Promise.all(out("${here}", "worker").concat(out("${away}", "worker")))
      .then(() => postMessage(0));`;
  const worker = new Worker(URL.createObjectURL(new Blob([text], { type: "text/javascript" })));
  tried.push(new Promise((done) => { worker.onmessage = worker.onerror = done; }));
  await Promise.race([Promise.all(tried), new Promise((done) => setTimeout(done, 5000))]);
  await new Promise((done) => setTimeout(done, 300));
}"""


@pytest.mark.parametrize("language", ["", "de/"])
def test_the_page_s_own_rule_lets_nothing_out(folder, tmp_path, language):
    """The Content-Security-Policy, by trying: from the page and from a worker like its own,
    to its own site and to another. The same page without the rule shows that the tries are
    real ones."""
    bare = tmp_path / "bare"
    shutil.copytree(folder, bare)
    page_file = bare / language / "capture" / "index.html"
    text, taken = RULE.subn("", page_file.read_text(encoding="utf-8"))
    assert taken == 1
    page_file.write_text(text, encoding="utf-8")
    (tmp_path / "away").mkdir()
    ways = ("fetch", "post", "xhr", "socket", "events", "beacon")
    from_both = {f"/{who}/{way}" for who in ("page", "worker") for way in ways}
    from_both.remove("/worker/beacon")
    page_alone = {f"/page/{way}" for way in ("img", "script", "style", "frame", "form")}
    for held, root in ((True, folder), (False, bare)):
        with served(root) as (site, asked), served(tmp_path / "away") as (away, heard):
            with opened(f"{site}{language}capture/") as page:
                page.wait_for_load_state("networkidle")
                own = set(asked)
                page.evaluate(TRIED, [site, away])
            if held:
                assert set(asked) == own and heard == []
            else:
                assert from_both <= set(asked) and {*from_both, *page_alone} <= set(heard)


def test_the_german_page_reads_bare_pixels_and_says_so_in_german(folder):
    picture = Image.new("RGB", (320, 480), (248, 0, 0))
    picture.paste((0, 252, 0), (0, 240, 320, 480))
    bus = Bus()
    turing_panel(bus, SCREEN, [picture, picture])
    with served(folder) as (site, _), opened(site + "de/capture/", locale="de-DE") as page:
        given(page, "panel.pcap", bus.usbmon())
        expect(page.locator("#state")).to_have_text(
            re.compile(r"^[\d,]+ MB in [\d,]+ s gelesen, hier in deinem Browser\.$")
        )
        told = page.locator("#sentences")
        expect(told.locator("h2")).to_have_text(
            'Dieses Panel spricht das Protokoll des Turing 3,5" (Revision A, seriell).'
        )
        expect(told.locator("p")).to_contain_text("320 × 480")
        # (a canvas: the pixels as they are, no picture file)
        shot = page.locator("#shots canvas").first
        expect(shot).to_have_js_property("width", 320)
        shown = Image.open(io.BytesIO(shot.screenshot())).convert("RGB")
        assert shown.getpixel((shown.width // 2, shown.height // 4)) == (255, 0, 0)
        assert shown.getpixel((shown.width // 2, shown.height * 3 // 4)) == (0, 255, 0)
        # the text for the issue is English on this page too
        assert page.locator("#report").text_content().startswith("### A USB capture")
        expect(page.locator("#beside")).to_be_hidden()


def test_what_is_no_capture_is_refused_and_the_next_file_is_read(folder, capture):
    network = struct.pack("<IHHiIII", 0xA1B2C3D4, 2, 4, 0, 0, 1 << 16, 1)
    network += struct.pack("<IIII", 0, 0, 60, 60) + bytes(60)
    said = {
        "network.pcap": (network, "This is a capture of a network, not of USB"),
        "empty.pcapng": (b"", "The file is empty."),
        "packed.pcapng.gz": (b"\x1f\x8b\x08\x00" + bytes(60), "The file is packed"),
        "list.txt": (b"No. Time Source Destination\n" * 9, "This is text, not a capture"),
        "photo.jpg": (b"\xff\xd8\xff\xe0" + bytes(range(256)), "This is no capture of Wireshark"),
    }
    with served(folder) as (site, _), opened(site + "capture/") as page:
        for name, (data, words) in said.items():
            given(page, name, data)
            expect(page.locator("#state")).to_contain_text(words)
            expect(page.locator("#state")).to_have_class(re.compile(r"\bis-bad\b"))
            expect(page.locator("#result")).to_be_hidden()
        given(page, "panel.pcap", capture.usbmon())
        expect(page.locator("#state")).not_to_have_class(re.compile(r"\bis-bad\b"))
        expect(page.locator("#sentences h2")).to_contain_text("Thermaltake")


def test_a_keyboard_alone_is_no_panel(folder):
    bus = Bus()
    bus.plug(KEYBOARD, (0x046D, 0xC31C), "USB Keyboard", "KB-7", [((3, 1, 1), [(0x81, 3, 8)])])
    type_keys(bus, KEYBOARD, "hunter")
    with served(folder) as (site, _), opened(site + "capture/") as page:
        given(page, "keys.pcapng", bus.usbpcap())
        expect(page.locator("#sentences h2")).to_have_text(
            "No device in this capture could be a panel."
        )
        expect(page.locator("#beside")).to_have_text(
            "Also on the bus, left out and not read: a keyboard."
        )
        expect(page.locator("#pictures")).to_be_hidden()


def test_a_port_that_got_nothing_is_no_protocol_of_its_own(folder):
    """A panel's port that is only opened and closed (as the maker's program of one owner did
    every second): the page says that nothing was sent, and what a better capture takes."""
    bus = Bus()
    bus.plug(SCREEN, (0x1A86, 0xCA21), "UsbMonitor", "CT21INCH",
             [((2, 2, 1), [(0x81, 3, 8)]),
              ((10, 0, 0), [(0x03, 2, 64), (0x82, 2, 64)])])  # fmt: skip
    speed = struct.pack("<I3B", 115200, 0, 0, 8)
    for _ in range(9):
        bus.put(SCREEN, 0x00, speed, CONTROL, struct.pack("<BBHHH", 0x21, 0x20, 0, 0, 7))
        for lines in (1, 0):
            bus.put(SCREEN, 0x00, b"", CONTROL, struct.pack("<BBHHH", 0x21, 0x22, lines, 0, 0))
        bus.pause(1000)
    english = ("This has the USB ids of the Turing protocol, revision C (serial), but nothing was "
               "sent to it.", "Quit every other program that uses the panel")  # fmt: skip
    german = ("Dieses Gerät hat die USB-Kennung für das Turing-Protokoll der Revision C (seriell), "
              "aber es wurde nichts an es gesendet.", "lass alle Geräte mitschneiden")  # fmt: skip
    with served(folder) as (site, _):
        for language, (first, more) in (("", english), ("de/", german)):
            with opened(f"{site}{language}capture/") as page:
                given(page, "port.pcapng", bus.usbpcap())
                expect(page.locator("#sentences h2")).to_have_text(first)
                expect(page.locator("#sentences p")).to_contain_text(more)
                report = page.locator("#report").text_content()
                assert "opened and closed 9 times" in report and "another way" not in report


@pytest.mark.parametrize("language", ["", "de/"])
def test_the_page_fits_a_phone(folder, capture, language):
    with served(folder) as (site, _):
        with opened(f"{site}{language}capture/", window=(375, 780)) as page:
            given(page, "panel.pcapng", capture.usbpcap())
            expect(page.locator("#result")).to_be_visible()
            wide = page.evaluate("[document.documentElement.scrollWidth, innerWidth]")
            assert wide[0] <= wide[1]


def test_without_script_the_page_says_so_and_how_to_make_a_capture(folder):
    with served(folder) as (site, _), opened(site + "capture/", java_script_enabled=False) as page:
        expect(page.locator("noscript p")).to_have_text(re.compile("^This page needs JavaScript"))
        expect(page.locator("noscript p")).to_be_visible()
        expect(page.get_by_role("heading", name="Make a capture")).to_be_visible()


def test_the_page_writes_the_program_s_own_report(folder, capture, tmp_path):
    """The page's program is the app's reader (rust/usbtrace), built for a browser and kept in
    the repository: the same words for the same file. Needs the app as built."""
    from test_rust_app import _run

    file = tmp_path / "panel.pcapng"
    file.write_bytes(capture.usbpcap())
    done = _run(tmp_path, "usb-capture", str(file))
    with served(folder) as (site, _), opened(site + "capture/") as page:
        given(page, "panel.pcapng", capture.usbpcap())
        assert page.locator("#report").text_content().strip() == done.stdout.strip()
        words = json.loads(page.locator("#capture-words").text_content())
        assert page.locator("#beside").text_content() == words["beside"].replace(
            "{others}", "a keyboard and a storage device")  # fmt: skip
