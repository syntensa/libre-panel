"""Libre Panel's app for Android on a device: an emulator, as .github/workflows/android.yml starts
one, or a phone on a cable. What a phone does is asked of Android (adb), what reaches the PC of a
stand-in for it on this computer (phone_pc.py), and once of Libre Panel itself.

    export LIBRE_PANEL_ANDROID_APK=android/build/libre-panel-...-debug.apk
    pytest tests/test_android_device.py

Without that everything here is skipped. It takes the app off the device first, and changes its
settings (screen timeout, brightness, screensaver): no phone to do this to but one to try things on.

A phone on a cable reaches this computer as "localhost" through ``adb reverse``, an emulator as
10.0.2.2, as it always does."""

from __future__ import annotations

import base64
import contextlib
import io
import json
import os
import re
import secrets
import shutil
import socket
import struct
import subprocess
import time
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

import pytest
from phone_pc import PAGE, Pc
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
APK = os.environ.get("LIBRE_PANEL_ANDROID_APK", "")
OLDEST = 96  # (PanelView.OLDEST)
NAME = ET.parse(ROOT / "android" / "AndroidManifest.xml").getroot().get("package")
VIEW = "android.intent.action.VIEW"
LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
WORDS = {
    each.get("name"): re.sub(r"\\(.)", r"\1", each.text)
    for each in ET.parse(ROOT / "android" / "res" / "values" / "strings.xml").getroot()
}

pytestmark = pytest.mark.skipif(not APK, reason="needs a device and LIBRE_PANEL_ANDROID_APK")


def adb(*command, binary=False, check=True):
    home = os.environ.get("ANDROID_HOME", "")
    beside = Path(home) / "platform-tools" / "adb"
    program = str(beside) if home and beside.is_file() else shutil.which("adb")
    done = subprocess.run([program, *map(str, command)], capture_output=True, timeout=180)
    if check and done.returncode:
        raise AssertionError(f"adb {command}: {done.stdout.decode()}{done.stderr.decode()}")
    return done.stdout if binary else done.stdout.decode("utf-8", "replace")


def shell(command, check=True):
    return adb("shell", command, check=check)


def until(there, what, timeout=30.0):
    """Waits for it; what it was, once it is something."""
    end = time.monotonic() + timeout
    while True:
        found = there()
        if found:
            return found
        assert time.monotonic() < end, what() if callable(what) else what
        time.sleep(0.25)


# -- what is on the screen ------------------------------------------------------------------------


def screen():
    return Image.open(io.BytesIO(adb("exec-out", "screencap", "-p", binary=True))).convert("RGB")


def near(one, other, most=6):
    return all(abs(a - b) <= most for a, b in zip(one, other, strict=True))


def shows(colour, timeout=30.0):
    """The stand-in's panel fills the screen with its colour."""
    seen = []

    def there():
        image = screen()
        width, height = image.size
        at = [(0.5, 0.5), (0.2, 0.4), (0.8, 0.7), (0.98, 0.97)]
        seen[:] = [image.getpixel((int(width * x), int(height * y))) for x, y in at]
        return all(near(each, colour) for each in seen)

    until(there, lambda: f"not {colour} but {seen}", timeout)


