"""A short stream as Libre Panel sends it to a phone (rust/app/src/phone_video.rs has the format),
recorded in tests/data/phone_stream.lpv: pictures of Libre Panel's own engine, so that the phone's
page can be tried with them where no engine is, in an emulator above all. What is on each of them
says ``screen``.

    python tests/phone_stream.py path/to/libre-panel-engine     records it anew
"""

from __future__ import annotations

import struct
import sys
import time
from pathlib import Path

from PIL import Image, ImageDraw

RECORDED = Path(__file__).resolve().parent / "data" / "phone_stream.lpv"
# (what a phone of 1080 by 2400 pixels asks for: the most a stream has, in its proportions)
SIZE = (864, 1920)
COUNT = 40
COLOURS = ((220, 40, 40), (40, 200, 60), (50, 80, 230))


def screen(number: int) -> Image.Image:
    """What picture ``number`` (1, 2, 3 ...) shows: three colours above, below them lines of
    letters with one more each time, and a large field that has another colour each time."""
    image = Image.new("RGB", SIZE, (30, 34, 46))
    draw = ImageDraw.Draw(image)
    for n, colour in enumerate(COLOURS):
        draw.rectangle([n * 288, 0, n * 288 + 287, 383], fill=colour)
    for line in range(12):
        draw.text((32, 440 + line * 48), "The quick brown fox jumps over it. " * 3, fill=(235,) * 3)
    draw.text((32, 1080), "x" * number, fill=(255, 220, 90))
    draw.rectangle([96, 1200, 767, 1823], fill=COLOURS[number % 3])
    return image


def places(number: int, as_601: bool = False) -> dict[tuple[float, float], tuple[int, int, int]]:
    """Where to look on picture ``number``, in parts of its width and height: which colour. With
    ``as_601``: as a decoder shows it that takes every video's colours for BT.601's, whatever the
    stream says (BT.709, as videos of this size are)."""
    above = {((n + 0.5) / 3, 0.1): colour for n, colour in enumerate(COLOURS)}
    all_of_it = {**above, (0.5, 0.8): COLOURS[number % 3], (0.03, 0.97): (30, 34, 46)}
    return {at: taken_for_601(colour) if as_601 else colour for at, colour in all_of_it.items()}


def taken_for_601(colour: tuple[int, int, int]) -> tuple[int, int, int]:
    r, g, b = colour
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    blue, red = (b - y) / 1.8556, (r - y) / 1.5748
    shown = y + 1.402 * red, y - 0.344136 * blue - 0.714136 * red, y + 1.772 * blue
    return tuple(min(255, max(0, round(each))) for each in shown)


def pictures() -> list[tuple[int, tuple[int, int] | None, bytes]]:
    """The recorded ones: what each is, its size where that is said, its H.264."""
    data = RECORDED.read_bytes()
    assert data[:4] == b"LPV1"
    at, found = 4, []
    while at < len(data):
        length, number, _, what = struct.unpack_from("<IIQB3x", data, at)
        at += 20
        size = None
        if what & 2:
            size = struct.unpack_from("<HH", data, at)
            at += 4
        assert number == len(found) + 1
        found.append((what, size, data[at : at + length]))
        at += length
    return found


def sent(number: int, what: int, size: tuple[int, int] | None, data: bytes) -> bytes:
    """A picture as it is sent: captured this moment."""
    head = struct.pack("<IIQB3x", len(data), number, int(time.time() * 1e6), what)
    return head + (struct.pack("<HH", *size) if size else b"") + data


def record(engine: str) -> None:
    from test_phone_video import KEY, Live

    live = Live(engine, SIZE)
    whole = b"LPV1"
    for number in range(1, COUNT + 1):
        live.frame(screen(number))
        live.ask()  # (after it: else the one before may come once more, finer)
        _, what, data = live.picture()
        first = what & KEY
        whole += sent(number, first | (2 if first else 0), SIZE if first else None, data)
    live.close()
    RECORDED.write_bytes(whole)
    print(f"{RECORDED}: {COUNT} pictures, {len(whole)} bytes")


if __name__ == "__main__":
    record(sys.argv[1])
