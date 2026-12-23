"""Several devices in one picture, under one light: the panel, a tablet and a phone.

The top of the README, its picture for a phone, the repository's social preview and the pictures of
1.0 show Libre Panel on more than one device at once. What each of them shows is Libre Panel's own
main loop (``libre-panel clip``, tools/media_panel.py), as it lays its theme out for that device,
on the same readings and the same clock. And each stands where it is in the picture: Libre Panel is
told so in millimetres, as Settings tells it of panels on a desk, so that the soft light of the v2
themes goes from one device on to the next. The wall behind them is that light too, drawn by
the renderer for the picture's whole size.
"""

from __future__ import annotations

import functools
import json
import math
import re
import tempfile
from collections.abc import Callable
from dataclasses import dataclass
from datetime import date
from pathlib import Path

import media_panel
import numpy as np
import readme_images as images
from media_encode import Frames, FrameSink, Settings, fade_loop
from PIL import Image, ImageChops, ImageDraw, ImageFilter

FPS = 25
# The loops' clock at the first frame, where the light lies as these pictures want it: violet to
# the left, blue in the middle, teal to the right (it takes minutes to go round).
LIT_AT = 1400.0
BURST_AT = 1.6  # a burst of work begins this many seconds into it ...
AT_ITS_HEIGHT = 3.4  # ... and by then the rings are up: the moment of a still
BAR_MM = 226.7  # the 9.2" bar's picture across


@dataclass(frozen=True)
class Device:
    """One device of a picture: what it shows, and where its screen is in the picture."""

    theme: str
    model: str  # of the catalog; "phone" for a phone or a tablet: its model is made of its size
    size: tuple[int, int]  # its frames, as it stands there
    box: tuple[int, int, int, int]  # its screen in the picture: left, top, width, height
    border: int  # its bezel, and how round its corners are (the bezel's outer edge)
    corner: int

    def named(self, mm: float) -> str:
        """Its model's id, a phone's by its frames and by the inches it has in the picture, a
        pixel of which is ``mm`` millimetres."""
        if self.model != "phone":
            return self.model
        inch = math.hypot(self.box[2], self.box[3]) * mm / 25.4
        return f"phone-{min(self.size)}x{max(self.size)}-{inch:.1f}"

    @property
    def orientation(self) -> str:
        return "landscape" if self.size[0] > self.size[1] else "portrait"


def millimetres(devices: tuple[Device, ...]) -> float:
    """A pixel of the picture in millimetres: the 9.2" bar in it has its own size (without one, a
    phone upright is 70 mm wide)."""
    bars = [d.box[2] for d in devices if d.model == "turing-9.2-usb"]
    return BAR_MM / bars[0] if bars else 70.0 / min(d.box[2] for d in devices)


def around(devices: tuple[Device, ...]) -> tuple[float, float, float, float]:
    """The box around all the screens, in millimetres, as the panels' loops have it."""
    mm = millimetres(devices)
    left, top = min(d.box[0] for d in devices), min(d.box[1] for d in devices)
    right = max(d.box[0] + d.box[2] for d in devices)
    bottom = max(d.box[1] + d.box[3] for d in devices)
    return left * mm, top * mm, (right - left) * mm, (bottom - top) * mm


# -- what they show ------------------------------------------------------------------------------


