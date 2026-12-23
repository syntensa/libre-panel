// The phone's panel, off the page's thread: the program draws, and this decides when. A frame
// is drawn only while the page is seen and only when one is due (a clock's second, a bar that
// glides, a reading that came); and only as often as this phone manages with half of its time
// left over, which its battery and its warmth are thankful for.
"use strict";

importScripts("wasi.js", "program.js");

/** Frames a second to choose from. */
const RATES = [30, 25, 20, 15, 10];
/** The time of a second drawing may take, and where there is room for the next rate up. */
const MOST = 500, ROOM = 400;
/** So many frames tell what one costs; for so long there must be room before the rate goes up. */
const FRAMES = 15, CALM = 5000;

let program = null;
/** what comes before the program is ready (null: it is, or it stopped) */
let early = [];
let hidden = false;
let timer = 0;
/** a frame is with the page: the next one waits for it, so that none queues up */
let drawing = false;
let last = -Infinity;
/** what the page shows is to a video under it (Program's `over`; null: it has no frame yet) */
let shown = null;
/** the buffer of the last frame, back from the page */
let spare = null;
/** the files the page was asked for that neither came nor were given up */
const asked = new Set();

// -- how often ------------------------------------------------------------------------------------

let rate = 2;
let costs = [];
let settled = false;
let roomSince = 0;

/** The rate from now on, which the program is told as well: what glides goes by it. */
function pace(next) {
  rate = next;
  if (program) program.fps(RATES[rate]);
}

const middle = (numbers) => [...numbers].sort((a, b) => a - b)[numbers.length >> 1] || 0;

/** A frame took `ms`, its drawing and the page's part together. The middle of the last ones
 * counts: the first frame of a theme takes many times as long as those after it. */
function measured(ms, now) {
  costs.push(ms);
  if (costs.length > FRAMES) costs.shift();
  if (costs.length < FRAMES) return;
  const cost = middle(costs);
  if (!settled) {
    // (the first time: at once to what fits)
    const fits = RATES.findIndex((each) => cost * each <= ROOM);
    pace(fits < 0 ? RATES.length - 1 : fits);
    settled = true;
    roomSince = now;
    return;
  }
  while (rate < RATES.length - 1 && cost * RATES[rate] > MOST) {
    pace(rate + 1);
    roomSince = now;
  }
  if (!rate || cost * RATES[rate - 1] > ROOM) roomSince = now;
  else if (now - roomSince > CALM) {
    pace(rate - 1);
    roomSince = now;
  }
}

// -- when ---------------------------------------------------------------------------------------------

/** The next frame at its time: when the program says it is worth one, no sooner than the rate. */
function plan() {
  clearTimeout(timer);
  if (hidden || drawing || !program) return;
  const now = performance.now();
  const due = Math.min(Math.max(program.due(), 0), 60) * 1000;
  timer = setTimeout(step, Math.max(now + due, last + 1000 / RATES[rate]) - now);
}

function step() {
  if (hidden || drawing || !program) return;
  try {
    const now = performance.now();
    const local = Date.now() - new Date().getTimezoneOffset() * 60000;
    const frame = program.frame(now / 1000, local);
    if (!frame) return; // (nothing to show yet: the next message asks again)
    last = now;
    // (the very picture the page has: not copied and put there once more)
    const over = program.over();
    if (over === shown && !program.changed()) return plan();
    shown = over;
    const { width, height, pixels } = frame;
    if (!spare || spare.byteLength !== pixels.length) spare = new ArrayBuffer(pixels.length);
    new Uint8Array(spare).set(pixels);
    drawing = performance.now() - now;
    postMessage({ frame: spare, width, height }, [spare]);
    spare = null;
  } catch (error) {
    failed(error);
  }
}

function failed(error) {
  program = early = shown = null;
  clearTimeout(timer);
  postMessage({ failed: String((error && error.message) || error) });
}

// -- what the page says ---------------------------------------------------------------------------------

/** What the program misses, asked of the page: each file once. */
function bring(missing) {
  const needs = missing.filter((name) => !asked.has(name));
  if (!needs.length) return;
  needs.forEach((name) => asked.add(name));
  postMessage({ needs });
}

function take(data) {
  if (data.line !== undefined) {
    bring(program.live(data.line, performance.now() / 1000));
    plan();
  } else if (data.file) {
    asked.delete(data.file);
    bring(program.file(data.file, new Uint8Array(data.bytes)));
    plan();
  } else if (data.missed) {
    asked.delete(data.missed); // (asked for again with the next message, if it still counts)
  }
}

onmessage = async ({ data }) => {
  try {
    if (data.start) {
      const opened = await openProgram(data.start);
      program = opened;
      pace(rate);
      const first = early;
      early = null;
      first.forEach(take);
    } else if (data.drawn !== undefined) {
      if (drawing !== false) measured(drawing + data.drawn, performance.now());
      drawing = false;
      spare = data.frame;
      if (program) plan();
    } else if (data.hidden !== undefined) {
      hidden = data.hidden;
      if (program) plan();
    } else if (program) {
      take(data);
    } else if (early) {
      early.push(data);
    }
  } catch (error) {
    failed(error);
  }
};

setInterval(() => {
  if (!program || hidden) return;
  try {
    postMessage({ stats: { fps: RATES[rate], frame_ms: middle(costs), warnings: program.warnings() } });
  } catch (error) {
    failed(error);
  }
}, 5000);
