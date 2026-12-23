// A stand-in for Libre Panel's program for browsers (panel.wasm.gz): the same exports, in a few
// lines, for the tests of the phone's page (phone_pc.py puts it in the place of wasi.js).
//
// It draws one colour with a bar that moves: a `look` names the frame's size, its colour, the
// files it needs, whether it moves ("moves") and what a frame costs ("cost", milliseconds of
// work); `readings` may name another colour. What it was told and given is in its warnings,
// which the page tells the PC.
"use strict";

async function programExports() {
  const memory = { buffer: new ArrayBuffer(64 * 1024 * 1024) };
  const encoder = new TextEncoder(), decoder = new TextDecoder();
  const files = new Set();
  const heard = [];
  let top = 1024, saidAt = 0, saidLength = 0;
  let shown = null, wanted = null, frames = 0, size = [0, 0], drawn = true;
  // (what makes the picture, as text: another text, another picture)
  let picture = "", changed = false;
  const text = (ptr, length) => decoder.decode(new Uint8Array(memory.buffer, ptr, length));
  function say(value) {
    const bytes = encoder.encode(value);
    saidAt = 512 * 1024;
    saidLength = bytes.length;
    new Uint8Array(memory.buffer, saidAt, bytes.length).set(bytes);
  }
  const missing = () => (wanted ? wanted.files.filter((name) => !files.has(name)) : []);
  function settle() {
    if (!wanted || missing().length) return;
    shown = wanted;
    wanted = null;
    drawn = false;
  }
  return {
    memory,
    lp_alloc(length) {
      const at = top;
      top += Math.ceil(length / 8) * 8;
      if (top > 500 * 1024) top = 1024;
      return top === 1024 ? 1024 : at;
    },
    lp_free() {},
    lp_said: () => saidAt,
    lp_said_len: () => saidLength,
    lp_live_start(ptr, length) {
      heard.push("start " + JSON.parse(text(ptr, length)).language);
      say("");
      return 0;
    },
    lp_live(ptr, length) {
      const told = JSON.parse(text(ptr, length));
      heard.push(told.t === "light" ? "light " + told.brightness : told.t);
      if (told.t === "trap") throw new Error("unreachable");
      if (told.t === "look") wanted = { files: [], colour: [0, 0, 0], moves: false, cost: 0, ...told };
      // (over a stream: nothing but what is clear)
      if (told.t === "video" && shown) {
        shown.clear = told.on;
        drawn = false;
      }
      if (told.t === "readings" && shown) {
        Object.assign(shown, told);
        drawn = false;
      }
      settle();
      say(JSON.stringify(missing()));
      return 0;
    },
    lp_file(shaPtr, shaLength, ptr, length) {
      const name = text(shaPtr, shaLength);
      heard.push("file " + text(ptr, Math.min(length, 20)));
      files.add(name);
      settle();
      say(JSON.stringify(missing()));
      return 0;
    },
    lp_frame(now) {
      say("");
      if (!shown) return 0;
      const until = performance.now() + shown.cost;
      while (performance.now() < until);
      const { width, height } = shown;
      size = [width, height];
      const at = 1024 * 1024;
      const pixels = new Uint32Array(memory.buffer, at, width * height);
      const [r, g, b] = shown.colour;
      pixels.fill(((255 << 24) | (b << 16) | (g << 8) | r) >>> 0);
      if (shown.edge) pixels.fill(0xff000000 + shown.edge, 0, width);
      if (shown.clear) pixels.fill(0);
      const bar = Math.floor((now * 100) % (width - 40)) + 10;
      for (let y = height >> 2; y < height >> 1; y++) pixels.fill(0xffd6e62e, y * width + bar, y * width + bar + 20);
      const { colour, edge, clear } = shown;
      const before = picture;
      picture = JSON.stringify([size, colour, edge, clear, bar]);
      changed = picture !== before;
      drawn = true;
      frames += 1;
      return at;
    },
    lp_width: () => size[0],
    lp_height: () => size[1],
    lp_changed: () => Number(changed),
    lp_over: () => (shown && shown.clear ? 1 : 0),
    lp_fps(fps) {
      heard.push("fps " + fps);
    },
    lp_due: () => (shown && (shown.moves || !drawn) ? 0 : 60),
    lp_warnings() {
      say(JSON.stringify([...heard.splice(0), "frames " + frames]));
      return 0;
    },
  };
}
