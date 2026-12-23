"""An experiment, for the branch android-try alone: "Open in the app" on the page in Chrome."""

import time

import pytest
from phone_pc import Pc
from test_android_device import (  # noqa: F401
    APK,
    NAME,
    VIEW,
    adb,
    comes,
    device,
    fresh,
    host,
    new_enough,
    node,
    picture,
    shell,
    until,
)
import xml.etree.ElementTree as ET
import re


def seen():
    shell("uiautomator dump /sdcard/ui.xml", check=False)
    text = shell("cat /sdcard/ui.xml; rm -f /sdcard/ui.xml", check=False)
    try:
        root = ET.fromstring(text[text.index("<?xml") :].encode())
    except (ValueError, ET.ParseError):
        return []
    found = []
    for each in root.iter("node"):
        x0, y0, x1, y1 = map(int, re.findall(r"-?\d+", each.get("bounds")))
        found.append((each.get("text") or each.get("content-desc"), each.get("resource-id"),
                      (x0 + x1) // 2, (y0 + y1) // 2))
    return found


def chrome(url):
    shell("am force-stop com.android.chrome; pm clear com.android.chrome")
    shell("echo 'chrome --disable-fre --no-default-browser-check --no-first-run' "
          "> /data/local/tmp/chrome-command-line")
    shell("am set-debug-app --persistent com.android.chrome")
    shell("pm grant com.android.chrome android.permission.POST_NOTIFICATIONS", check=False)
    print(shell(f"am start -W -a {VIEW} -d '{url}' com.android.chrome"))


def press(text):
    def there():
        return next((each for each in seen() if (each[0] or "").strip() == text), None)
    found = until(there, lambda: f"no {text} in {[e for e in seen() if e[0]]}", 60)
    shell(f"input tap {found[2]} {found[3]}")


@pytest.mark.parametrize("n", range(5))
def test_with_the_app(fresh, n):  # noqa: F811
    print(shell("dumpsys package com.android.chrome | grep versionName"))
    with Pc() as pc:
        chrome(f"http://{host(pc.port)}/#{pc.code}")
        began = time.monotonic()
        press("Open in the app")
        print("found after", round(time.monotonic() - began, 1))
        assert node(name="address", timeout=20)[0] == host(pc.port)
        print("code", node(name="code")[0], pc.code)
        picture(f"chrome-app-{n}")


def test_without_the_app(new_enough):  # noqa: F811
    adb("uninstall", NAME)
    try:
        with Pc() as pc:
            chrome(f"http://{host(pc.port)}/#{pc.code}")
            press("Open in the app")
            time.sleep(8)
            picture("chrome-no-app")
            bar = comes(lambda: [e for e in seen() if "url_bar" in (e[1] or "")], 20)
            print("where:", bar)
            assert "syntensa.github.io/libre-panel" in bar[0][0]
    finally:
        adb("install", "-r", APK)
