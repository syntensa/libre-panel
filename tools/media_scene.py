"""Scene clips for tools/readme_media.py: what the panel does beside the rest of the desk, drawn.

Some of what Libre Panel does happens on the desktop of the computer as much as on the panel: the
panel as a monitor of its own, which the desktop extends to. No recorder sees both, so a scene
clip draws the desk itself: a monitor, the panel in its device frame (tools/readme_images.py),
the desktop across the two, real pictures of the app and of the website in its windows, and a
mouse pointer that moves them, frame by frame on a clock of its own (the same clip on every run).

Each recipe is a :class:`SceneClip`. The pictures in its windows are taken once, in a browser
(Playwright, as the app clips; without it a scene is skipped, with a word about it).
"""

from __future__ import annotations

import contextlib
import io
import json
import shutil
import tempfile
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import media_app
import media_light
import readme_images as images
from media_encode import FrameSink, Recorded, Settings
from PIL import Image, ImageChops, ImageDraw, ImageFilter

FPS = 25
ROOT = Path(__file__).resolve().parent.parent


@dataclass(frozen=True)
class SceneClip:
    """One scene: what it shows, about how long, and the function that draws its frames."""

    about: str
    seconds: float
    # (its settings, where its frames go, the themes it shows) -> the number of the poster's frame
    draw: Callable[[Settings, FrameSink, tuple[str, ...]], int]
    themes: tuple[str, ...] = ("lumen",)  # (the app's scenes open it with one and show none)
    poster_wide: int | None = None  # its poster no wider than this

    @property
    def kind(self) -> str:
        return "scene"


def record(
    name: str,
    clip: SceneClip,
    settings: Settings,
    folder: Path,
    themes: tuple[str, ...] | None = None,
) -> Recorded:
    """Draw ``clip`` into ``folder`` (with ``themes`` instead of its own)."""
    sink = FrameSink(folder, FPS)
    poster = clip.draw(settings, sink, themes or clip.themes)
    return Recorded(sink.frames(), poster, clip.poster_wide)


# -- pictures for the windows ------------------------------------------------------------------


@contextlib.contextmanager
def browser() -> Iterator[Any]:
    """A headless Chromium (Playwright), or :class:`media_app.Unavailable`."""
    try:
        from playwright.sync_api import sync_playwright
    except ImportError as error:
        raise media_app.Unavailable(
            "Playwright is not installed (pip install playwright; playwright install chromium)"
        ) from error
    with sync_playwright() as playwright:
        try:
            chromium = playwright.chromium.launch()
        except Exception as error:  # the browser is not installed
            raise media_app.Unavailable(
                f"Chromium is not available: {str(error).splitlines()[0]}"
            ) from error
        try:
            yield chromium
        finally:
            chromium.close()


def website(chromium: Any, width: int, height: int, scale: float) -> tuple[Image.Image, int]:
    """The project's website (site/, put together as it is published), as long as it is, at
    ``width`` CSS pixels drawn ``scale`` times as large (its clips show their posters: a still
    of the page), and where the head of its features begins in that picture."""
    import check_pages

    with tempfile.TemporaryDirectory(prefix="readme-scene-site-") as scratch:
        site = Path(scratch) / "site"
        check_pages.build(ROOT, site)
        page = chromium.new_page(
            viewport={"width": width, "height": height}, device_scale_factor=scale, bypass_csp=True
        )
        page.goto((site / "index.html").as_uri())
        # (and what rises into place as it comes into view is there)
        still = "{transition:none!important;animation:none!important}"
        there = "{opacity:1!important;transform:none!important}"
        page.add_style_tag(content=f"*{still}.reveal{there}")
        page.wait_for_timeout(600)
        features = page.evaluate(
            "document.querySelector('#features .head').getBoundingClientRect().top + scrollY"
        )
        png = page.screenshot(full_page=True)
        page.close()
    return Image.open(io.BytesIO(png)).convert("RGB"), round(features * scale)


# What the Screen page of the app says on Windows while the panel shows its own monitor: the
# monitors, the Virtual Display Driver set up, the panel's monitor on show.
SCREEN_STATE = {
    "available": True,
    "platform": "windows",
    "monitors": [
        {"id": "\\\\.\\DISPLAY1", "name": "DISPLAY1", "x": 0, "y": 0, "width": 2560,
         "height": 1440, "primary": True, "virtual": False},
        {"id": "\\\\.\\DISPLAY2", "name": "Libre Panel", "x": 320, "y": 1440, "width": 1920,
         "height": 720, "primary": False, "virtual": True},
    ],
    "windows": None,
    "showing": {"source": {"kind": "virtual", "id": "", "name": "", "region": None,
                           "fit": "contain", "cursor": True},
                "panels": [1], "since": 0.0},
    "panels": [{"number": 1, "name": 'Turing 12.3"'}],
    "fits": ["contain", "cover", "stretch"],
    "size": [1920, 720],
    "extend": {"how": "vdd", "missing": None, "running": False, "error": None},
}  # fmt: skip