class DeviceStage(media_panel.Stage):
    """The stage of ``devices[number]`` as one of the panels that stand together: its own loop,
    told where all of them are."""

    def __init__(
        self, home: Path, settings: Settings, devices: tuple[Device, ...], number: int,
        language: str = "en",
    ) -> None:  # fmt: skip
        super().__init__(home, settings, start=LIT_AT)
        self.devices, self.number, self.language = devices, number, language

    def _config(self) -> str:
        mm = millimetres(self.devices)
        own = self.devices[self.number]
        lines = [f"language = {json.dumps(self.language)}", f"theme = {json.dumps(own.theme)}",
                 f"fps = {self.settings.fps}"]  # fmt: skip
        others = [d for n, d in enumerate(self.devices) if n != self.number]
        for device in (own, *others):
            at = [round(device.box[0] * mm), round(device.box[1] * mm)]
            lines += ["", "[device]" if device is own else "[[panels]]", 'driver = "virtual"',
                      f"model = {json.dumps(device.named(mm))}",
                      f"orientation = {json.dumps(device.orientation)}", f"at = {at}"]  # fmt: skip
            if device is not own:
                lines.append(f"theme = {json.dumps(device.theme)}")
        lines += ["", "[sensors]", "providers = []", "", "[services]", "enabled = []"]
        return "\n".join(lines) + "\n"


def screens(
    devices: tuple[Device, ...], seconds: float, folder: Path, language: str = "en"
) -> list[Frames]:
    """What each of ``devices`` shows for ``seconds``, a clip that comes round, in ``folder``; its
    words in ``language``."""
    overlap = round(media_panel.FADE_S * FPS)
    shown = []
    for number, device in enumerate(devices):
        with media_panel.workshop() as home:
            stage = DeviceStage(home, Settings(fps=FPS), devices, number, language)
            stage.show(device.theme)
            media_panel.work_burst(stage, at=BURST_AT)
            sink = FrameSink(folder / str(number), FPS)
            for frame in stage.frames(seconds + overlap / FPS):
                sink.add(frame)
        shown.append(fade_loop(sink.frames(), overlap))
    return shown


@functools.cache
def stills(devices: tuple[Device, ...], language: str = "en") -> tuple[Image.Image, ...]:
    """What each of ``devices`` shows :data:`AT_ITS_HEIGHT`, its words in ``language``."""
    shown = []
    for number, device in enumerate(devices):
        with media_panel.workshop() as home:
            stage = DeviceStage(home, Settings(fps=FPS), devices, number, language)
            stage.show(device.theme)
            media_panel.work_burst(stage, at=BURST_AT)
            for frame in stage.frames(AT_ITS_HEIGHT + 1 / FPS):
                last = frame
        shown.append(last)
    return tuple(shown)


# -- the wall and the devices --------------------------------------------------------------------


def light(
    size: tuple[int, int],
    own: tuple[float, float, float, float],
    whole: tuple[float, float, float, float],
    at: float,
) -> Image.Image:
    """The light of the v2 themes alone, on black, as Libre Panel draws it for a panel of ``size``
    pixels that stands at ``own`` of the canvas ``whole`` (millimetres), at the clock's ``at``."""
    theme = {
        "format": "libre-panel-theme/1", "name": "Light",
        "display": {"model": "custom", "orientation": "landscape", "width": size[0],
                    "height": size[1]},
        "background": {"color": "#000000", "field": {"look": "lumen"}}, "widgets": [],
    }  # fmt: skip
    with tempfile.TemporaryDirectory() as folder:
        (Path(folder) / "theme.json").write_text(json.dumps(theme), encoding="utf-8")
        frame = {"folder": folder, "snapshot": images.snapshot(), "now": at, "continuous": True,
                 "light_canvas": [list(own), list(whole)]}  # fmt: skip
        return images.drawn([frame])[0]["picture"]


def dimmed(lit: Image.Image, strength: float) -> Image.Image:
    """A light at ``strength`` of its own, without the renderer's dither, which is made for a
    panel's pixels: a picture is as smooth without it and takes half the bytes."""
    lit = lit.filter(ImageFilter.GaussianBlur(5))
    return lit.point(lambda v: min(255, round(v * strength)))


def wall(size: tuple[int, int], devices: tuple[Device, ...], strength: float = 1.15) -> Image.Image:
    """The pictures' dark ground with the light of the devices' screens on it, where it lies as
    they show it."""
    mm = millimetres(devices)
    own = (0.0, 0.0, size[0] * mm, size[1] * mm)
    lit = light(size, own, around(devices), LIT_AT + AT_ITS_HEIGHT)
    return ImageChops.add(images.background(*size, glow=None), dimmed(lit, strength))


