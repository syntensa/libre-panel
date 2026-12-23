"""A phone or tablet as a panel: the program that draws there (data/phone/panel.wasm.gz) in a
real browser, fed with a whole talk of the app's (tests/data/phone_talk: the messages as the
phone gets them, the files they name, and frames of the app's own renderer for them).
rust/phone/tests hold the same talk, and every theme, against the renderer on this computer.
Skipped without Playwright or Chromium."""

import functools
import http.server
import json
import threading
from pathlib import Path

import pytest

playwright = pytest.importorskip("playwright.sync_api")

ROOT = Path(__file__).resolve().parent.parent
TALK = ROOT / "tests" / "data" / "phone_talk"

# The program started for a phone, as functions. (The WASI is the website's worker's, whose
# script is read as this page's: its parts are the page's then. It has no files here.)
PROGRAM = """
async () => {
  const program = await fetched("/data/phone/panel.wasm.gz");
  const written = [];
  const wasi = makeWasi(new Map(), { log: (line) => written.push(line) });
  const { instance } = await WebAssembly.instantiate(program, wasi.imports);
  wasi.start(instance);
  const x = instance.exports;
  const encoder = new TextEncoder(), decoder = new TextDecoder();
  const said = () => decoder.decode(new Uint8Array(x.memory.buffer, x.lp_said(), x.lp_said_len()));
  // the bytes in the program's memory while `call` runs with where they are
  function lent(data, call) {
    const ptr = x.lp_alloc(data.length);
    new Uint8Array(x.memory.buffer, ptr, data.length).set(data);
    const done = call(ptr, data.length);
    x.lp_free(ptr, data.length);
    return done;
  }
  function told(failed) {
    const answer = said();
    if (failed) throw new Error(answer);
    return answer ? JSON.parse(answer) : [];
  }
  told(lent(encoder.encode(JSON.stringify({ language: "en" })), x.lp_live_start));
  window.phone = {
    x, said, written,
    line: (text, now) => told(lent(encoder.encode(text), (ptr, len) => x.lp_live(ptr, len, now))),
    file: (name, bytes) => told(lent(encoder.encode(name), (at, length) =>
      lent(bytes, (ptr, len) => x.lp_file(at, length, ptr, len)))),
    frame(now) {
      const ptr = x.lp_frame(now, 0);
      if (!ptr) return null;
      const size = x.lp_width() * x.lp_height() * 4;
      return new Uint8Array(x.memory.buffer, ptr, size).slice();
    },
  };
}
"""

# The talk played to it: each message as it came, the files it asks for, and at the plan's
# moments a frame: the SHA-256 of its pixels in RGB, and where the plan has the renderer's
# picture of that moment, how many of its pixels are others and how far off all are in sum.
PLAY = """
async ([plan, lines]) => {
  const two = (byte) => byte.toString(16).padStart(2, "0");
  const hex = (data) => [...new Uint8Array(data)].map(two).join("");
  const out = { frames: [], apart: [], asked: [], due: [], sizes: new Set() };
  async function pixels(path) {
    const picture = await createImageBitmap(await (await fetch("/" + path)).blob());
    const canvas = new OffscreenCanvas(picture.width, picture.height);
    canvas.getContext("2d").drawImage(picture, 0, 0);
    return canvas.getContext("2d").getImageData(0, 0, picture.width, picture.height).data;
  }
  let at = 0;
  out.before = window.phone.frame(0);
  out.said = window.phone.said();
  for (const step of plan.steps) {
    for (const line of lines.slice(at, at + step.lines)) {
      let missing = window.phone.line(line, step.now);
      for (let rounds = 0; missing.length && rounds < 60; rounds++) {
        const name = missing[0];
        out.asked.push(name);
        if (!plan.files[name]) throw new Error("no file " + name);
        const answer = await fetch("/" + plan.files[name]);
        missing = window.phone.file(name, new Uint8Array(await answer.arrayBuffer()));
      }
    }
    at += step.lines;
    for (const { now, picture } of step.frames) {
      const rgba = window.phone.frame(now);
      if (!rgba) throw new Error("no frame at " + now + ": " + window.phone.said());
      const rgb = new Uint8Array((rgba.length / 4) * 3);
      for (let i = 0, j = 0; i < rgba.length; i += 4) {
        rgb[j++] = rgba[i];
        rgb[j++] = rgba[i + 1];
        rgb[j++] = rgba[i + 2];
      }
      out.frames.push(hex(await crypto.subtle.digest("SHA-256", rgb)));
      if (picture) {
        const wanted = await pixels(picture);
        let others = 0, sum = 0;
        for (let i = 0; i < rgba.length; i += 4) {
          const off = [0, 1, 2].map((c) => Math.abs(rgba[i + c] - wanted[i + c]));
          others += Math.max(...off) > 0;
          sum += off[0] + off[1] + off[2];
        }
        out.apart.push([others / (rgba.length / 4), sum / ((rgba.length / 4) * 3)]);
      }
      out.due.push(window.phone.x.lp_due());
      out.sizes.add(window.phone.x.lp_width() + "x" + window.phone.x.lp_height());
    }
  }
  out.sizes = [...out.sizes];
  out.warnings = window.phone.x.lp_warnings() ? null : JSON.parse(window.phone.said());
  out.written = window.phone.written;
  return out;
}
"""


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):  # (the test's output is the test's)
        pass


