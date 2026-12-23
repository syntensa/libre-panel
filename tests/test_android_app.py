"""Libre Panel's app for Android (android/, docs/ANDROID.md), as far as it runs without Android:
its plain classes on this computer's Java, the phone's page through its relay in a browser, its
demonstration, its words, and what its manifest asks for. (Their own tests: ``python
android/build.py test``. The app itself, in an emulator: test_android_device.py.)"""

from __future__ import annotations

import contextlib
import hashlib
import http.server
import importlib.util
import io
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import threading
import time
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

import phone_stream
import pytest
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "android"
CODE = APP / "java" / "librepanel"
ANDROID = "{http://schemas.android.com/apk/res/android}"
HEADER = "X-Libre-Panel-Phone"
LANGUAGES = ("de", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh")


def build():
    spec = importlib.util.spec_from_file_location("android_build", APP / "build.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_a_tool_is_taken_from_where_it_is_to_be_had(tmp_path, monkeypatch):
    """One place turns away, one has another file, the last hangs up once: the file meant comes
    all the same, and no other is ever kept."""
    asked = []

    class Shop(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            asked.append(self.path)
            if self.path == "/slow" and asked.count("/slow") == 1:
                return  # (no answer at all)
            self.send_response(429 if self.path == "/full" else 200)
            self.end_headers()
            self.wfile.write(b"another" if self.path == "/other" else b"the file meant")

        def log_message(self, *_):
            pass

    monkeypatch.delenv("LIBRE_PANEL_ANDROID_TOOLS", raising=False)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Shop) as shop:
        threading.Thread(target=shop.serve_forever, daemon=True).start()
        at = f"http://127.0.0.1:{shop.server_port}"
        tools = build()
        tools.AGAIN = (0, 0)
        meant = hashlib.sha256(b"the file meant").hexdigest()
        tools.DOWNLOADS = {
            "a.jar": ([f"{at}/full", f"{at}/other", f"{at}/slow"], meant),
            "b.jar": ([f"{at}/full", f"{at}/other"], meant),
        }
        assert tools.fetched("a.jar", tmp_path).read_bytes() == b"the file meant"
        assert asked == ["/full", "/other", "/slow"] * 2
        tools.fetched("a.jar", tmp_path)  # (there it is)
        assert len(asked) == 6
        with pytest.raises(tools.Failed, match="b.jar is not the file meant"):
            tools.fetched("b.jar", tmp_path)
        shop.shutdown()
    assert [each.name for each in (tmp_path / "tools").iterdir()] == ["a.jar"]


def java_is_there():
    if not shutil.which("javac") or not shutil.which("java"):
        return False
    said = subprocess.run(["javac", "-version"], capture_output=True, text=True)
    found = re.search(r"javac (\d+)", said.stdout + said.stderr)
    return bool(found) and int(found[1]) >= 17


# -- the app's side -------------------------------------------------------------------------------


@pytest.fixture(scope="module")
def classes(tmp_path_factory):
    """The plain classes and Try.java, which does what the app does with them."""
    if not java_is_there():
        pytest.skip("needs a Java compiler, 17 or newer")
    folder = tmp_path_factory.mktemp("android")
    sources = [*(CODE / "core").glob("*.java"), APP / "test" / "librepanel" / "core" / "Try.java"]
    subprocess.run(
        ["javac", "--release", "17", "-encoding", "UTF-8", "-d", folder, *sources], check=True
    )
    return folder


class App:
    def __init__(self, classes):
        self.program = subprocess.Popen(
            ["java", "-cp", str(classes), "librepanel.core.Try"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            encoding="utf-8",
        )

    def __call__(self, *words):
        self.program.stdin.write(" ".join(map(str, words)) + "\n")
        self.program.stdin.flush()
        return self.program.stdout.readline().rstrip("\n")

    def quit(self):
        self.program.stdin.close()
        self.program.wait(10)


@pytest.fixture
def app(classes):
    app = App(classes)
    yield app
    app.quit()


@pytest.fixture(scope="module")
def own_files(tmp_path_factory):
    """The app's own files as its package has them."""
    folder = tmp_path_factory.mktemp("own") / "assets"
    build().assets(folder)
    return folder


# -- the phone's page in the app ------------------------------------------------------------------

# (what the app puts into the page: PanelView.Bridge)
BRIDGE = """window.calls = []; window.LibrePanelApp = {
  keepOn: (on) => window.calls.push(['keepOn', on]),
  brightness: (level) => window.calls.push(['brightness', level]),
  leave: () => window.calls.push(['leave']),
};"""


@contextlib.contextmanager
def the_page(app, pc, own_files, **more):
    """The page as the app opens it: let in by the app, through the relay, at once."""
    pytest.importorskip("playwright.sync_api")
    from test_app_ux_phones import a_phone, until

    phone, _, token = app("pair", f"127.0.0.1:{pc.port}", pc.code, "SM-T510").split(" ")
    assert phone == "phone"
    address = app("relay", f"127.0.0.1:{pc.port}", own_files)
    assert re.fullmatch(r"http://127\.0\.0\.1:\d+/[0-9a-f]{32}/", address)
    with a_phone(**more) as page:
        page.add_init_script(BRIDGE)
        page.goto(f"{address}pc/#t={token}")
        until(page, lambda: pc.visits, "no visit")
        yield page


def test_the_page_runs_through_the_relay(app, own_files):
    from phone_pc import Pc
    from test_app_ux_phones import shows, until

    with Pc() as pc, the_page(app, pc, own_files) as page:
        ((_, path, body),) = pc.asked
        assert (path, json.loads(body)["name"]) == ("/pair", "SM-T510")
        assert pc.visits[0][1] == {"width": 412, "height": 915, "ratio": 2}
        assert "#" not in page.url  # (the token is no longer in the address)
        # a page of this device's own is one a browser trusts: the quick way to show a video
        assert page.evaluate("isSecureContext") is True
        assert page.evaluate("typeof VideoDecoder") == "function"
        font = pc.name(b"a font of 40 KB" * 2700)
        pc.look(files=[font], colour=(20, 60, 120))
        shows(page, (20, 60, 120))
        assert ("GET", f"/file/{font}", "") in pc.asked
        pc.tell("light", brightness=35)
        until(page, lambda: ["brightness", 35] in page.evaluate("window.calls"))
        page.set_viewport_size({"width": 915, "height": 412})
        until(page, lambda: any(path == "/screen" for _, path, _ in list(pc.asked)))
        assert page.evaluate("window.calls")[0] == ["keepOn", True]


def test_what_the_pc_says_comes_at_once(app, own_files):
    """The line of messages is not held back on its way: from the PC's word to the page's answer
    (it fetches a file the message names) and back takes a moment, each time."""
    from phone_pc import Pc
    from test_app_ux_phones import until

    with Pc() as pc, the_page(app, pc, own_files) as page:
        took = []
        for n in range(20):
            name = pc.name(b"%d" % n)
            began = time.perf_counter()
            pc.look(files=[name])
            until(page, lambda name=name: ("GET", f"/file/{name}", "") in pc.asked)
            took.append(time.perf_counter() - began)
        assert sorted(took)[10] < 0.25, took


# -- the computer's own pictures, a stream ---------------------------------------------------------


def watches(address, pc):
    """Takes the recorded stream at ``address`` as the page does, and says of each picture that it
    was shown: (from its first byte sent to its last one here, from that to the word at the PC),
    in milliseconds."""
    url = urllib.parse.urlsplit(address)
    known = f"Host: {url.netloc}\r\n{HEADER}: {pc.token}\r\n"
    took = []
    with socket.create_connection((url.hostname, url.port), 10) as wire:
        wire.sendall(f"GET {url.path}video?width=864&height=1920 HTTP/1.1\r\n{known}\r\n".encode())
        read = wire.makefile("rb")
        assert read.readline().startswith(b"HTTP/1.1 200 ")
        while read.readline() != b"\r\n":
            pass
        assert read.read(4) == b"LPV1"
        pc.upto = len(pc.recorded)
        for number in range(1, pc.upto + 1):
            length, told, _, what = struct.unpack("<IIQB3x", read.read(20))
            data = read.read(length + (4 if what & 2 else 0))
            here = time.perf_counter()
            assert told == number and data.endswith(pc.recorded[number - 1][2])
            word = json.dumps({"seen": number, "since": 0, "took": 0})
            with socket.create_connection((url.hostname, url.port), 10) as other:
                other.sendall(
                    f"POST {url.path}video HTTP/1.1\r\n{known}Connection: close\r\n"
                    f"Content-Length: {len(word)}\r\n\r\n{word}".encode()
                )
                assert other.recv(100).startswith(b"HTTP/1.1 200 ")
            took.append(((here - pc.sent[number]) * 1000, (pc.seen[number] - here) * 1000))
    return took


def test_the_relay_holds_nothing_of_a_stream_back(app, own_files):
    """The PC sends the next picture only once the page has shown the one before: each has to come
    out of the relay whole with nothing behind it, and the page's word to get back as quickly."""
    from phone_pc import Pc

    with Pc(stream=phone_stream.pictures()) as pc:
        pc.token = "token-of-the-phone-0123456789"
        relay = app("relay", f"127.0.0.1:{pc.port}", own_files) + "pc/"
        for each in (pc.url, relay):  # (Java's first pictures: it compiles as it goes)
            watches(each, pc)
        middle = {}
        for name, address in (("straight", pc.url), ("through the relay", relay)):
            pictures, words = zip(*watches(address, pc), strict=True)
            middle[name] = sorted(pictures)[20], sorted(words)[20]
            print(f"\n{name}: a picture {middle[name][0]:.2f} ms in the middle, "
                  f"{max(pictures):.2f} at most; its word {middle[name][1]:.2f}")  # fmt: skip
        # (its times hold for Linux, which Android is: on Windows, where the app never runs, one
        # step of the two takes a tick of the system's clock, 16 ms)
        if os.name != "nt":
            for straight, relayed in zip(*middle.values(), strict=True):
                assert relayed - straight < 5


@pytest.mark.parametrize("way", ["codecs", "pieces"])
def test_the_computers_own_pictures_in_the_page(app, own_files, way):
    """The recorded stream, the page's real player, both its ways, and the relay between."""
    from phone_pc import Pc
    from test_app_ux_phones import shows, until
    from test_phone_video import plays_h264

    def lies(page, number):
        image = Image.open(io.BytesIO(page.screenshot())).convert("RGB")
        for (x, y), colour in phone_stream.places(number).items():
            seen = image.getpixel((int(image.width * x), int(image.height * y)))
            if max(abs(a - b) for a, b in zip(seen, colour, strict=True)) > 8:
                return False
        return True

    recorded = phone_stream.pictures()
    size = {"width": 432, "height": 960}
    with (
        plays_h264() as chrome,
        Pc(stream=recorded) as pc,
        the_page(app, pc, own_files, size=size, browser=chrome) as page,
    ):
        pc.look(432, 960, colour=(20, 60, 120))
        shows(page, (20, 60, 120))
        if way == "pieces":
            page.evaluate("delete globalThis.VideoDecoder")
        pc.upto = 1
        pc.tell("video", on=True)
        until(page, lambda: 1 in pc.seen, "not one picture")
        until(page, lambda: lies(page, 1), "not that one")
        pc.upto = len(recorded)
        until(page, lambda: len(recorded) in pc.seen, "it stands still", 30)
        until(page, lambda: lies(page, len(recorded)), "not the last one")
        film = {"way": "file"} if way == "pieces" else {}
        assert pc.wishes == [{"width": "864", "height": "1920", "fps": "60", **film}]
        delays = sorted((pc.seen[each] - pc.sent[each]) * 1000 for each in pc.sent)
        print(f"\n{way}: sent and seen {delays[20]:.0f} ms in the middle, {delays[-1]:.0f} at most")
        # the panel's own theme again
        pc.tell("video", on=False)
        until(page, lambda: pc.videos_over == 1, "the stream goes on")
        shows(page, (20, 60, 120))
        assert page.locator("#stream > *").count() == 0


def test_a_pc_at_another_address_is_the_same_page(app, own_files):
    """The PC is gone and comes back somewhere else: the page goes on, at its own address."""
    from phone_pc import Pc
    from test_app_ux_phones import shows, until

    with Pc() as pc, the_page(app, pc, own_files, expected=["502"]) as page:
        pc.look()
        shows(page, (200, 40, 60))
        page.evaluate("window.stays = true")
        port = pc.port
        pc.stop()
        until(page, lambda: int(app("counts").split()[1]) > 0)
        assert app("here", f"127.0.0.1:{port}", "1", pc.token) == "away"
        pc.away = False
        pc.start()
        assert pc.port != port
        assert app("here", f"127.0.0.1:{pc.port}", "1", pc.token) == "YES"
        app("pc", f"127.0.0.1:{pc.port}")
        page.evaluate("dispatchEvent(new Event('online'))")  # (as the app says so)
        until(page, lambda: len(pc.visits) == 2)
        pc.look(colour=(20, 60, 120))
        shows(page, (20, 60, 120))
        assert page.evaluate("window.stays") is True


def test_a_device_that_was_removed_leaves(app, own_files):
    from phone_pc import Pc
    from test_app_ux_phones import until

    with Pc() as pc, the_page(app, pc, own_files) as page:
        pc.tell("bye", why="removed")
        until(page, lambda: ["leave"] in page.evaluate("window.calls"))
        assert app("here", f"127.0.0.1:{pc.port}", "another", "x") == "REMOVED"


def test_a_page_somebody_changed_on_its_way_reaches_nobody(app, own_files):
    """http is not encrypted: whoever sits between could put a script of his own into the page.
    It gets out neither to the internet nor to another device or port."""
    from phone_pc import Pc
    from test_app_ux_phones import a_phone

    pytest.importorskip("playwright.sync_api")
    tries = """async (other) => {
      const failed = (work) => work.then(() => 'got out', () => 'stayed');
      const loads = (element, place) => new Promise((done, no) => {
        element.onload = done; element.onerror = no; element.src = place;
        document.body.append(element);
      });
      const socket = new Promise((done, no) => {
        const made = new WebSocket(other.replace('http', 'ws'));
        made.onopen = done; made.onerror = no;
      });
      return Promise.all([
        failed(fetch(other, {mode: 'no-cors'})),
        failed(loads(new Image(), other)),
        failed(loads(document.createElement('script'), other)),
        failed(socket),
        failed(Promise.resolve().then(() => { if (!navigator.sendBeacon(other)) throw 0; })),
      ]);
    }"""
    with Pc() as pc, Pc() as other:
        address = app("relay", f"127.0.0.1:{pc.port}", own_files)
        with a_phone(expected=["Security Policy", "violates", "refused", "Failed"]) as page:
            page.goto(f"{address}pc/")
            page.wait_for_selector("#go:visible")
            assert page.evaluate(tries, other.url) == ["stayed"] * 4 + ["got out"]
            page.wait_for_timeout(300)
        assert other.asked == [] and other.visits == []


# -- the app's own server, the real one -----------------------------------------------------------


def phones_at(url):
    """Settings' card of the phones, as its server has it: asked, or told what to do."""

    def phones(**what):
        headers = {"Content-Type": "application/json", "X-Libre-Panel": url.token}
        body = json.dumps(what).encode() if what else None
        request = urllib.request.Request(f"{url}api/phones", body, headers)
        with urllib.request.urlopen(request, timeout=10) as answer:
            return json.load(answer)

    return phones


def test_the_real_server_lets_the_app_in(app, own_files, isolated_home):
    pytest.importorskip("playwright.sync_api")
    from test_app_browser import running_app
    from test_app_ux_phones import a_phone, free_port, until

    port = free_port()
    isolated_home.mkdir(parents=True, exist_ok=True)
    text = (
        f'theme = "slate"\nlanguage = "de"\n[device]\ndriver = "virtual"\n[phones]\nport = {port}\n'
    )
    (isolated_home / "config.toml").write_text(text, encoding="utf-8")

    with running_app() as (_, url):
        phones = phones_at(url)
        code = phones(action="pair")["pairing"]["code"]
        # (the code is there a moment before its door is open: nobody types that quickly)
        end = time.monotonic() + 20
        while not phones()["running"]:
            assert time.monotonic() < end, phones()
            time.sleep(0.05)
        at = f"127.0.0.1:{port}"
        assert app("pair", at, "WRONG234", "x").startswith("refused Das ist nicht der Code.")
        said, phone, token = app("pair", at, f"{code[:4]}-{code[4:]}", "Mein Tablet").split(" ")
        assert said == "phone"
        assert app("pair", at, code, "x").startswith("refused Dieser Code gilt nicht mehr.")
        assert app("here", at, phone, token) == "YES"
        assert app("here", at, phone, token[:-1]) == "NO"
        assert app("here", at, "0123456789abcdef", token) == "REMOVED"
        address = app("relay", at, own_files)
        with a_phone(expected=["wasm", "404", "403"]) as page:
            page.add_init_script(BRIDGE)
            page.goto(f"{address}pc/#t={token}")

            until(page, lambda: phones()["phones"][0]["connected"], "it is not there")
            assert phones()["phones"][0]["name"] == "Mein Tablet"
            phones(action="remove", id=phone)
            until(page, lambda: ["leave"] in page.evaluate("window.calls"))


# -- the demonstration ----------------------------------------------------------------------------


@pytest.mark.parametrize("size", [(412, 915), (915, 412), (800, 1280), (360, 640), (1024, 768)])
def test_the_demonstration_draws_by_itself(app, own_files, size):
    """Every theme it goes through, on every shape of screen, without a warning, and nothing is
    asked for but the app's own files."""
    pytest.importorskip("playwright.sync_api")
    from test_app_ux_phones import a_phone, until

    address = app("relay", "127.0.0.1:1", own_files)  # (nobody is there)
    said, asked = [], []
    with a_phone({"width": size[0], "height": size[1]}) as page:
        page.on("console", lambda message: said.append(message.text))
        page.on("request", lambda request: asked.append(request.url))
        page.goto(f"{address}own/demo/index.html?language=de")
        script = (APP / "assets" / "demo" / "demo.js").read_text(encoding="utf-8")
        themes = len(re.findall(r'^  "?[\w-]+"?: "', script, re.M))
        assert themes >= 5
        seen = []
        for n in range(themes):
            until(page, lambda: page.evaluate("document.body.dataset.theme") not in [None, *seen],
                  timeout=30)  # fmt: skip
            seen.append(page.evaluate("document.body.dataset.theme"))
            box = page.locator("#panel").bounding_box()
            assert abs(box["width"] - size[0]) <= 1 or abs(box["height"] - size[1]) <= 1
            assert box["width"] * box["height"] > 0.95 * size[0] * size[1]
            page.wait_for_timeout(3200 if n == 0 else 200)  # (the worker says warnings after 3 s)
            if n + 1 < themes:
                page.touchscreen.tap(size[0] / 2, size[1] / 2)
    assert said == []
    assert asked and all(each.startswith(address + "own/") for each in asked), asked


# -- its words ------------------------------------------------------------------------------------


def words(language=""):
    root = ET.parse(APP / "res" / f"values{language and '-' + language}" / "strings.xml").getroot()
    return {
        each.get("name"): re.sub(r"\\(.)", r"\1", each.text)
        for each in root
        if each.get("translatable") != "false"
    }


@pytest.mark.parametrize("language", LANGUAGES)
def test_every_word_is_there_in_every_language(language):
    """And where the app on the PC says the same, it says it in the same words."""
    kept = json.loads((ROOT / "data" / "locale" / f"{language}.json").read_text("utf-8"))
    english, theirs = words(), words(language)
    assert list(theirs) == list(english)
    for name, text in english.items():
        assert theirs[name].strip()
        assert re.findall(r"%\d\$s", theirs[name]) == re.findall(r"%\d\$s", text)
    same = {name: text for name, text in english.items() if text in kept["messages"]}
    assert {"code", "connect", "away", "trying", "unpaired", "cancel", "close"} <= set(same)
    # (one word, another meaning there: a noun on the PC)
    for name in set(same) - {"update"}:
        assert theirs[name] == kept["messages"][same[name]], name
    # (the way to the card in Settings, in Settings' own words)
    for step in ("Settings", "Panel", "Phone or tablet as a panel"):
        assert kept["messages"][step] in theirs["connect_lead"]


def test_no_word_is_left_over():
    code = "".join(path.read_text(encoding="utf-8") for path in (CODE / "app").glob("*.java"))
    layout = (APP / "res" / "layout" / "connect.xml").read_text(encoding="utf-8")
    for name in words():
        assert f"R.string.{name}" in code or f"@string/{name}" in layout, name


@pytest.mark.parametrize("place", ["en-US", "de-DE"])
def test_the_stores_page_fits_the_store(place):
    """What Google Play takes: texts of a length, pictures of a size (docs/ANDROID.md)."""
    folder = APP / "fastlane" / "metadata" / "android" / place
    most = {"title": 30, "short_description": 80, "full_description": 4000}
    for name, length in most.items():
        text = (folder / f"{name}.txt").read_text(encoding="utf-8").strip()
        assert 0 < len(text) <= length, name
    images = folder / "images"
    with Image.open(images / "icon.png") as icon:
        assert (icon.size, icon.mode) == ((512, 512), "RGBA")
    assert (images / "icon.png").stat().st_size <= 1024 * 1024
    with Image.open(images / "featureGraphic.png") as top:
        assert (top.size, top.mode) == ((1024, 500), "RGB")
    for kind, count in {"phoneScreenshots": 4, "tenInchScreenshots": 2}.items():
        shots = sorted((images / kind).iterdir())
        assert len(shots) == count
        for path in shots:
            with Image.open(path) as shot:
                short, long = sorted(shot.size)
            assert 1080 <= short and long <= 3840 and long <= 2 * short, path


# -- what it may do -------------------------------------------------------------------------------


def test_it_asks_for_the_network_and_nothing_else(tmp_path):
    root = ET.parse(APP / "AndroidManifest.xml").getroot()
    asked = [each.get(ANDROID + "name") for each in root if each.tag.startswith("uses-permission")]
    assert asked == ["android.permission.INTERNET"]
    made = ET.parse(build().manifest(37, tmp_path)).getroot()
    asked = [each.get(ANDROID + "name") for each in made if each.tag.startswith("uses-permission")]
    assert asked == ["android.permission.INTERNET", "android.permission.ACCESS_LOCAL_NETWORK"]
    assert made.find("uses-sdk").get(ANDROID + "targetSdkVersion") == "37"
    application = root.find("application")
    assert application.get(ANDROID + "allowBackup") == "false"
    # http, unencrypted, inside this device alone (the switch in the manifest is Android 6's)
    assert application.get(ANDROID + "networkSecurityConfig") == "@xml/network"
    network = ET.parse(APP / "res" / "xml" / "network.xml").getroot()
    allowed = {each.tag: each.get("cleartextTrafficPermitted") for each in network}
    assert allowed == {"base-config": "false", "domain-config": "true"}
    assert [each.text for each in network.iter("domain")] == ["127.0.0.1"]
    switches = {
        each.get(ANDROID + "name"): each.get(ANDROID + "value")
        for each in application.findall("meta-data")
    }
    assert switches["android.webkit.WebView.MetricsOptOut"] == "true"
    assert switches["android.webkit.WebView.EnableSafeBrowsing"] == "false"
    # open to others: the window, the home screen (off) and the screensaver (Android's alone)
    open_ = {
        each.get(ANDROID + "name"): (
            each.get(ANDROID + "enabled"),
            each.get(ANDROID + "permission"),
        )
        for each in application
        if each.get(ANDROID + "exported") == "true"
    }
    assert open_ == {
        "librepanel.app.PanelActivity": (None, None),
        "librepanel.app.Home": ("false", None),
        "librepanel.app.PanelDream": (None, "android.permission.BIND_DREAM_SERVICE"),
    }


def test_the_plain_classes_know_nothing_of_android():
    for path in (CODE / "core").glob("*.java"):
        assert not re.search(r"import (android|org\.json)", path.read_text(encoding="utf-8")), path


def test_the_page_and_the_app_agree():
    """What the page asks of the app is what the app offers, no more; its name is one."""
    page = (ROOT / "data" / "phone" / "phone.js").read_text(encoding="utf-8")
    view = (CODE / "app" / "PanelView.java").read_text(encoding="utf-8")
    offered = re.findall(r"@JavascriptInterface\s+public void (\w+)", view)
    assert sorted(offered) == sorted(set(re.findall(r"\bapp\??\.(\w+)", page)))
    assert '"LibrePanelApp"' in view and "window.LibrePanelApp" in page
    name = ET.parse(APP / "AndroidManifest.xml").getroot().get("package")
    assert re.search(r'^const APP_ID = "(.*)";$', page, re.M)[1] == name
    # (the link of "Open in the app": what the manifest lets in and the window reads)
    link = re.search(r"intent://(\w+)\?\$\{told\}#Intent;scheme=(\w+);", page)
    # (and where it leads without the app: a part of the website, in both its languages)
    about = re.search(r'^const APP_PAGE = "https://syntensa.github.io/libre-panel/";$', page, re.M)
    assert about and '${language === "de" ? "de/" : ""}#android-app' in page
    for site in ("index.html", "de/index.html"):
        assert ' id="android-app"' in (ROOT / "site" / site).read_text(encoding="utf-8"), site
    data = ET.parse(APP / "AndroidManifest.xml").getroot().find(".//data")
    assert (data.get(ANDROID + "host"), data.get(ANDROID + "scheme")) == link.groups()
    assert "new URLSearchParams({ address: location.host, code:" in page
    window = (CODE / "app" / "PanelActivity.java").read_text(encoding="utf-8")
    assert re.findall(r'getQueryParameter\("(\w+)"\)', window) == ["address", "code"]


def test_the_name_stands_in_one_place():
    """The package name can never change once the app is published: it is read from the manifest
    wherever it is needed, so that until then a change is a change of one line."""
    name = ET.parse(APP / "AndroidManifest.xml").getroot().get("package")
    where = [
        path.relative_to(APP).as_posix()
        for path in APP.rglob("*")
        if path.is_file()
        and "build" not in path.relative_to(APP).parts
        and name.encode() in path.read_bytes()
    ]
    assert where == ["AndroidManifest.xml"]


# -- how it is built ------------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("version", "number"),
    [
        ("0.9.12", 91299),
        ("0.9.13rc1", 91301),
        ("0.9.13", 91399),
        ("1.0.0", 1000099),
        ("0.10.0", 100099),
    ],
)
def test_a_newer_version_has_a_higher_number(tmp_path, monkeypatch, version, number):
    module = build()
    (tmp_path / "pyproject.toml").write_text(f'[project]\nversion = "{version}"\n')
    monkeypatch.setattr(module, "ROOT", tmp_path)
    assert module.version() == (version, number)


def test_what_is_too_new_for_the_oldest_android_is_found(tmp_path):
    if not java_is_there():
        pytest.skip("needs a Java compiler, 17 or newer")
    versions = tmp_path / "api-versions.xml"
    versions.write_text(
        '<api version="3"><class name="java/lang/Object" since="1"><method name="&lt;init>()V"/>'
        '<method name="hashCode()I"/></class>'
        '<class name="java/util/List" since="1"><extends name="java/lang/Object"/>'
        '<method name="size()I"/><method name="of()Ljava/util/List;" since="30"/></class>'
        '<class name="java/util/ArrayList" since="1"><extends name="java/lang/Object"/>'
        '<implements name="java/util/List"/><method name="&lt;init>()V"/></class></api>'
    )
    (tmp_path / "Old.java").write_text(
        "class Old { int a() { return new java.util.ArrayList<String>().size(); } }"
    )
    new = "class %s { int a() { return java.util.List.of().size()"
    new += " + java.util.Optional.empty().hashCode(); } }"
    (tmp_path / "New.java").write_text(new % "New")
    (tmp_path / "Since30.java").write_text(new % "Since30")
    out = tmp_path / "classes"
    subprocess.run(["javac", "--release", "17", "-d", out, *tmp_path.glob("*.java")], check=True)
    wrong = "\n".join(build().newer(out, 23, versions))
    assert "Old" not in wrong
    assert "New: java/util/List of()Ljava/util/List; (since API 30)" in wrong
    assert "New: java/util/Optional  (not in Android)" in wrong
    assert "Since30: java/util/List" not in wrong and "Since30: java/util/Optional" in wrong