def screen_page(
    chromium: Any, size: tuple[int, int], scale: float, state: dict[str, Any] = SCREEN_STATE
) -> Image.Image:
    """The app's Screen page as it is on Windows with the panel's own monitor on show (or with
    another ``state``)."""
    theme, folder = media_app.theme_data("lumen")
    with media_app.running(theme, folder) as url:
        page = chromium.new_page(
            viewport={"width": size[0], "height": size[1]},
            device_scale_factor=scale,
            bypass_csp=True,
        )
        page.route(
            "**/api/mirror**",
            lambda route, request: route.fulfill(
                status=200, content_type="application/json", body=json.dumps(state)
            ),
        )
        page.goto(url)  # (the app takes its token from the address, then goes to the page)
        page.wait_for_selector(".view > *")
        page.goto(f"{url.split('#')[0]}#/screen")
        page.wait_for_selector("[data-mirror-showing]")
        page.add_style_tag(content="*{transition:none!important;animation:none!important}")
        page.wait_for_timeout(400)
        png = page.screenshot()
        page.close()
    return Image.open(io.BytesIO(png)).convert("RGB")


# -- drawing the desk ----------------------------------------------------------------------------

MONITOR = (2560, 1440)  # the desktop's main monitor, in its own pixels
PANEL = (1920, 720)  # the 12.3" panel: its own monitor, below the main one on the desktop
PANEL_AT = ((MONITOR[0] - PANEL[0]) // 2, MONITOR[1])  # where it is on the desktop
K = 0.45  # a pixel of the desktop, in pixels of the picture
TITLE = 44  # a window's title bar, in pixels of the desktop
WALL_TOP, WALL_BOTTOM = (20, 34, 56), (8, 12, 22)


def ease(x: float) -> float:
    x = min(1.0, max(0.0, x))
    return x * x * (3 - 2 * x)


def lerp(a: float, b: float, x: float) -> float:
    return a + (b - a) * x


@dataclass(frozen=True)
class Box:
    x: float
    y: float
    w: float
    h: float

    def towards(self, other: Box, x: float) -> Box:
        return Box(*(lerp(a, b, x) for a, b in zip(self.astuple(), other.astuple(), strict=True)))

    def astuple(self) -> tuple[float, float, float, float]:
        return (self.x, self.y, self.w, self.h)


class Desk:
    """The picture: a monitor on its stand, the panel in front of it, the desktop on both."""

    def __init__(self) -> None:
        self.screen_m = (round(MONITOR[0] * K), round(MONITOR[1] * K))
        self.screen_p = (round(PANEL[0] * K), round(PANEL[1] * K))
        border = 14
        self.panel_frame = images.device(Image.new("RGB", self.screen_p), border)
        margin = images.shadow_margin(border)
        bezel = 16
        self.width = self.screen_m[0] + 2 * bezel + 2 * 90
        self.mx = (self.width - self.screen_m[0]) // 2  # the monitor's screen, in the picture
        self.my = 50
        self.px = (self.width - self.screen_p[0]) // 2
        self.py = self.my + self.screen_m[1] + bezel + 90
        self.height = self.py + self.screen_p[1] + 90
        self.panel_offset = (self.px - border - margin, self.py - border - margin)
        self.base = self._base(bezel)

    def _base(self, bezel: int) -> Image.Image:
        """The room, the monitor (its stand behind the panel) and the panel's frame."""
        img = images.background(self.width, self.height, glow=(0.5, 1.05)).convert("RGBA")
        d = ImageDraw.Draw(img)
        cx = self.width / 2
        top = self.my + self.screen_m[1] + bezel
        d.rounded_rectangle([cx - 46, top - 4, cx + 46, self.height - 58], 10, fill=(22, 28, 36))
        d.rounded_rectangle([cx - 230, self.height - 66, cx + 230, self.height - 44], 11,
                            fill=(26, 33, 42))  # fmt: skip
        shadow = Image.new("L", img.size, 0)
        ImageDraw.Draw(shadow).rounded_rectangle(
            [self.mx - bezel, self.my - bezel + 16, self.mx + self.screen_m[0] + bezel,
             self.my + self.screen_m[1] + bezel + 16], 20, fill=190)  # fmt: skip
        img.paste((0, 0, 0, 255), (0, 0), shadow.filter(ImageFilter.GaussianBlur(26)))
        d.rounded_rectangle(
            [self.mx - bezel, self.my - bezel, self.mx + self.screen_m[0] + bezel,
             self.my + self.screen_m[1] + bezel], 18, fill=(52, 64, 80))  # fmt: skip
        d.rounded_rectangle(
            [self.mx - bezel + 2, self.my - bezel + 2, self.mx + self.screen_m[0] + bezel - 2,
             self.my + self.screen_m[1] + bezel - 2], 16, fill=(11, 14, 19))  # fmt: skip
        img.alpha_composite(self.panel_frame, self.panel_offset)
        return img

    def to_picture(self, x: float, y: float) -> tuple[float, float]:
        """A point of the desktop, in the picture (on the monitor, or on the panel below it)."""
        if y < MONITOR[1]:
            return self.mx + x * K, self.my + y * K
        return self.px + (x - PANEL_AT[0]) * K, self.py + (y - PANEL_AT[1]) * K


def wallpaper(size: tuple[int, int], hue: tuple[int, int, int]) -> Image.Image:
    """A desktop's background: dark, with a glow of ``hue`` low in it."""
    w, h = size
    img = Image.new("RGB", size)
    d = ImageDraw.Draw(img)
    for y in range(h):
        f = y / max(1, h - 1)
        d.line([(0, y), (w, y)], fill=tuple(round(lerp(a, b, f)) for a, b in
                                            zip(WALL_TOP, WALL_BOTTOM, strict=True)))  # fmt: skip
    glow = Image.new("L", size, 0)
    ImageDraw.Draw(glow).ellipse([w * 0.1, h * 0.45, w * 0.9, h * 1.45], fill=120)
    glow = glow.filter(ImageFilter.GaussianBlur(min(w, h) * 0.25))
    return Image.composite(Image.new("RGB", size, hue), img, glow)


def window(
    content: Image.Image, size: tuple[float, float], title: str, address: str = "",
    high: int = TITLE,
) -> Image.Image:  # fmt: skip
    """A window of the desktop ``size`` pixels large (the title bar, ``high``, in them) with
    ``content`` filling the rest: a neutral title bar with its name, an address where it is a
    browser, and the three buttons on the right."""
    w, h = (round(v) for v in size)
    u = high / TITLE
    img = Image.new("RGB", (w, h), (16, 21, 28))
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, w, high], fill=(24, 30, 39))
    font = images.font("Barlow-Medium", round(19 * u))
    d.text((22 * u, high / 2), title, font=font, fill=(214, 224, 236), anchor="lm")
    if address:
        left = 22 * u + d.textlength(title, font=font) + 36 * u
        pill = [left, 8 * u, min(left + 560 * u, w - 200 * u), high - 8 * u]
        if pill[2] > pill[0] + 80 * u:
            d.rounded_rectangle(pill, 14 * u, fill=(13, 17, 23), outline=(44, 54, 68))
            small = images.font("Barlow-Regular", round(17 * u))
            d.text((pill[0] + 16 * u, high / 2), address, font=small, fill=(150, 166, 186),
                   anchor="lm")  # fmt: skip
    for n, mark in enumerate(("close", "max", "min")):
        cx, cy = w - 30 * u - n * 46 * u, high / 2
        colour = (170, 182, 198)
        if mark == "close":
            d.line([(cx - 7 * u, cy - 7 * u), (cx + 7 * u, cy + 7 * u)], fill=colour, width=2)
            d.line([(cx - 7 * u, cy + 7 * u), (cx + 7 * u, cy - 7 * u)], fill=colour, width=2)
        elif mark == "max":
            d.rectangle([cx - 7 * u, cy - 7 * u, cx + 7 * u, cy + 7 * u], outline=colour, width=2)
        else:
            d.line([(cx - 7 * u, cy), (cx + 7 * u, cy)], fill=colour, width=2)
    body = content.resize((w, max(1, h - high)), Image.LANCZOS)
    img.paste(body, (0, high))
    d.rectangle([0, 0, w - 1, h - 1], outline=(52, 64, 80))
    return img