def rounded(size: tuple[int, int], box: tuple[int, int, int, int], corner: float) -> Image.Image:
    """A mask of ``box`` (left, top, right, bottom) with smooth round corners."""
    k = 4
    large = Image.new("L", (size[0] * k, size[1] * k), 0)
    left, top, right, bottom = (v * k for v in box)
    ImageDraw.Draw(large).rounded_rectangle(
        [left, top, right - 1, bottom - 1], corner * k, fill=255
    )
    return large.resize(size, Image.Resampling.LANCZOS)


class Frame:
    """The bezel of a device, made once: dark, its edge lit from above, a soft shadow under it;
    a plain one, no maker's."""

    def __init__(self, device: Device) -> None:
        _, _, w, h = device.box
        border, corner = device.border, device.corner
        self.pad = pad = round(border * 3.4)  # room for the shadow
        self.border = border
        size = (w + 2 * border + 2 * pad, h + 2 * border + 2 * pad)
        body = rounded(size, (pad, pad, size[0] - pad, size[1] - pad), corner)
        self.picture = Image.new("RGBA", size, (0, 0, 0, 0))
        shadow = ImageChops.offset(body, 0, round(border * 0.9))
        shadow = shadow.filter(ImageFilter.GaussianBlur(border * 1.5))
        self.picture.paste((0, 0, 0, 255), (0, 0), shadow.point(lambda v: v * 205 // 255))
        edge = Image.new("RGB", (1, size[1]))
        for y in range(size[1]):
            f = min(1.0, max(0.0, (y - pad) / (size[1] - 2 * pad)))
            colour = zip((82, 98, 118), (36, 45, 57), strict=True)
            edge.putpixel((0, y), tuple(round(a + (b - a) * f) for a, b in colour))
        self.picture.paste(edge.resize(size), (0, 0), body)
        inner = rounded(size, (pad + 2, pad + 2, size[0] - pad - 2, size[1] - pad - 2), corner - 2)
        self.picture.paste((10, 13, 18, 255), (0, 0), inner)
        self.glass = rounded((w, h), (0, 0, w, h), max(3, corner - border))
        self.at = (device.box[0] - border - pad, device.box[1] - border - pad)
        self.screen_at = device.box[:2]
        self.size = (w, h)

    def onto(self, picture: Image.Image) -> None:
        """The bezel onto ``picture`` (RGB), its screen black."""
        picture.paste(self.picture, self.at, self.picture)

    def show(self, picture: Image.Image, screen: Image.Image) -> None:
        """What the device shows, onto a picture that has its bezel."""
        small = screen.convert("RGB").resize(self.size, Image.Resampling.LANCZOS)
        picture.paste(small, self.screen_at, self.glass)


def scene(
    size: tuple[int, int],
    devices: tuple[Device, ...],
    words: Callable[[Image.Image], None],
    language: str = "en",
) -> Image.Image:
    """The still of ``devices`` on their wall, ``words`` written on it, the devices' own in
    ``language``."""
    picture = wall(size, devices)
    for device, screen in zip(devices, stills(devices, language), strict=True):
        frame = Frame(device)
        frame.onto(picture)
        frame.show(picture, screen)
    words(picture)
    return picture


# -- the top of the README, wide and for a phone -------------------------------------------------

WIDE = (2000, 1000)
NARROW = (1000, 1176)
THEMES = ("lumen-v2", "lumen-v2-companion", "arena-v2")  # on the panel, the tablet and the phone


def mosaic(
    left: int, top: int, wide: int, high: int, gap: int, border: int,
    themes: tuple[str, ...] = THEMES,
) -> tuple[Device, ...]:  # fmt: skip
    """The panel, a tablet lying and a phone upright in the box ``wide`` x ``high`` at ``left``,
    ``top``: the phone at the right as high as the box, the panel at the foot of the rest, and
    the tablet over it as large as it can be, their right edges in line."""
    bar, tablet, phone = themes
    phone_size, tablet_size = (680, 1508), (1280, 800)
    slim = border - 2  # (a phone's bezel is a little thinner)
    phone_h = high - 2 * slim
    phone_w = round(phone_h * phone_size[0] / phone_size[1])
    rest = wide - phone_w - 2 * slim - gap
    bar_w = rest - 2 * border
    bar_h = round(bar_w / 4)
    tablet_h = high - bar_h - 4 * border - gap
    tablet_w = round(tablet_h * tablet_size[0] / tablet_size[1])
    if tablet_w > bar_w:  # (as wide as the panel at most)
        tablet_w, tablet_h = bar_w, round(bar_w * tablet_size[1] / tablet_size[0])
    foot, right = top + high, left + rest
    return (
        Device(bar, "turing-9.2-usb", (1920, 480),
               (left + border, foot - border - bar_h, bar_w, bar_h), border, 2 * border),
        Device(tablet, "phone", tablet_size,
               (right - border - tablet_w, top + border, tablet_w, tablet_h), border,
               round(2.1 * border)),
        Device(phone, "phone", phone_size,
               (left + wide - slim - phone_w, top + slim, phone_w, phone_h), slim,
               round(2.9 * border)),
    )  # fmt: skip


def hero_devices(themes: tuple[str, ...] = THEMES) -> tuple[Device, ...]:
    return mosaic(56, 56, WIDE[0] - 112, WIDE[1] - 112, 40, 16, themes)


# What the top says, in each language of the README: the headline's two lines, the second with its
# lit words, and the two under them.
WORDS = {
    "en": ("Your PC's vitals", ("as ", "moving light", "."),
           "On the small screen in your PC's case.", "And now on your phone."),
    "de": ("Die Werte deines PCs", ("als ", "bewegtes Licht", "."),
           "Auf dem kleinen Display im PC-Gehäuse.", "Und jetzt auf deinem Handy."),
}  # fmt: skip
TEXT, MUTED, LIT = images.TX_1, (163, 180, 203), images.ACCENT


def lit_text(
    picture: Image.Image, at: tuple[float, float], text: str, fnt, reach: float, anchor: str = "la"
) -> None:  # fmt: skip
    """``text`` in the accent, with its glow round it."""
    glow = Image.new("L", picture.size, 0)
    ImageDraw.Draw(glow).text(at, text, font=fnt, fill=200, anchor=anchor)
    picture.paste(LIT, (0, 0), glow.filter(ImageFilter.GaussianBlur(reach)))
    ImageDraw.Draw(picture).text(at, text, font=fnt, fill=LIT, anchor=anchor)


def name(picture: Image.Image, at: tuple[float, float], high: int, centred: bool = False) -> None:
    """The mark, the name and the version, ``high`` pixels high: from ``at`` (its left end, its
    top) to the right, or round it."""
    fnt = images.font("Barlow-SemiBold", round(high * 0.6875))
    d = ImageDraw.Draw(picture)
    gap = round(high * 0.28)
    words = d.textlength("Libre Panel ", font=fnt)
    x, y = at
    if centred:
        x -= (high + gap + words + d.textlength("1.0", font=fnt)) / 2
    mark = images.logo(high)
    picture.paste(mark, (round(x), round(y)), mark)
    d.text((x + high + gap, y + high / 2), "Libre Panel", font=fnt, fill=TEXT, anchor="lm")
    lit_text(picture, (x + high + gap + words, y + high / 2), "1.0", fnt, high * 0.2, "lm")


def largest(lines: tuple[str, ...], face: str, wide: float, most: int):
    """The font ``face`` as large as the widest of ``lines`` lets it be in ``wide``."""
    measure = ImageDraw.Draw(Image.new("RGB", (1, 1)))
    size = most
    while max(measure.textlength(line, font=images.font(face, size)) for line in lines) > wide:
        size -= 1
    return images.font(face, size)


def headline(picture: Image.Image, words: tuple, x: float, y: float, wide: float, most: int,
             small: int, centred: bool = False) -> float:  # fmt: skip
    """The headline of ``words`` and the lines under it, from ``x`` (their left end, or their
    middle) and ``y`` on, at most ``wide``; where they end."""
    first, second, line, news = words
    big = largest((first, "".join(second)), "Barlow-Bold", wide, most)
    d = ImageDraw.Draw(picture)

    def start(text: str, fnt) -> float:
        return x - d.textlength(text, font=fnt) / 2 if centred else x

    d.text((start(first, big), y), first, font=big, fill=TEXT)
    y += round(big.size * 1.13)
    at = start("".join(second), big)
    for number, part in enumerate(second):
        if number == 1:
            lit_text(picture, (at, y), part, big, big.size * 0.19)
        else:
            d.text((at, y), part, font=big, fill=TEXT)
        at += d.textlength(part, font=big)
    y += round(big.size * 1.13) + round(small * 0.7)
    under = largest((line, news), "Barlow-Regular", wide, small)
    d.text((start(line, under), y), line, font=under, fill=MUTED)
    y += round(small * 1.36)
    said = images.font("Barlow-Medium", under.size)
    d.text((start(news, said), y), news, font=said, fill=TEXT)
    return y + small


def hero_words(language: str) -> Callable[[Image.Image], None]:
    """What the wide top says, in the room left of the tablet and over the panel."""
    tablet = hero_devices()[1]
    room = tablet.box[0] - tablet.border - 56 - 44

    def write(picture: Image.Image) -> None:
        name(picture, (56, 58), 68)
        big = largest(WORDS[language][:1], "Barlow-Bold", room, 96).size
        headline(picture, WORDS[language], 56, 196 + (96 - big) * 0.6, room, 96, 37)

    return write


def narrow_devices() -> tuple[Device, ...]:
    return mosaic(46, NARROW[1] - 46 - 586, NARROW[0] - 92, 586, 34, 12)


def hero_narrow(language: str) -> Image.Image:
    """The top of the README on a phone, where the wide one's words are too small to read: the
    name, the headline over the devices, all of it in the middle."""

    def write(picture: Image.Image) -> None:
        name(picture, (NARROW[0] / 2, 50), 72, centred=True)
        headline(picture, WORDS[language], NARROW[0] / 2, 160, NARROW[0] - 92, 98, 39, centred=True)

    return scene(NARROW, narrow_devices(), write, language)


def social() -> Image.Image:
    """The repository's social preview, 1280 x 640: the devices of the README's top, the name
    larger, as a link's picture is shown small."""
    words = (*WORDS["en"][:2], "Free software for Windows and Linux.", "Now for your phone, too.")

    def write(picture: Image.Image) -> None:
        name(picture, (54, 60), 104)
        headline(picture, words, 56, 232, 654, 84, 37)

    return scene(WIDE, hero_devices(), write).resize((1280, 640), Image.Resampling.LANCZOS)


# -- 1.0 -----------------------------------------------------------------------------------------

ONE = (1600, 800)
DAY = "2026-12-24"  # the day of 1.0
# The CPU's, the GPU's and the memory's colours of the v2 themes, from left to right.
ACROSS = ((46, 230, 214), (127, 156, 255), (199, 146, 255))
MILESTONES = ("0.5.0", "0.7.0", "0.9.0")  # (named on the line of releases, beside its two ends)


def releases() -> list[tuple[str, str]]:
    """Every release before 1.0 as (version, day), the first one first, as the changelog has them;
    those tried out before a release (0.9.5rc1) left out."""
    notes = (images.ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    found = re.findall(r"^## (\d+\.\d+\.\d+) — (\d{4}-\d\d-\d\d)$", notes, re.M)
    return [(version, day) for version, day in reversed(found) if day < DAY]


def _colours(size: tuple[int, int], left: float, right: float) -> Image.Image:
    """:data:`ACROSS` from ``left`` to ``right`` of a picture, one running into the next."""
    row = Image.new("RGB", (size[0], 1))
    for x in range(size[0]):
        f = min(1.0, max(0.0, (x - left) / (right - left))) * (len(ACROSS) - 1)
        n = min(len(ACROSS) - 2, int(f))
        pair = zip(ACROSS[n], ACROSS[n + 1], strict=True)
        row.putpixel((x, 0), tuple(round(a + (b - a) * (f - n)) for a, b in pair))
    return row.resize(size)


def _strokes(size: tuple[int, int], paths: list[list[tuple[float, float]]], wide: float,
             levels: Callable[[int, float], float] | None = None) -> Image.Image:  # fmt: skip
    """``paths`` drawn ``wide`` with round ends, as a mask; ``levels`` (a path's number, how far
    along it: 0 to 1) says how bright each is where."""
    k = 3
    large = Image.new("L", (size[0] * k, size[1] * k), 0)
    d = ImageDraw.Draw(large)
    r = wide * k / 2
    for number, path in enumerate(paths):
        for n, (x, y) in enumerate(path):
            level = levels(number, n / max(1, len(path) - 1)) if levels else 1.0
            d.ellipse([x * k - r, y * k - r, x * k + r, y * k + r], fill=round(255 * level))
    return large.resize(size, Image.Resampling.LANCZOS)


def _path(points: list[tuple[float, float]], step: float = 0.7) -> list[tuple[float, float]]:
    """The way along ``points`` in short steps."""
    out = [points[0]]
    for (x0, y0), (x1, y1) in zip(points, points[1:], strict=False):
        steps = max(1, round(math.hypot(x1 - x0, y1 - y0) / step))
        out += [(x0 + (x1 - x0) * n / steps, y0 + (y1 - y0) * n / steps)
                for n in range(1, steps + 1)]  # fmt: skip
    return out


def _nought(x: float, y: float, wide: float, high: float) -> list[tuple[float, float]]:
    """The way round a nought in the box at ``x``, ``y``, clockwise from the middle of its top."""
    r = wide / 2
    top, foot = (x + r, y + r), (x + r, y + high - r)
    turn = [math.radians(a) for a in range(-90, 1)]
    return _path(
        [(top[0] + r * math.cos(a), top[1] + r * math.sin(a)) for a in turn]
        + [(foot[0] + r * math.cos(a), foot[1] + r * math.sin(a))
           for a in (math.radians(b) for b in range(181))]
        + [(top[0] + r * math.cos(a), top[1] + r * math.sin(a))
           for a in (math.radians(b) for b in range(180, 271))]
    )  # fmt: skip


def _soft(mask: Image.Image, reach: float) -> np.ndarray:
    """``mask`` softened by a Gaussian of ``reach`` pixels, 0 to 1, in full precision: a faint
    wide glow made of whole levels would show each of them as an edge."""
    k = 4 if reach > 8 else 1
    small = np.asarray(mask.reduce(k), np.float64) / 255
    room = math.ceil(3 * reach / k)
    padded = np.pad(small, room)
    rows, columns = np.fft.fftfreq(padded.shape[0]), np.fft.rfftfreq(padded.shape[1])
    down, across = (np.exp(-2 * (math.pi * f * reach / k) ** 2) for f in (rows, columns))
    turned = np.fft.rfft2(padded) * down[:, None] * across[None, :]
    soft = np.fft.irfft2(turned, padded.shape)[room:-room, room:-room]
    if k > 1:
        large = Image.fromarray(soft.astype(np.float32)).resize(mask.size, Image.Resampling.BICUBIC)
        soft = np.asarray(large, np.float64)
    return np.clip(soft, 0, 1)


def _glow(picture: Image.Image, colours: Image.Image, mask: Image.Image, reach: float,
          strength: float) -> Image.Image:  # fmt: skip
    """``colours`` where ``mask`` is, softened by ``reach``, added to ``picture`` as light is."""
    share = np.minimum(1.0, _soft(mask, reach) * strength)[..., None]
    lit = np.asarray(picture, np.float64) + np.asarray(colours, np.float64) * share
    return Image.fromarray(np.clip(np.round(lit), 0, 255).astype(np.uint8))


def _groove(picture: Image.Image, mask: Image.Image, depth: int) -> None:
    """A groove milled into ``picture`` where ``mask`` is: its floor dark, its upper edge in
    shadow, its lower one catching a little light."""
    lower = ImageChops.subtract(ImageChops.offset(mask, 0, depth), mask)
    picture.paste((74, 91, 112), (0, 0), lower.point(lambda v: v * 150 // 255))
    picture.paste((8, 12, 17), (0, 0), mask.point(lambda v: v * 226 // 255))
    shade = ImageChops.subtract(mask, ImageChops.offset(mask, 0, 3 * depth))
    shade = ImageChops.multiply(shade.filter(ImageFilter.GaussianBlur(1.6 * depth)), mask)
    picture.paste((2, 3, 5), (0, 0), shade)


def _lit(picture: Image.Image, colours: Image.Image, mask: Image.Image, core: Image.Image,
         reach: float) -> Image.Image:  # fmt: skip
    """The panel's light in a groove: ``mask`` in its colours with ``core`` nearly white in it,
    and the glow round both."""
    picture = _glow(picture, colours, mask, reach * 6, 0.5)
    picture = _glow(picture, colours, mask, reach * 2.6, 0.6)
    picture = _glow(picture, colours, mask, reach, 0.75)
    picture.paste(colours, (0, 0), mask)
    white = Image.blend(colours, Image.new("RGB", picture.size, (255, 255, 255)), 0.78)
    picture.paste(white, (0, 0), core.filter(ImageFilter.GaussianBlur(1.2)))
    return picture


def one() -> Image.Image:
    """1.0 as the panel would show it: light in milled grooves, the nought a ring that has just
    come round, over a line with a point of light for every day that brought a release; the light
    of the v2 themes behind it. With round corners on a clear ground."""
    w, h = ONE
    lit = light(ONE, (0.0, 0.0, 200.0, 100.0), (30.0, 10.0, 140.0, 80.0), LIT_AT)
    picture = ImageChops.add(images.background(w, h, glow=None), dimmed(lit, 0.36))
    colours = _colours(ONE, 560, 1040)

    # the figures: a one, its point and a nought
    top, foot = 196.0, 522.0
    figures = [
        _path([(590, top + 74), (672, top), (672, foot)]),
        [(772.0, foot)],
        _nought(872, top, 206, foot - top),
    ]
    point = figures[2][-1]
    _groove(picture, ImageChops.lighter(_strokes(ONE, figures, 60),
                                        _strokes(ONE, [figures[1]], 66)), 2)  # fmt: skip

    def round_it(number: int, far: float) -> float:  # (the ring's light: brighter to its end)
        return 0.42 + 0.58 * far if number == 2 else 1.0

    mask = ImageChops.lighter(_strokes(ONE, figures, 22, round_it), _strokes(ONE, [figures[1]], 36))
    core = ImageChops.lighter(_strokes(ONE, figures, 8, round_it), _strokes(ONE, [figures[1]], 18))
    picture = _lit(picture, colours, mask, core, 14)
    # where the ring comes round: the point of light at the end of each of the panel's rings
    spark = _strokes(ONE, [[point]], 34)
    picture = _glow(picture, colours, spark, 40, 3.0)
    picture = _lit(picture, colours, spark, _strokes(ONE, [[point]], 24), 16)

    # the days with a release on a line, each where it is between the first one's and 1.0's
    first, y, left, right = releases()[0], 660.0, 150.0, 1450.0
    began, ended = (date.fromisoformat(day).toordinal() for day in (first[1], DAY))

    def where(day: str) -> float:
        share = (date.fromisoformat(day).toordinal() - began) / (ended - began)
        return left + (right - left) * share

    colours = _colours(ONE, left, right)
    line = [_path([(left, y), (right, y)])]
    _groove(picture, _strokes(ONE, line, 16), 1)
    mask = _strokes(ONE, line, 3.4, lambda _, far: 0.35 + 0.65 * far)
    picture = _lit(picture, colours, mask, Image.new("L", ONE, 0), 5)
    points = [[(where(day), y)] for day in sorted({day for _, day in releases()})]
    picture = _lit(picture, colours, _strokes(ONE, points, 9), _strokes(ONE, points, 5.5), 5)
    last = [[(right, y)]]
    picture = _glow(picture, colours, _strokes(ONE, last, 26), 26, 2.6)
    picture = _lit(picture, colours, _strokes(ONE, last, 21), _strokes(ONE, last, 14), 10)

    d = ImageDraw.Draw(picture)
    label, small = images.font("Barlow-SemiBold", 30), images.font("Barlow-Medium", 25)
    for version, day, anchor, x in ((first[0], first[1], "la", left - 8),
                                    ("1.0", DAY, "ra", right + 10)):  # fmt: skip
        d.text((x, y + 24), version, font=label, fill=TEXT, anchor=anchor)
        d.text((x, y + 62), day, font=small, fill=MUTED, anchor=anchor)
    for version, day in releases():
        if version in MILESTONES:
            d.text((where(day), y + 26), version.removesuffix(".0"), font=small, fill=MUTED,
                   anchor="ma")  # fmt: skip
    mark = images.logo(60)
    fnt = images.font("Barlow-SemiBold", 41)
    x = round((w - 60 - 16 - d.textlength("Libre Panel", font=fnt)) / 2)
    picture.paste(mark, (x, 60), mark)
    d.text((x + 76, 90), "Libre Panel", font=fnt, fill=TEXT, anchor="lm")

    # a thin edge, so that it stands on a dark page too, and round corners
    whole = rounded(ONE, (0, 0, w, h), 28)
    inner = rounded(ONE, (2, 2, w - 2, h - 2), 26)
    out = Image.new("RGBA", ONE, (43, 56, 70, 255))
    out.paste(picture, (0, 0), inner)
    out.putalpha(whole)
    return out


def stepped(picture: Image.Image, places: list[float], y: float) -> Image.Image:
    """A line of light at ``y`` with a numbered point at each of ``places``: 1, 2, 3."""
    colours = _colours(picture.size, places[0], places[-1])
    line = [_path([(places[0], y), (places[-1], y)])]
    _groove(picture, _strokes(picture.size, line, 14), 1)
    mask = _strokes(picture.size, line, 3.4, lambda _, far: 0.4 + 0.6 * far)
    picture = _lit(picture, colours, mask, Image.new("L", picture.size, 0), 5)
    fnt = images.font("Barlow-SemiBold", 40)
    for number, x in enumerate(places, 1):
        dot = [[(x, y)]]
        picture = _glow(picture, colours, _strokes(picture.size, dot, 66), 16, 0.8)
        picture.paste(colours, (0, 0), _strokes(picture.size, dot, 66))
        picture.paste((10, 14, 19), (0, 0), _strokes(picture.size, dot, 58))
        ImageDraw.Draw(picture).text((x, y), str(number), font=fnt, fill=TEXT, anchor="mm")
    return picture
