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
/** the buffer of the last frame, back from the page */
let spare = null;

// -- how often ------------------------------------------------------------------------------------

let rate = 2;
let costs = [];
let settled = false;
let roomSince = 0;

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
    rate = RATES.findIndex((each) => cost * each <= ROOM);
    if (rate < 0) rate = RATES.length - 1;
    settled = true;
    roomSince = now;
    return;
  }
  while (rate < RATES.length - 1 && cost * RATES[rate] > MOST) {
    rate += 1;
    roomSince = now;
  }
  if (!rate || cost * RATES[rate - 1] > ROOM) roomSince = now;
  else if (now - roomSince > CALM) {
    rate -= 1;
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
  program = early = null;
  clearTimeout(timer);
  postMessage({ failed: String((error && error.message) || error) });
}

// -- what the page says ---------------------------------------------------------------------------------

function take(data) {
  if (data.line !== undefined) {
    const needs = program.live(data.line, performance.now() / 1000);
    if (needs.length) postMessage({ needs });
    plan();
  } else if (data.file) {
    program.file(data.file, new Uint8Array(data.bytes));
    plan();
  }
}

onmessage = async ({ data }) => {
  try {
    if (data.start) {
      const opened = await openProgram(data.start);
      program = opened;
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
