"""An experiment, for the branch android-try alone: why the second way of the page's player (a film
that is fed) stops after a few pictures on Android, and what helps."""

import json
import time

import phone_stream
import pytest
from test_android_device import (  # noqa: F401
    Inside,
    connected,
    device,
    fresh,
    new_enough,
    picture,
    screen,
    shows,
)  # fmt: skip

HELD = ("const HELD_BACK = 700;", "const HELD_BACK = 60000;")
FED = "    if (video.paused) video.play().catch(() => {});\n"
APPENDED = "      this.buffer.appendBuffer(joined(parts));\n"
VARIANTS = {
    "as it is": [],
    "a picture lasts 1/30": [("const LASTS = TICKS / 60;", "const LASTS = TICKS / 30;")],
    "a picture lasts 1/10": [("const LASTS = TICKS / 60;", "const LASTS = TICKS / 10;")],
    "to the end at once": [(FED, FED + """
    { const end = video.buffered.length ? video.buffered.end(video.buffered.length - 1) : 0;
      if (end - video.currentTime > 0.001) video.currentTime = end - 0.008; }
""")],
    "to the end after a while": [(FED, FED + """
    clearTimeout(this.push);
    this.push = setTimeout(() => {
      const end = video.buffered.length ? video.buffered.end(video.buffered.length - 1) : 0;
      if (!this.over && this.under.length) video.currentTime = end - 0.008; }, 80);
""")],
    "stopped and started": [(FED, FED + """
    clearTimeout(this.push);
    this.push = setTimeout(() => {
      if (!this.over && this.under.length) { video.pause(); video.play().catch(() => {}); } }, 80);
""")],
    "not an overlay": [('    video.style.objectFit = "fill";\n',
                        '    video.style.objectFit = "fill"; video.style.opacity = "0.999";\n')],
    "faster": [(FED, FED + "    video.playbackRate = 4;\n")],
}  # fmt: skip

SAMPLER = """(() => {
  globalThis.FILM = []; let before = "";
  const say = (what) => { const v = document.querySelector("#stream video"); if (!v) return;
    const q = v.getVideoPlaybackQuality(), b = v.buffered;
    const now = [what, +v.currentTime.toFixed(4), b.length ? +b.end(b.length - 1).toFixed(4) : 0,
      v.readyState, q.totalVideoFrames, q.droppedVideoFrames, v.paused ? 1 : 0];
    const text = JSON.stringify(now); if (text === before) return; before = text;
    FILM.push([Math.round(performance.now()), ...now]); };
  let known = null;
  setInterval(() => { const v = document.querySelector("#stream video");
    if (v && v !== known) { known = v; for (const e of ["waiting", "playing", "stalled", "seeking",
      "seeked", "pause", "error", "ended"]) v.addEventListener(e, () => say(e)); }
    say("."); }, 25);
  return navigator.userAgent; })()"""


@pytest.mark.parametrize("name", list(VARIANTS))
def test_film(fresh, name):  # noqa: F811
    recorded = phone_stream.pictures()
    last = len(recorded)
    with connected(stream=recorded) as pc:
        pc.changes = [HELD, *VARIANTS[name]]
        pc.look(colour=(20, 60, 120))
        shows((20, 60, 120))
        with Inside() as page:
            print("\n====", name, "|", page(SAMPLER))
            page("delete globalThis.VideoDecoder; 1")
        pc.upto = last
        pc.tell("video", on=True)
        end = time.monotonic() + 25
        while last not in pc.seen and time.monotonic() < end:
            time.sleep(0.05)
        began = pc.sent.get(1, 0)
        delays = {n: round((pc.seen[n] - pc.sent[n]) * 1000) for n in pc.seen}
        print("seen", len(pc.seen), "sent", len(pc.sent), "delays", delays)
        print("sent at", {n: round((t - began) * 1000) for n, t in pc.sent.items()})
        image = screen()
        w, h = image.size
        print("on the screen", image.getpixel((w // 2, int(h * 0.8))),
              "colours by number % 3:", phone_stream.COLOURS)  # fmt: skip
        with Inside() as page:
            for line in page("FILM.slice(0, 90)"):
                print("  ", json.dumps(line))
        picture("film-" + name.replace(" ", "-").replace("/", "-"))
        pc.tell("video", on=False)