@pytest.fixture(scope="module")
def page():
    """A page of this machine's with the program started on it, the repository beside it."""
    handler = functools.partial(Quiet, directory=str(ROOT))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}/"
    with playwright.sync_playwright() as p:
        try:
            browser = p.chromium.launch()
        except Exception as exc:  # browser not installed
            pytest.skip(f"chromium not available: {exc}")
        page = browser.new_page()
        page.goto(base + "tests/data/phone_talk/plan.json")
        page.add_script_tag(url=base + "site/live/panel.js")
        yield page
        browser.close()
    server.shutdown()


def test_the_program_draws_the_talk_as_the_app_s_renderer_drew_it(page):
    """A theme with its histories, readings that grew by messages, a message over it, a
    transition to another theme and that theme after it. What the program asks for is what it
    needs and has not got, once.

    The same pixels but for a handful: sine, power and exponential come from another C library
    in WebAssembly (musl's) than on this computer (glibc's), and their last bits differ now
    and then. Where a value lies on the edge of rounding, a glow is one level off there, or a
    piece of a graph's line one pixel (at most 212 of a million pixels when this was written).
    A frame without such an edge is the same to the bit."""
    plan = json.loads((TALK / "plan.json").read_text(encoding="utf-8"))
    lines = (TALK / "talk.jsonl").read_text(encoding="utf-8").splitlines()
    page.evaluate(PROGRAM)
    played = page.evaluate(PLAY, [plan, lines])
    # nothing to show before anything was told, and no fault
    assert played["before"] is None and played["said"] == ""
    wanted = [frame["sha256"] for step in plan["steps"] for frame in step["frames"]]
    assert len(played["frames"]) == len(wanted) and len(played["apart"]) == 3
    for others, mean in played["apart"]:
        assert others < 0.001 and mean < 0.05, played["apart"]
    # (the second theme shows nothing that lies on such an edge)
    assert played["frames"][-1] == wanted[-1]
    assert len(set(played["frames"])) == len(wanted)  # all of them move
    assert sorted(played["asked"]) == sorted(plan["files"])
    assert played["sizes"] == ["1488x688"]
    assert played["warnings"] == [] and played["written"] == []
    # something moves in both themes: the next frame at once
    assert max(played["due"]) <= 0.5


# The talk's theme with a video under it: what the frames are to it (lp_over) and how many of
# their pixels are clear, before the video, with it, with the talk's message over it, after it.
OVER = """
async ([plan, lines]) => {
  const kinds = lines.map((line) => JSON.parse(line).t);
  const notice = lines[kinds.indexOf("notice")];
  for (const line of lines.slice(0, plan.steps[0].lines)) {
    let missing = window.phone.line(line, 0);
    while (missing.length) {
      const answer = await fetch("/" + plan.files[missing[0]]);
      missing = window.phone.file(missing[0], new Uint8Array(await answer.arrayBuffer()));
    }
  }
  const out = [];
  function look(now) {
    const rgba = window.phone.frame(now);
    let clear = 0;
    for (let i = 3; i < rgba.length; i += 4) clear += rgba[i] === 0;
    out.push([window.phone.x.lp_over(), clear / (rgba.length / 4), rgba[3]]);
  }
  look(1);
  window.phone.line('{"t":"video","on":true}', 1.1);
  look(1.1);
  window.phone.line(JSON.stringify({ ...JSON.parse(notice), at: 1.2 }), 1.2);
  look(1.24);
  look(1.5);
  look(4);
  window.phone.line('{"t":"video","on":false}', 4.1);
  look(4.1);
  return out;
}
"""


def test_over_a_video_the_program_draws_the_message_alone(page):
    plan = json.loads((TALK / "plan.json").read_text(encoding="utf-8"))
    lines = (TALK / "talk.jsonl").read_text(encoding="utf-8").splitlines()
    page.evaluate(PROGRAM)
    before, video, comes, message, gone, after = page.evaluate(OVER, [plan, lines])
    assert before == after == [0, 0, 255]
    assert video == gone == [2, 1, 0]
    # (the first pixel is clear in all of them: by that the page knows them)
    assert [frame[0] for frame in (comes, message)] == [1, 1]
    assert 0.5 < message[1] < 1 and message[2] == comes[2] == 0