def nodes():
    """What Android's own reader of screens finds: (text, id, on, middle)."""
    shell("uiautomator dump /sdcard/ui.xml", check=False)
    text = shell("cat /sdcard/ui.xml; rm -f /sdcard/ui.xml", check=False)
    try:
        root = ET.fromstring(text[text.index("<?xml") :].encode())
    except (ValueError, ET.ParseError):
        return []
    found = []
    for each in root.iter("node"):
        x0, y0, x1, y1 = map(int, re.findall(r"-?\d+", each.get("bounds")))
        name = each.get("resource-id").rpartition("/")[2]
        found.append((each.get("text"), name, each.get("enabled") == "true",
                      ((x0 + x1) // 2, (y0 + y1) // 2)))  # fmt: skip
    return found


def node(text=None, name=None, timeout=30.0):
    def there():
        for each in nodes():
            # (a button's words may come in capitals, as it shows them)
            same = text is None or each[0].casefold() == text.casefold()
            if same and (name is None or each[1] == name):
                return each
        return None

    return until(there, lambda: f"no {text or name} in {nodes()}", timeout)


def tap(text=None, name=None):
    x, y = node(text, name)[3]
    shell(f"input tap {x} {y}")


def back():
    shell("input keyevent BACK")


# -- the page inside the app, through the port debug builds open for a browser's developer tools ---


class Inside:
    """Asks the page: one question, one answer, over the WebSocket of its developer tools."""

    def __enter__(self):
        pid = shell(f"pidof {NAME}").split()[0]
        self.port = int(adb("forward", "tcp:0", f"localabstract:webview_devtools_remote_{pid}"))
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{self.port}/json", timeout=10) as told:
                pages = [each for each in json.load(told) if each["type"] == "page"]
            path = pages[0]["webSocketDebuggerUrl"].split("/", 3)[3]
            self.wire = socket.create_connection(("127.0.0.1", self.port), 20)
            key = base64.b64encode(secrets.token_bytes(16)).decode()
            asked = f"GET /{path} HTTP/1.1\r\nHost: 127.0.0.1:{self.port}\r\nUpgrade: websocket\r\n"
            asked += f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
            self.wire.sendall((asked + "Sec-WebSocket-Version: 13\r\n\r\n").encode())
            head = b""
            while not head.endswith(b"\r\n\r\n"):
                head += self.exactly(1)
            assert b" 101 " in head, head
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        with contextlib.suppress(AttributeError):
            self.wire.close()
        adb("forward", "--remove", f"tcp:{self.port}", check=False)

    def exactly(self, count):
        data = b""
        while len(data) < count:
            some = self.wire.recv(count - len(data))
            assert some, "the page hung up"
            data += some
        return data

    def __call__(self, expression):
        told = {"expression": expression, "returnByValue": True, "awaitPromise": True}
        asked = json.dumps({"id": 1, "method": "Runtime.evaluate", "params": told}).encode()
        mask = secrets.token_bytes(4)
        masked = bytes(byte ^ mask[i % 4] for i, byte in enumerate(asked))
        self.wire.sendall(struct.pack(">BBH", 0x81, 0xFE, len(asked)) + mask + masked)
        while True:
            _, length = self.exactly(2)
            if length >= 126:
                size = 2 if length == 126 else 8
                length = int.from_bytes(self.exactly(size), "big")
            answer = json.loads(self.exactly(length))
            if answer.get("id") == 1:
                assert "exceptionDetails" not in answer["result"], answer
                return answer["result"]["result"].get("value")


# -- the device -----------------------------------------------------------------------------------


@pytest.fixture(scope="module")
def device():
    """The app, fresh on the device; its Android and its WebView."""
    adb("wait-for-device")
    until(lambda: shell("getprop sys.boot_completed").strip() == "1", "it does not start", 300)
    adb("uninstall", NAME, check=False)
    adb("install", "-r", APK)
    for scale in (
        "window_animation_scale",
        "transition_animation_scale",
        "animator_duration_scale",
    ):
        shell(f"settings put global {scale} 0")
    shell("settings put global stay_on_while_plugged_in 0")
    shell("settings put system screen_off_timeout 600000")
    shell("settings put system screen_brightness_mode 0; settings put system screen_brightness 200")
    shell("locksettings set-disabled true", check=False)
    # (Android's own note about leaving the full screen, shown once over the first one)
    shell("settings put secure immersive_mode_confirmations confirmed")
    shell("input keyevent WAKEUP; wm dismiss-keyguard", check=False)
    api = int(shell("getprop ro.build.version.sdk"))
    said = shell("dumpsys webviewupdate")
    found = re.search(r"Current WebView package \(name, version\): \(([\w.]+), (\d+)\.", said)
    web = int(found[2]) if found else 0
    print(f"\nAndroid API {api}, WebView {web}")
    yield api, web
    adb("logcat", "-d", check=False)


@pytest.fixture
def new_enough(device):
    if device[1] < OLDEST:
        pytest.skip(f"this device's WebView is {device[1]}: the page needs {OLDEST}")
    return device


def picture(name):
    """The screen as it is, kept for who reads the run (and for the store)."""
    folder = ROOT / "pictures"
    folder.mkdir(exist_ok=True)
    screen().save(folder / f"{name}.png")


@pytest.fixture
def fresh(new_enough, request):
    """The app as after its installation, and the device as it lies there."""
    shell(f"am force-stop {NAME}; pm clear {NAME}")
    if new_enough[0] >= 37:  # (how it asks: test_android_17_asks_for_the_home_network)
        shell(f"pm grant {NAME} {LOCAL_NETWORK}", check=False)
    shell("input keyevent WAKEUP; wm dismiss-keyguard", check=False)
    yield
    picture(request.node.name)
    shell(f"am force-stop {NAME}")
    print(shell("logcat -d -t 200 -s AndroidRuntime:E chromium:I", check=False))


def start():
    shell(f"am start -W -n {NAME}/librepanel.app.PanelActivity")


def host(port):
    """This computer, as the device reaches it."""
    if "emulator" in adb("get-serialno"):
        return f"10.0.2.2:{port}"
    adb("reverse", f"tcp:{port}", f"tcp:{port}")
    return f"localhost:{port}"


def connect(port, code, address=None):
    """Connected as with "Open in the app" on the phone's page: the link, then the button."""
    link = f"librepanel://pair?address={address or host(port)}&code={code}"
    shell(f"am start -W -a {VIEW} -c android.intent.category.BROWSABLE -d '{link}'")
    node(name="go")
    tap(name="go")


@contextlib.contextmanager
def connected(**more):
    with Pc(**more) as pc:
        connect(pc.port, pc.code)
        until(lambda: pc.visits, lambda: f"no visit; {pc.asked} {nodes()}")
        yield pc


# -- the tests ------------------------------------------------------------------------------------


def test_the_app_opens_and_an_old_webview_is_said(device):
    shell(f"pm clear {NAME}")
    start()
    if device[1] >= OLDEST:
        assert node(WORDS["connect"], "go")[2]
        assert node(WORDS["demo"], "demo")[2]
        assert not [each for each in nodes() if each[1] == "wrong"]
    else:
        assert node(WORDS["too_old"], "wrong")
        assert node(WORDS["update"], "go")[2]
        assert not node(WORDS["demo"], "demo")[2]
    picture(f"start-{device[0]}")
    shell(f"am force-stop {NAME}")


def test_the_demonstration_draws(fresh):
    """Without a PC, as Google's reviewers have none: a panel that moves, full screen."""
    start()
    tap(name="demo")

    def drawn():
        small = screen().resize((160, 160))
        return len(small.getcolors(160 * 160)) > 600 and small

    first = until(drawn, "nothing was drawn", 60)
    time.sleep(3)
    second = until(drawn, "nothing was drawn")
    assert first.tobytes() != second.tobytes()  # (the clock, the needles)
    with Inside() as page:
        assert page("document.body.dataset.theme").startswith("lumen-v2")
        assert page("typeof window.LibrePanelApp") == "undefined"
        size = page("[innerWidth, innerHeight, devicePixelRatio]")
        width, height = screen().size
        assert abs(size[0] * size[2] - width) <= 3 and abs(size[1] * size[2] - height) <= 3
        shell(f"input tap {width // 2} {height // 2}")
        until(lambda: page("document.body.dataset.theme").startswith("arena-v2"), "no next theme")
    back()
    tap(WORDS["menu_end_demo"])
    assert node(name="address")


def test_the_start_in_german(fresh, new_enough):
    """Android gives an app a language of its own since 13; the screen fits it, and turned too."""
    if new_enough[0] < 33:
        pytest.skip("needs Android 13")
    shell(f"cmd locale set-app-locales {NAME} --user current --locales de")
    try:
        start()
        assert node("Verbinden", "go")[2] and node("Vorführung ohne PC", "demo")
        picture("start-de")
        tap("Über diese App")
        until(lambda: any("atenschutz" in each[0].lower() for each in nodes()), "no way to it")
        picture("about-de")
        back()
    finally:
        shell(f"cmd locale set-app-locales {NAME} --user current --locales en")


def test_a_link_fills_the_fields_and_one_tap_connects(fresh):
    with Pc() as pc:
        link = f"librepanel://pair?address={host(pc.port)}&code=ABCD-EFGH"
        shell(f"am start -W -a {VIEW} -d '{link}'")
        assert node(name="address")[0] == host(pc.port)
        assert node(name="code")[0] == "ABCD-EFGH"
        time.sleep(1)
        assert pc.asked == []  # (any page can bring such a link: nothing by itself)
        tap(name="go")
        until(lambda: pc.visits, "no visit")
        ((_, path, body),) = pc.asked
        model = shell("getprop ro.product.model").strip()
        assert (path, json.loads(body)["name"]) == ("/pair", model)
        told = pc.visits[0][1]
        size = screen().size
        for side, pixels in zip(("width", "height"), size, strict=True):
            assert abs(told[side] * told["ratio"] - pixels) <= 3  # (the whole screen)
        pc.look(int(told["width"]), int(told["height"]), colour=(20, 60, 120))
        shows((20, 60, 120))
        with Inside() as page:
            print("\nwhat the page has:", page("navigator.userAgent"))
            assert page("isSecureContext") is True
            assert page("typeof VideoDecoder") == "function"
            offered = page("Object.keys(LibrePanelApp).concat(typeof LibrePanelApp.keepOn)")
            print("what the app offers it:", offered)
            assert offered[-1] == "function"
            out = page("fetch('https://example.com/', {mode: 'no-cors'}).then(() => 1, () => 0)")
            assert out == 0


def test_a_wrong_code_and_a_wrong_address_are_said(fresh):
    with Pc() as pc:
        connect(pc.port, "WRONG234")
        assert node("That is not the code.", "wrong")
        assert node(name="go")[2]
        pc.stop()
        tap(name="go")
        assert node(WORDS["away"], "wrong")
    connect(1, "ABCDEFGH", "93.184.216.34:8766")  # (no address at home: the link does nothing)
    assert "93.184" not in node(name="address")[0]


def test_what_the_pc_says_is_there_at_once(fresh):
    """From the PC's word to the page's answer and back: the line that does not end is not held
    back on its way through the app, nor are the files by it."""
    with connected() as pc:
        took = []
        for n in range(30):
            name = pc.name(b"%d" % n)
            began = time.perf_counter()
            pc.look(files=[name])
            until(lambda name=name: ("GET", f"/file/{name}", "") in pc.asked, "no answer", 10)
            took.append(time.perf_counter() - began)
            time.sleep(0.1)
        took = sorted(round(each * 1000) for each in took)
        print(f"\nthere and back: {took[15]} ms in the middle, {took[0]} to {took[-1]}")
        assert took[15] < 700  # (`until` looks every 250 ms)


def test_the_screen_stays_on_and_only_with_the_panel(fresh):
    awake = lambda: "mWakefulness=Awake" in shell("dumpsys power")  # noqa: E731
    with connected() as pc:
        pc.look(colour=(20, 60, 120))
        shows((20, 60, 120))
        shell("settings put system screen_off_timeout 5000")
        try:
            time.sleep(15)
            assert awake()
            # without the panel it goes out: so it was the panel that kept it on
            shell("input keyevent HOME")
            until(lambda: not awake(), "the screen never goes out here", 60)
            # woken, and the app again: the panel goes on by itself
            shell("input keyevent WAKEUP; wm dismiss-keyguard", check=False)
            before = len(pc.visits)
            start()
            until(lambda: len(pc.visits) > before, "no new visit")
            pc.look(colour=(120, 60, 20))
            shows((120, 60, 20))
            assert len([path for _, path, _ in pc.asked if path == "/pair"]) == 1
        finally:
            shell("settings put system screen_off_timeout 600000")
            shell("input keyevent WAKEUP; wm dismiss-keyguard", check=False)


def test_the_light_is_the_devices_own(fresh):
    def light():
        windows = shell("dumpsys window windows")
        ours = windows[windows.index(f"{NAME}/librepanel.app.PanelActivity") :]
        found = re.search(r"sbrt=([\d.]+)", ours.split("Window #", 2)[0])
        return float(found[1]) if found else None

    with connected() as pc:
        pc.look()
        shows((200, 40, 60))
        assert light() is None
        pc.tell("light", brightness=50)
        until(lambda: light() is not None, "the light stays")
        assert abs(light() - 200 / 255 / 2) < 0.01
        pc.tell("light", brightness=100)
        until(lambda: light() is None, "the light does not come back")


def test_turned_the_panel_turns(fresh):
    with connected() as pc:
        pc.look()
        first = pc.visits[0][1]
        if "emulator" not in adb("get-serialno"):
            pytest.skip("only an emulator is turned by this")
        adb("emu", "rotate")
        try:
            told = until(
                lambda: [json.loads(body) for _, path, body in list(pc.asked) if path == "/screen"],
                "it was not told",
            )[-1]
            assert (told["width"] > told["height"]) != (first["width"] > first["height"])
            assert len(pc.visits) == 1  # (the same page, the same visit)
            pc.look(int(told["width"]), int(told["height"]), colour=(20, 60, 120))
            shows((20, 60, 120))
        finally:
            for _ in range(3):
                adb("emu", "rotate")


def test_a_lost_connection_comes_back_by_itself(fresh):
    with connected() as pc:
        pc.look()
        shows((200, 40, 60))
        port = pc.port
        pc.stop()
        time.sleep(9)
        middle = screen()
        middle = middle.getpixel((middle.size[0] // 2, middle.size[1] // 3))
        assert not near(middle, (200, 40, 60), 20), middle  # (dimmed, with a note)
        pc.away = False
        before = len(pc.visits)
        pc.start(port)
        until(lambda: len(pc.visits) > before, "it does not come back", 60)
        pc.look(colour=(20, 60, 120))
        shows((20, 60, 120))
        # and where the app is started while the PC is gone
        pc.stop()
        shell(f"am force-stop {NAME}")
        start()
        assert node(WORDS["trying"])
        pc.away = False
        before = len(pc.visits)
        pc.start(port)
        until(lambda: len(pc.visits) > before, "it does not come by itself", 60)


def test_a_pc_with_another_address_is_found(fresh):
    """The router gave the PC another address: the app looks for it in the home network, and it is
    this one alone that proves itself."""
    if "emulator" not in adb("get-serialno"):
        pytest.skip("the emulator's network is known: 10.0.2.0/24, this computer at .2")
    kept = "shared_prefs/panel.xml"
    with connected() as pc:
        shell(f"am force-stop {NAME}")
        moved = f"run-as {NAME} sed -i s/10.0.2.2:/10.0.2.77:/g {kept}"
        shell(moved)
        assert "10.0.2.77:" in shell(f"run-as {NAME} cat {kept}")
        before = len(pc.visits)
        start()
        began = time.monotonic()
        until(lambda: len(pc.visits) > before, "it was not found", 120)
        print(f"\nfound after {time.monotonic() - began:.0f} s")
        until(lambda: "10.0.2.2:" in shell(f"run-as {NAME} cat {kept}"), "not kept")


def test_the_screensaver_is_the_panel(fresh):
    dream = f"{NAME}/librepanel.app.PanelDream"
    with connected() as pc:
        pc.look()
        shows((200, 40, 60))
        shell("input keyevent HOME")
        shell(f"settings put secure screensaver_components {dream}")
        shell("settings put secure screensaver_enabled 1")
        shell("settings put secure screensaver_activate_on_sleep 1")
        before = len(pc.visits)
        shell("cmd dreams start-dreaming || am start -n com.android.systemui/.Somnambulator",
              check=False)  # fmt: skip
        until(lambda: len(pc.visits) > before, lambda: "no visit: " + shell("dumpsys dreams"), 60)
        pc.look(colour=(20, 60, 120))
        shows((20, 60, 120))
        assert "PanelDream" in shell("dumpsys dreams")
        # a touch ends it, and the PC hears so
        shell("input keyevent WAKEUP")
        until(lambda: not near(screen().getpixel((9, 400)), (20, 60, 120)), "it stays")


def test_a_device_that_was_removed_is_told(fresh):
    with connected() as pc:
        pc.look()
        shows((200, 40, 60))
        pc.tell("bye", why="removed")
        assert node(WORDS["unpaired"], "wrong")
        assert node(name="address")[0] == host(pc.port)  # (for the next code)
        assert "token" not in shell(f"run-as {NAME} cat shared_prefs/panel.xml")


def test_the_app_as_the_home_screen(fresh):
    entry = f"{NAME}/librepanel.app.Home"
    home = shell("cmd package resolve-activity --brief -c android.intent.category.HOME "
                 "-a android.intent.action.MAIN").split()[-1]  # fmt: skip
    with connected() as pc:
        back()
        tap(WORDS["menu_home"])
        tap(WORDS["go_on"])
        time.sleep(2)
        try:
            shell(f"cmd package set-home-activity {entry}")
            shell(f"am force-stop {NAME}")
            before = len(pc.visits)
            shell("input keyevent HOME")
            until(lambda: len(pc.visits) > before, "the panel is not the home screen", 60)
            back()
            assert node(WORDS["menu_settings"])
            tap(WORDS["menu_home_off"])
            time.sleep(1)
            shell("input keyevent HOME")
            until(lambda: "PanelActivity" not in shell("dumpsys window | grep mCurrentFocus"),
                  "the way back is closed")  # fmt: skip
        finally:
            shell(f"cmd package set-home-activity {home}", check=False)


def test_libre_panel_itself_lets_the_app_in(fresh, isolated_home):
    """The app on the device and the app on the PC, nothing in between: a code from Settings'
    server, the panel, and out again. (Skipped where rust/ is not built.)"""
    from test_android_app import phones_at
    from test_app_browser import running_app
    from test_app_ux_phones import free_port

    port = free_port()
    isolated_home.mkdir(parents=True, exist_ok=True)
    text = 'theme = "lumen-v2"\nlanguage = "en"\n[device]\ndriver = "virtual"\n'
    text += f"[phones]\nport = {port}\n"
    (isolated_home / "config.toml").write_text(text, encoding="utf-8")
    with running_app() as (_, url):
        phones = phones_at(url)
        connect(port, phones(action="pair")["pairing"]["code"])

        def here():
            known = phones()["phones"]
            return known and known[0]["connected"] and known[0]

        phone = until(here, lambda: f"it is not there: {phones()} {nodes()}", 60)
        assert phone["name"] == shell("getprop ro.product.model").strip()
        if (PAGE / "panel.wasm.gz").is_file():
            small = lambda: screen().resize((160, 160)).getcolors(160 * 160)  # noqa: E731
            until(lambda: len(small()) > 600, "the panel is not drawn", 90)
        phones(action="remove", id=phone["id"])
        assert node(WORDS["unpaired"], "wrong", timeout=60)


def test_android_17_asks_for_the_home_network(device):
    """With an app made for Android 17 (build.py apk --target 37) on Android 17: the person is told
    why, and asked; without it nothing is reached."""
    told = shell(f"dumpsys package {NAME}")
    if device[0] < 37 or "targetSdk=37" not in told:
        pytest.skip("needs Android 17 and the app made for it")
    shell(f"am force-stop {NAME}; pm clear {NAME}")
    with Pc() as pc:
        connect(pc.port, pc.code)
        assert node(WORDS["local_why"])
        assert pc.asked == []
        tap(WORDS["go_on"])
        until(
            lambda: "GrantPermissions" in shell("dumpsys window | grep mCurrentFocus"), "not asked"
        )
        shell(f"pm grant {NAME} {LOCAL_NETWORK}")
        back()
        start()
        connect(pc.port, pc.code)
        until(lambda: pc.visits, "no visit")