CURSOR = [(0, 0), (0, 19), (4.3, 15), (7.2, 21.6), (10, 20.4), (7.1, 13.9), (13, 13.6)]


def pointer(scale: float = 1.7) -> Image.Image:
    """The mouse pointer: a white arrow with a dark edge, drawn large and made small."""
    big = 4
    size = (round(18 * scale * big), round(26 * scale * big))
    img = Image.new("RGBA", size, (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    points = [((x + 1.5) * scale * big, (y + 1.5) * scale * big) for x, y in CURSOR]
    d.polygon(points, fill=(255, 255, 255, 255), outline=(10, 17, 25, 255), width=round(1.5 * big))
    small = img.resize((size[0] // big, size[1] // big), Image.LANCZOS)
    shadow = Image.new("RGBA", small.size, (0, 0, 0, 0))
    shadow.paste((0, 0, 0, 120), (0, 0), small.split()[3])
    out = Image.new("RGBA", (small.width + 4, small.height + 4), (0, 0, 0, 0))
    out.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(1.5)), (2, 3))
    out.alpha_composite(small, (0, 0))
    return out


# -- the panel as a monitor of its own -----------------------------------------------------------

# The browser window: where it is on the main monitor, and the moments of the scene (seconds)
BROWSER = Box(1010, 360, 1440, 860)
APP = Box(90, 120, 1400, 880)
ON_PANEL = Box(PANEL_AT[0], PANEL_AT[1], PANEL[0], PANEL[1])
REST = (1880.0, 1260.0)  # where the pointer rests, on the monitor


SCENE_S = 9.0
GRAB = 520  # where the pointer holds a window's title bar, from its left edge


def _along(a: tuple[float, float], b: tuple[float, float], x: float) -> tuple[float, float]:
    e = ease(x)
    return (lerp(a[0], b[0], e), lerp(a[1], b[1], e))


def moment(t: float, scroll_to: float) -> tuple[Box, float, tuple[float, float], bool]:
    """Where the browser window is at ``t`` (a box of the desktop), how far its page is
    scrolled, where the pointer is and whether its button is down. The scene: the pointer takes
    the window by its title bar (0.6 s) and drags it down onto the panel (1.35 s), lets go, and
    the window is made as large as the panel (2.6 s); its page scrolls to the features (3.1 s)
    while the pointer goes back; then the pointer drags it back (6.5 s), where it began."""
    grab = (BROWSER.x + GRAB, BROWSER.y + TITLE / 2)
    dropped = Box(ON_PANEL.x + (ON_PANEL.w - BROWSER.w) / 2, ON_PANEL.y + 110, BROWSER.w,
                  BROWSER.h)  # fmt: skip
    held = (dropped.x + GRAB, dropped.y + TITLE / 2)
    top = (ON_PANEL.x + 900, ON_PANEL.y + TITLE / 2)
    restored = Box(top[0] - GRAB, top[1] - TITLE / 2, BROWSER.w, BROWSER.h)
    if t < 0.6:
        return BROWSER, 0.0, REST, False
    if t < 1.2:
        return BROWSER, 0.0, _along(REST, grab, (t - 0.6) / 0.6), False
    if t < 2.55:
        box = BROWSER.towards(dropped, ease((t - 1.35) / 1.2))
        return box, 0.0, (box.x + GRAB, box.y + TITLE / 2), True
    if t < 6.5:
        box = dropped.towards(ON_PANEL, ease((t - 2.6) / 0.35))
        scroll = scroll_to * ease((t - 3.1) / 1.3)
        if t < 2.9:
            cursor = held
        elif t < 3.9:
            cursor = _along(held, REST, (t - 2.9) / 1.0)
        elif t < 5.8:
            cursor = REST
        else:
            cursor = _along(REST, top, (t - 5.8) / 0.7)
        return box, scroll, cursor, False
    if t < 7.85:
        box = ON_PANEL if t < 6.65 else restored.towards(BROWSER, ease((t - 6.65) / 1.2))
        scroll = scroll_to * (1 - ease((t - 6.65) / 0.7))
        cursor = top if t < 6.65 else (box.x + GRAB, box.y + TITLE / 2)
        return box, scroll, cursor, True
    return BROWSER, 0.0, _along(grab, REST, (t - 7.85) / 0.8), False


def screen_monitor(settings: Settings, sink: FrameSink, themes: tuple[str, ...]) -> int:
    """A window of the desktop dragged onto the panel, which is a monitor of its own below the
    main one: it is there at once, as on any monitor, is made as large as the panel, and goes
    back again."""
    scale = max(0.5, settings.scale)
    with browser() as chromium:
        # the page at 150 %, as large as on a laptop: it fills the panel's width
        site, features = website(chromium, PANEL[0] * 2 // 3, (PANEL[1] - TITLE) * 2 // 3, 1.5)
        app = screen_page(chromium, (1120, 700), 1.5)
    desk = Desk()
    wall_m = wallpaper(desk.screen_m, (40, 120, 160))
    wall_p = wallpaper(desk.screen_p, (70, 60, 170))
    arrow = pointer()
    browser_title, address = "Libre Panel", "syntensa.github.io/libre-panel"
    app_window = window(app, (APP.w * K, APP.h * K), "Libre Panel")
    # (the head of the features a little below the window's top, their first tiles under it)
    scroll_to = min(max(0, site.height - (PANEL[1] - TITLE)), max(0, features - 60))
    glass = Image.new("L", desk.screen_p, 0)  # (the panel's screen has round corners)
    ImageDraw.Draw(glass).rounded_rectangle([0, 0, desk.screen_p[0] - 1, desk.screen_p[1] - 1],
                                            4, fill=255)  # fmt: skip
    total = round(SCENE_S * FPS)
    poster = round(4.6 * FPS)
    for n in range(total):
        box, scroll, cursor, pressed = moment(n / FPS, scroll_to)
        frame = desk.base.copy()
        on_m, on_p = wall_m.copy(), wall_p.copy()
        # the app on the main monitor, behind the browser
        on_m.paste(app_window, (round(APP.x * K), round(APP.y * K)))
        page = site.crop((0, round(scroll), site.width, round(scroll) + PANEL[1] - TITLE))
        drawn = window(page, (box.w * K, box.h * K), browser_title, address)
        for screen, origin, room in ((on_m, (0, 0), MONITOR), (on_p, PANEL_AT, PANEL)):
            x0, y0 = (box.x - origin[0]) * K, (box.y - origin[1]) * K
            if x0 + drawn.width <= 0 or y0 + drawn.height <= 0:
                continue
            if x0 >= room[0] * K or y0 >= room[1] * K:
                continue
            shadow = Image.new("L", screen.size, 0)
            ImageDraw.Draw(shadow).rectangle([x0 + 4, y0 + 10, x0 + drawn.width + 4,
                                              y0 + drawn.height + 10], fill=150)  # fmt: skip
            screen.paste((0, 0, 0), (0, 0), shadow.filter(ImageFilter.GaussianBlur(14)))
            screen.paste(drawn, (round(x0), round(y0)))
        frame.paste(on_m, (desk.mx, desk.my))
        frame.paste(on_p, (desk.px, desk.py), glass)
        cx, cy = desk.to_picture(*cursor)
        if pressed:
            ring = Image.new("RGBA", (40, 40), (0, 0, 0, 0))
            ImageDraw.Draw(ring).ellipse([4, 4, 35, 35], outline=(19, 229, 215, 255), width=3,
                                         fill=(19, 229, 215, 60))  # fmt: skip
            frame.alpha_composite(ring, (round(cx - 20), round(cy - 20)))
        frame.alpha_composite(arrow, (round(cx), round(cy)))
        picture = frame.convert("RGB")
        if scale != 1.0:
            picture = picture.resize(
                (round(picture.width * scale), round(picture.height * scale)), Image.LANCZOS
            )
        sink.add(picture)
    return poster


# -- the top of the README: the panel, a tablet and a phone under one light ----------------------

HERO_POSTER = 1440  # its still's width: more than a page shows of it, and half the bytes
HERO_S = 6.0  # (long enough for a burst of work to come and go; what the GIF weighs)


def hero(language: str) -> Callable[[Settings, FrameSink, tuple[str, ...]], int]:
    """The name, the headline in ``language`` and the three devices, each in video mode on the
    same readings, one light across them (tools/media_light.py): what moves is on their screens."""

    def draw(settings: Settings, sink: FrameSink, themes: tuple[str, ...]) -> int:
        devices = media_light.hero_devices(themes)
        folder = Path(tempfile.mkdtemp(prefix="readme-scene-devices-"))
        try:
            shown = media_light.screens(devices, HERO_S, folder, language)
            base = media_light.wall(media_light.WIDE, devices)
            bezels = [media_light.Frame(device) for device in devices]
            for bezel in bezels:
                bezel.onto(base)
            media_light.hero_words(language)(base)
            size = tuple(round(side * settings.scale) for side in base.size)
            for number in range(min(each.count for each in shown)):
                picture = base.copy()
                for bezel, frames in zip(bezels, shown, strict=True):
                    bezel.show(picture, frames.image(number))
                if size != picture.size:
                    picture = picture.resize(size, Image.Resampling.LANCZOS)
                sink.add(picture)
            return min(sink.count - 1, round(media_light.AT_ITS_HEIGHT * FPS))
        finally:
            shutil.rmtree(folder, ignore_errors=True)

    return draw


# -- a phone as a panel, step by step ------------------------------------------------------------

STEPS = (2000, 1000)
# What the app's server says of a code that is open (GET /api/phones), as it said it once on a
# computer it was told is 192.168.0.10 (LP_TEST_ADAPTERS): its QR code, its address, its letters.
# The code was good for ten minutes, on that computer alone.
PAIRING = Path(__file__).resolve().parent / "readme_pairing.json"
CARD_WIDE = 484  # the card in Settings, in pixels of the page: as in a narrow window


def pairing_card(chromium: Any, language: str) -> Image.Image:
    """Settings → Panel → Phone or tablet as a panel with its code open, down to the code's last
    line."""
    theme, folder = media_app.theme_data("lumen")
    said = PAIRING.read_text(encoding="utf-8")
    with media_app.running(theme, folder, language) as url:
        page = chromium.new_page(
            viewport={"width": 800, "height": 1400}, device_scale_factor=3, bypass_csp=True
        )
        page.route("**/api/phones", lambda route: route.fulfill(
            status=200, content_type="application/json", body=said))  # fmt: skip
        page.goto(images.with_token(url, "#/settings/panel"))
        page.wait_for_selector("[data-pairing]")
        page.add_style_tag(content="*{transition:none!important;animation:none!important}"
                                   f"#phones{{width:{CARD_WIDE}px;border-radius:0}}")  # fmt: skip
        page.wait_for_timeout(500)
        card = page.locator("#phones").bounding_box()
        code = page.locator("[data-pairing]").bounding_box()
        assert card and code
        png = page.screenshot(clip={
            "x": card["x"] + 1, "y": card["y"] + 1, "width": card["width"] - 2,
            "height": code["y"] + code["height"] - card["y"] - 2,
        })  # fmt: skip
        page.close()
    return Image.open(io.BytesIO(png)).convert("RGB")


def phone_page(chromium: Any, language: str, size: tuple[int, int]) -> Image.Image:
    """The page a phone opens with the code (data/phone), before its *Start now* is tapped:
    ``size`` pixels of the page, each drawn as three."""
    kinds = {".html": "text/html", ".js": "text/javascript", ".css": "text/css",
             ".json": "application/json", ".png": "image/png", ".ttf": "font/ttf",
             ".mp4": "video/mp4", ".webm": "video/webm"}  # fmt: skip
    pairing = json.loads(PAIRING.read_text(encoding="utf-8"))["pairing"]
    address = pairing["ways"][0]["url"]
    words = images.words(language)

    def answer(route: Any) -> None:
        name = route.request.url.split("#")[0].removeprefix(address).removeprefix("phone/")
        if name == "words.json":
            route.fulfill(status=200, content_type="application/json",
                          body=json.dumps({"language": language, "words": words}))  # fmt: skip
            return
        path = ROOT / "data" / "phone" / (name or "index.html")
        if name == "icon.png":
            path = ROOT / "data" / "assets" / "libre-panel.png"
        elif name.endswith(".ttf"):
            path = ROOT / "data" / "fonts" / name
        if path.is_file():
            route.fulfill(status=200, content_type=kinds[path.suffix], body=path.read_bytes())
        else:
            route.fulfill(status=404, body="")

    context = chromium.new_context(
        viewport={"width": size[0], "height": size[1]}, device_scale_factor=3, is_mobile=True,
        has_touch=True,
    )  # fmt: skip
    page = context.new_page()
    page.route("**/*", answer)
    page.goto(f"{address}#{pairing['code'].replace('-', '')}")
    page.wait_for_selector("#start:visible")
    page.add_style_tag(content="*{transition:none!important;animation:none!important}")
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(400)
    png = page.screenshot()
    context.close()
    return Image.open(io.BytesIO(png)).convert("RGB")


def phone_steps(language: str) -> Image.Image:
    """A phone becomes a panel, in three steps: the code in the app's settings, the page it opens
    on the phone, and the phone as a panel. Over them a line of light with a point for each."""
    high = 800
    phone = (680, 1508)
    wide = round(high * phone[0] / phone[1])
    border, top = 14, 140
    with browser() as chromium:
        card = pairing_card(chromium, language)
        opened = phone_page(chromium, language, (390, round(390 * phone[1] / phone[0])))
    title = 46
    card_w = round((high + 2 * border - title) * card.width / card.height)
    outer = wide + 2 * border
    gap = (STEPS[0] - 2 * 96 - card_w - 2 * outer) // 2
    second = 96 + card_w + gap + border
    places = (second, second + outer + gap)
    devices = tuple(
        media_light.Device("terra", "phone", phone, (x, top + border, wide, high), border, 48)
        for x in places
    )
    lit = media_light.light(STEPS, (0.0, 0.0, 300.0, 150.0), (20.0, 15.0, 260.0, 120.0),
                            media_light.LIT_AT)  # fmt: skip
    picture = images.background(*STEPS, glow=None)
    picture = ImageChops.add(picture, media_light.dimmed(lit, 0.75))

    # the steps on their line
    middles = [96 + card_w / 2, *(x + wide / 2 for x in places)]
    picture = media_light.stepped(picture, middles, 72.0)
    # the app's window on the PC
    size = (card_w, high + 2 * border)
    shadow = Image.new("L", STEPS, 0)
    ImageDraw.Draw(shadow).rounded_rectangle(
        [96, top + 14, 96 + size[0], top + 14 + size[1]], 18, fill=200)  # fmt: skip
    picture.paste((0, 0, 0), (0, 0), shadow.filter(ImageFilter.GaussianBlur(22)))
    picture.paste(window(card, size, "Libre Panel", high=title), (96, top),
                  media_light.rounded(size, (0, 0, *size), 16))  # fmt: skip
    # the phone, twice
    mm = media_light.millimetres(devices)
    shown = images.on_panel("terra", devices[0].named(mm), phone, False, language)
    for device, screen in zip(devices, (opened, shown), strict=True):
        frame = media_light.Frame(device)
        frame.onto(picture)
        frame.show(picture, screen)
    return picture


# -- the app for Android --------------------------------------------------------------------------

# How it starts, on a phone of 1080 x 2400 (tests/test_android_device.py's pictures `start-...`,
# without Android's own bars, at half the size).
ANDROID_START = {
    language: Path(__file__).resolve().parent / f"readme_android_{language}.png"
    for language in ("en", "de")
}


def android_app(language: str) -> Image.Image:
    """The app for Android: how it starts on a phone, and a tablet it has made a panel."""
    w, h = 2000, 900
    start = Image.open(ANDROID_START[language]).convert("RGB")
    high, border = 740, 14
    wide = round(high * start.width / start.height)
    tablet, across = (1280, 800), 1184
    gap = 96
    left = (w - wide - gap - across - 4 * border) // 2 + border
    phone_box = (left, (h - high) // 2, wide, high)
    panel_box = (left + wide + 2 * border + gap, (h - high) // 2, across, high)
    devices = (
        media_light.Device("terra", "phone", start.size, phone_box, border, 48),
        media_light.Device("lumen-v2", "phone", tablet, panel_box, border, 34),
    )
    lit = media_light.light((w, h), (0.0, 0.0, 300.0, 135.0), (20.0, 15.0, 260.0, 105.0),
                            media_light.LIT_AT)  # fmt: skip
    picture = images.background(w, h, glow=None)
    picture = ImageChops.add(picture, media_light.dimmed(lit, 0.75))
    mm = media_light.millimetres(devices)
    shown = images.on_panel("lumen-v2", devices[1].named(mm), tablet, False, language)
    for device, screen in zip(devices, (start, shown), strict=True):
        frame = media_light.Frame(device)
        frame.onto(picture)
        frame.show(picture, screen)
    return picture


# -- a tablet as a wireless monitor --------------------------------------------------------------

# The Screen page on Linux while a tablet is a monitor of its own, right of the main one.
TABLET_STATE = {
    "available": True, "platform": "x11",
    "monitors": [
        {"id": "DP-1", "name": "DP-1", "x": 0, "y": 0, "width": 2560, "height": 1440,
         "primary": True, "virtual": False},
        {"id": "LIBRE-1", "name": "Libre Panel", "x": 2560, "y": 640, "width": 1280,
         "height": 800, "primary": False, "virtual": True},
    ],
    "windows": None,
    "showing": {"source": {"kind": "virtual", "id": "", "name": "", "region": None,
                           "fit": "contain", "cursor": True}, "panels": [1], "since": 0.0},
    "panels": [{"number": 1, "name": "Tablet", "phone": True}],
    "fits": ["contain", "cover", "stretch"], "size": [1280, 800],
    "extend": {"how": "xrandr", "ready": True, "missing": ""},
}  # fmt: skip


def wireless_monitor() -> Image.Image:
    """The desktop on a monitor and on a tablet right of it: the app's Screen page, and a window
    half on the one and half on the other."""
    w, h, k = 2000, 900, 0.46
    main, side = (2560, 1440), (1280, 800)
    side_at = (main[0], 600)
    on_main = (round(main[0] * k), round(main[1] * k))
    on_side = (round(side[0] * k), round(side[1] * k))
    bezel, border = 14, 16
    left, top = 62 + bezel, 60 + bezel
    beside = left + on_main[0] + bezel + 56 + border
    with browser() as chromium:
        site, _ = website(chromium, 1000, 700, 1.5)
        app = screen_page(chromium, (1000, 711), 1.5, TABLET_STATE)
    screen = (beside, top + round(side_at[1] * k), *on_side)
    tablet = media_light.Device("", "phone", side, screen, border, 34)
    own = (0.0, 0.0, w * 0.15, h * 0.15)
    lit = media_light.light((w, h), own, (20.0, 10.0, 260.0, 110.0), media_light.LIT_AT)
    picture = ImageChops.add(images.background(w, h, glow=None), media_light.dimmed(lit, 0.75))
    d = ImageDraw.Draw(picture)
    # the monitor on its stand
    middle, foot = left + on_main[0] / 2, top + on_main[1] + bezel
    d.rounded_rectangle([middle - 44, foot - 4, middle + 44, h - 62], 8, fill=(22, 28, 36))
    d.rounded_rectangle([middle - 210, h - 72, middle + 210, h - 52], 10, fill=(28, 36, 46))
    box = [left - bezel, top - bezel, left + on_main[0] + bezel, foot]
    shadow = Image.new("L", (w, h), 0)
    ImageDraw.Draw(shadow).rounded_rectangle([box[0], box[1] + 14, box[2], box[3] + 14], 20,
                                             fill=190)  # fmt: skip
    picture.paste((0, 0, 0), (0, 0), shadow.filter(ImageFilter.GaussianBlur(24)))
    picture.paste((62, 76, 94), (0, 0), media_light.rounded((w, h), tuple(box), 18))
    inner = (box[0] + 2, box[1] + 2, box[2] - 2, box[3] - 2)
    picture.paste((10, 13, 18), (0, 0), media_light.rounded((w, h), inner, 16))
    # the desktop, one light over both of its monitors, and its windows
    desktop = wallpaper((round((main[0] + side[0]) * k) + 2, on_main[1]), (64, 108, 190))
    bar = 28
    page = site.crop((0, 0, site.width, round(site.width * (660 * k - bar) / (1480 * k))))
    windows = [
        (window(app, (1330 * k, 946 * k + bar), "Libre Panel", high=bar), (150 * k, 190 * k)),
        (window(page, (1480 * k, 660 * k), "Libre Panel", "syntensa.github.io/libre-panel",
                bar), ((side_at[0] - 560) * k, (side_at[1] + 70) * k)),
    ]  # fmt: skip
    for drawn, (x, y) in windows:
        shadow = Image.new("L", desktop.size, 0)
        ImageDraw.Draw(shadow).rectangle([x + 3, y + 9, x + drawn.width + 3, y + drawn.height + 9],
                                         fill=150)  # fmt: skip
        desktop.paste((0, 0, 0), (0, 0), shadow.filter(ImageFilter.GaussianBlur(14)))
        desktop.paste(drawn, (round(x), round(y)))
    picture.paste(desktop.crop((0, 0, *on_main)), (left, top))
    frame = media_light.Frame(tablet)
    frame.onto(picture)
    at = (on_main[0], round(side_at[1] * k))
    frame.show(picture, desktop.crop((*at, at[0] + on_side[0], at[1] + on_side[1])))
    return picture


CLIPS: dict[str, SceneClip] = {
    "hero": SceneClip(
        "the top of the README: the panel, a tablet and a phone under one light",
        HERO_S, hero("en"), media_light.THEMES, HERO_POSTER,
    ),
    "hero-de": SceneClip(
        "the top of the German README: the same with its words in German",
        HERO_S, hero("de"), media_light.THEMES, HERO_POSTER,
    ),
    "screen-monitor": SceneClip(
        "the panel as a monitor of its own: a window dragged onto it, made as large, and back",
        SCENE_S, screen_monitor,
    ),
}  # fmt: skip
