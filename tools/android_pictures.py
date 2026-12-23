"""The pictures Google Play and F-Droid show of the app for Android (docs/ANDROID.md):

    python tools/android_pictures.py             # into android/fastlane/metadata/android

The screens are the app's own demonstration (android/assets/demo) at the sizes the store takes,
in Chromium: the same page, the same program and the same themes as on a phone. The icon is the
mark on its ground, square, as the store cuts its corners itself; the wide picture on top of the
store's page is the mark, the name and two of the screens. Needs Playwright with its Chromium and
the program that knows a phone's screen (data/phone/panel.wasm.gz).
"""

from __future__ import annotations

import base64
import importlib.util
import sys
import tempfile
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STORE = ROOT / "android" / "fastlane" / "metadata" / "android"
LANGUAGES = {"en-US": "en", "de-DE": "de"}
LINE = {
    "en": "Your phone as your PC's panel",
    "de": "Dein Handy als Panel deines PCs",
}
# (folder, CSS size, pixels to one of them, which of the demonstration's themes)
SCREENS = [
    ("phoneScreenshots", (640, 360), 3, ["lumen-v2", "arena-v2"]),
    ("phoneScreenshots", (360, 640), 3, ["nimbus", "encore-v2"]),
    ("tenInchScreenshots", (1280, 800), 1.5, ["lumen-v2", "almanac"]),
]


def build():
    spec = importlib.util.spec_from_file_location("android_build", ROOT / "android" / "build.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def served(folder: Path) -> str:
    """The app's own files at an address of this computer."""

    class Handler(SimpleHTTPRequestHandler):
        def __init__(self, *args):
            super().__init__(*args, directory=str(folder))

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}"


def mark() -> str:
    """The mark as the website has it (`#i-logo`, rust/render/src/branding.rs), as an SVG's
    insides for a box of 24."""
    page = (ROOT / "site" / "index.html").read_text(encoding="utf-8")
    start = page.index('<symbol id="i-logo"')
    return page[page.index(">", start) + 1 : page.index("</symbol>", start)]


def screens(browser, address: str) -> None:
    for place, language in LANGUAGES.items():
        number = {}
        for folder, (width, height), ratio, themes in SCREENS:
            context = browser.new_context(
                viewport={"width": width, "height": height},
                device_scale_factor=ratio,
                is_mobile=True,
                has_touch=True,
            )
            page = context.new_page()
            page.goto(f"{address}/demo/index.html?language={language}")
            for theme in themes:
                on = "document.body.dataset.theme"
                page.wait_for_function(on, timeout=60000)
                while not page.evaluate(on).startswith(theme):
                    before = page.evaluate(on)
                    page.touchscreen.tap(width / 2, height / 2)
                    page.wait_for_function(f"{on} !== {before!r}", timeout=60000)
                page.wait_for_timeout(5000)  # (the needles there, the theme's name gone again)
                number[folder] = number.get(folder, 0) + 1
                to = STORE / place / "images" / folder / f"{number[folder]}.jpg"
                to.parent.mkdir(parents=True, exist_ok=True)
                page.screenshot(path=str(to), type="jpeg", quality=90)
                print(to.relative_to(ROOT))
            context.close()


def drawn(browser, to: Path, size: tuple[int, int], html: str) -> None:
    page = browser.new_page(viewport={"width": size[0], "height": size[1]})
    page.set_content(html)
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(300)
    page.screenshot(path=str(to))
    page.close()
    print(to.relative_to(ROOT))


def with_alpha(path: Path) -> None:
    """The icon as the store asks for it: 32 bits a pixel, though it is solid."""
    from PIL import Image

    Image.open(path).convert("RGBA").save(path, optimize=True)


def data_url(path: Path, kind: str) -> str:
    return f"data:{kind};base64,{base64.b64encode(path.read_bytes()).decode()}"


def icon_and_top(browser) -> None:
    ground = "linear-gradient(#18212d, #070a0f)"
    font = data_url(ROOT / "data" / "fonts" / "Barlow-SemiBold.ttf", "font/ttf")
    for place, language in LANGUAGES.items():
        images = STORE / place / "images"
        drawn(browser, images / "icon.png", (512, 512), f"""
            <body style="margin:0;background:{ground};height:512px;display:grid;place-items:center">
            <svg width="352" height="352" viewBox="0 0 24 24">{mark()}</svg>""")  # fmt: skip
        with_alpha(images / "icon.png")
        lying = data_url(images / "phoneScreenshots" / "1.jpg", "image/jpeg")
        upright = data_url(images / "phoneScreenshots" / "3.jpg", "image/jpeg")
        phone = "position:absolute;border:7px solid #26323f;border-radius:22px;background:#000;"
        phone += "box-shadow:0 24px 60px #000a"
        drawn(browser, images / "featureGraphic.png", (1024, 500), f"""
            <style>@font-face {{ font-family: Barlow; src: url({font}) }}</style>
            <body style="margin:0;background:{ground};height:500px;overflow:hidden;color:#edf2f7;
              font-family:Barlow;position:relative">
            <svg style="position:absolute;left:56px;top:92px" width="92" height="92"
              viewBox="0 0 24 24">{mark()}</svg>
            <div style="position:absolute;left:56px;top:206px;font-size:54px">Libre Panel</div>
            <div style="position:absolute;left:58px;top:284px;width:290px;font-size:27px;
              line-height:1.3;color:#93a1b2">{LINE[language]}</div>
            <img src="{lying}" style="{phone};left:392px;top:126px;width:440px">
            <img src="{upright}" style="{phone};left:800px;top:70px;width:176px">""")  # fmt: skip


def main() -> int:
    from playwright.sync_api import sync_playwright

    with tempfile.TemporaryDirectory() as folder, sync_playwright() as p:
        own = Path(folder) / "assets"
        build().assets(own)
        browser = p.chromium.launch()
        screens(browser, served(own))
        icon_and_top(browser)
        browser.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
