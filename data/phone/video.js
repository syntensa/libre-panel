// The computer's own pictures on a phone that is a panel: a monitor, a window, the Player's
// videos, as the stream of `GET /video` (rust/app/src/phone_video.rs has its format).
//
// Everything here is for one thing, that a picture is seen as soon as it is there. Nothing is
// kept in hand, and the PC hears which picture was shown (`POST /video`): it makes the next one
// only when nearly all of those before it were. So a phone that is slow, or a network that is,
// gets fewer pictures, not late ones.
//
// Two ways to show it, the better one first:
// - WebCodecs (VideoDecoder), onto a canvas: what goes in comes out at once. Browsers have it
//   only on pages they call secure: Libre Panel's app for Android, not a page over http.
// - Media Source Extensions, a <video> that is fed (Managed Media Source on an iPhone): the
//   pictures go into it as pieces of an MP4 file written here. A player wants to have some of a
//   film in hand before it plays; Pieces tells how it is kept from that.
// A browser with neither says so (`failed`), and the PC sends single pictures.

/** Asked for again after the stream ended by itself, in milliseconds. */
const PAUSES = [150, 500, 1500, 3000];
/** A picture that came and is not on the screen after so long: this player holds it back. */
const HELD_BACK = 700;
/** The same for a film, whose player is helped along first (Pieces.missed), which on a slow
 * device takes half a second. */
const HELD_BACK_FILM = 2500;
/** What is asked for: as it is best, then less, where this device's decoder fails at it. */
const WISHES = [
  { fps: 60, most: 1920 },
  { fps: 30, most: 1920 },
  { fps: 30, most: 1280 },
];
/** So long a wish has to do before the device is trusted with it. */
const PROVEN = 10000;

/**
 * The stream, shown in `place`: `shown` is called once, with its first picture there, `failed`
 * where this browser cannot show it. `watch` hears of every picture shown (its number, and by
 * performance.now() and the PC's clock when it was captured, came and was shown).
 */
export async function open({ place, url, headers, shown, failed, watch }) {
  // (each way with each wish, the best first)
  const ways = await waysHere();
  const tries = ways.flatMap((way) => WISHES.map((wish) => ({ way, wish })));
  let closed = false;
  let player = null;
  let abort = null;
  let begun = false;
  let at = 0;
  let wake = () => {};

  const seen = said(url, headers);
  const drew = (picture) => {
    if (closed) return;
    // (a page nobody sees shows nothing: the PC waits, then stops)
    if (!document.hidden) seen(picture);
    if (!begun) {
      begun = true;
      shown();
    }
    watch?.({ ...picture, data: null, bytes: picture.data.length, shown: performance.now() });
  };
  const pause = (ms) =>
    new Promise((done) => {
      const timer = setTimeout(done, ms);
      wake = () => {
        clearTimeout(timer);
        done();
      };
    });
  const looks = () => !document.hidden && wake();

  async function goes() {
    let ended = 0;
    while (!closed) {
      if (document.hidden) {
        await pause(3000);
        continue;
      }
      const began = performance.now();
      let broke = false;
      abort = new AbortController();
      const mine = abort;
      const { way, wish } = tries[at];
      try {
        const next = new way(place, drew, (why) => {
          if (broke) return;
          console.warn(`the stream's player: ${why}`);
          broke = true;
          mine.abort();
        });
        const before = player;
        player = next;
        next.takesOver(before);
        await pictures(url, headers, asked(place, wish, way), mine.signal, (picture) => {
          try {
            next.picture(picture);
          } catch (error) {
            next.broke(error.message);
          }
        });
      } catch (error) {
        // (the network, or the end of it asked for here)
      }
      mine.abort();
      const lasted = performance.now() - began;
      if (closed) return;
      if (broke && lasted < PROVEN) {
        at += 1;
        if (at >= tries.length) {
          close();
          failed();
          return;
        }
      }
      ended = lasted > PROVEN ? 0 : ended + 1;
      await pause(PAUSES[Math.min(ended, PAUSES.length - 1)]);
    }
  }

  function close() {
    closed = true;
    document.removeEventListener("visibilitychange", looks);
    abort?.abort();
    player?.close();
    wake();
  }

  if (!tries.length) {
    failed();
    return { close: () => {} };
  }
  document.addEventListener("visibilitychange", looks);
  goes();
  return { close };
}

/** The ways this browser has, the best first. */
async function waysHere() {
  const ways = [];
  try {
    const config = { codec: "avc1.42e028", codedWidth: 1280, codedHeight: 800, optimizeForLatency: true };
    if (globalThis.VideoDecoder && (await VideoDecoder.isConfigSupported(config)).supported) ways.push(Decoded);
  } catch (error) {
    // (one that does not know the question)
  }
  const Source = globalThis.ManagedMediaSource || globalThis.MediaSource;
  if (Source?.isTypeSupported('video/mp4; codecs="avc1.42e028"')) ways.push(Pieces);
  return ways;
}

/** The query of `GET /video`: the room there is in this device's own pixels, and how it plays. */
function asked(place, { fps, most }, way) {
  const { width, height } = place.getBoundingClientRect();
  const ratio = window.devicePixelRatio || 1;
  const room = [width || innerWidth, height || innerHeight].map((side) => Math.round(side * ratio));
  const scale = Math.min(1, most / Math.max(...room));
  const [w, h] = room.map((side) => Math.round(side * scale));
  return new URLSearchParams({ width: w, height: h, fps, ...(way === Pieces ? { way: "file" } : {}) });
}

/** Says which picture was shown last, how long ago it had come and how long it then took: one
 * word at a time, the newest picture with the next. */
function said(url, headers) {
  let newest = null;
  let busy = false;
  const tell = async () => {
    busy = true;
    while (newest) {
      const { number, came, took } = newest;
      newest = null;
      const word = { seen: number, since: Math.round(performance.now() - came), took: Math.round(took) };
      try {
        await fetch(url, {
          method: "POST",
          headers: { ...headers, "Content-Type": "application/json" },
          body: JSON.stringify(word),
        });
      } catch (error) {
        // (the stream itself will find out)
      }
    }
    busy = false;
  };
  return ({ number, came }) => {
    newest = { number, came, took: performance.now() - came };
    if (!busy) tell();
  };
}

/** The pictures of an answer of `GET /video`, each to `take` as soon as it is whole. */
async function pictures(url, headers, query, signal, take) {
  const answer = await fetch(`${url}?${query}`, { headers, signal, cache: "no-store" });
  if (!answer.ok) throw new Error(`the stream: ${answer.status}`);
  const reader = answer.body.getReader();
  let held = [];
  let have = 0;
  /** `n` bytes in one piece, waited for. */
  const bytes = async (n) => {
    while (have < n) {
      const { done, value } = await reader.read();
      if (done) throw new Error("the stream ended");
      held.push(value);
      have += value.length;
    }
    let first = held[0];
    if (first.length < n) {
      first = new Uint8Array(have);
      let at = 0;
      for (const piece of held) {
        first.set(piece, at);
        at += piece.length;
      }
      held = [first];
    }
    held[0] = first.subarray(n);
    if (!held[0].length) held.shift();
    have -= n;
    return first.subarray(0, n);
  };
  const view = async (n) => {
    const at = await bytes(n);
    return new DataView(at.buffer, at.byteOffset, n);
  };
  const mark = String.fromCharCode(...(await bytes(4)));
  if (mark !== "LPV1") throw new Error("not a stream of Libre Panel's");
  let size = null;
  for (;;) {
    const head = await view(20);
    const what = head.getUint8(16);
    const number = head.getUint32(4, true);
    const captured = head.getUint32(8, true) + head.getUint32(12, true) * 2 ** 32;
    const length = head.getUint32(0, true);
    if (what & 2) {
      const told = await view(4);
      size = { width: told.getUint16(0, true), height: told.getUint16(2, true) };
    }
    const data = await bytes(length);
    take({ number, captured, key: Boolean(what & 1), even: Boolean(what & 4), size, data, came: performance.now() });
  }
}

// -- what a picture is made of --------------------------------------------------------------------

/** The NAL units of a picture (Annex B), each without its start code. */
export function units(data) {
  const found = [];
  let start = -1;
  let i = data.indexOf(1);
  while (i !== -1) {
    if (i >= 2 && !data[i - 1] && !data[i - 2]) {
      if (start >= 0) found.push(data.subarray(start, i - (data[i - 3] === 0 ? 3 : 2)));
      start = i + 1;
    }
    i = data.indexOf(1, i + 1);
  }
  if (start >= 0) found.push(data.subarray(start));
  return found;
}

const kind = (unit) => unit[0] & 31;
const SPS = 7;
const PPS = 8;

/** The codec as browsers name it, from a keyframe's SPS: avc1. and its profile, flags, level. */
export function codecOf(sps) {
  const hex = [...sps.subarray(1, 4)].map((byte) => byte.toString(16).padStart(2, "0"));
  return `avc1.${hex.join("")}`;
}

/** Lays `element`, `size` large, into `place`: as large as it goes, pixel for pixel where it
 * is as good as that already (a scaled letter is a soft one). */
function lay(element, place, size) {
  const { width, height } = place.getBoundingClientRect();
  const ratio = window.devicePixelRatio || 1;
  const [w, h] = [width * ratio, height * ratio];
  let scale = Math.min(w / size.width, h / size.height);
  if (scale > 1 && scale < 1.02) scale = 1;
  const [across, down] = [Math.round(size.width * scale), Math.round(size.height * scale)];
  Object.assign(element.style, {
    position: "absolute",
    width: `${across / ratio}px`,
    height: `${down / ratio}px`,
    left: `${Math.floor((w - across) / 2) / ratio}px`,
    top: `${Math.floor((h - down) / 2) / ratio}px`,
  });
}

/** What both ways to show it have in common: its element, laid out anew as the screen turns. */
class Shows {
  constructor(place, drew, broke, element, patience) {
    Object.assign(this, { place, drew, broke, element, patience, size: null, there: false, over: false, last: 0, late: 0 });
    this.turned = new ResizeObserver(() => this.size && lay(element, place, this.size));
    this.turned.observe(place);
  }

  /** A picture came: one that is not seen after a while is held back, and then this player is
   * no good for a screen (it would show the last letter typed with the next one). */
  came(picture) {
    this.newest = picture;
    this.late ||= setTimeout(() => this.isLate(picture), this.patience);
  }

  isLate(picture) {
    this.late = 0;
    if (this.over || this.last >= this.newest.number) return;
    if (this.last < picture.number && !document.hidden) return this.broke("it holds pictures back");
    const { newest } = this;
    const wait = Math.max(newest.came + this.patience - performance.now(), 50);
    this.late = setTimeout(() => this.isLate(newest), wait);
  }

  /** Picture `picture` is on the screen, and so all before it. */
  isShown(picture) {
    this.last = picture.number;
    this.appears(picture.size);
    this.drew(picture);
  }

  /** Another took this one's place, `before`: what it shows stays until this one shows. */
  takesOver(before) {
    this.before = before;
  }

  /** A picture of `size` is there: with the first one the element goes into the page, and what
   * was there before out of it. */
  appears(size) {
    if (size !== this.size) {
      this.size = size;
      lay(this.element, this.place, size);
    }
    if (this.there) return;
    this.there = true;
    if (!this.element.isConnected) this.place.append(this.element);
    this.element.style.visibility = "";
    this.before?.close();
    this.before = null;
  }

  close() {
    this.over = true;
    clearTimeout(this.late);
    this.turned.disconnect();
    this.before?.close();
    this.element.remove();
  }
}

// -- WebCodecs --------------------------------------------------------------------------------------

/** Each picture through the browser's decoder onto a canvas, at once. */
class Decoded extends Shows {
  constructor(place, drew, broke) {
    super(place, drew, broke, document.createElement("canvas"), HELD_BACK);
    this.paint = this.element.getContext("2d", { alpha: false, desynchronized: true });
    this.under = new Map();
    this.evenly = new Evenly((frame, picture) => this.draw(frame, picture));
    this.decoder = new VideoDecoder({
      output: (frame) => this.out(frame),
      error: (error) => this.over || broke(error.message),
    });
  }

  picture(picture) {
    if (this.over) return;
    if (picture.key) {
      const sps = units(picture.data).find((unit) => kind(unit) === SPS);
      const { width, height } = picture.size;
      this.decoder.configure({ codec: codecOf(sps), codedWidth: width, codedHeight: height, optimizeForLatency: true });
    } else if (this.decoder.state !== "configured") {
      return;
    }
    this.under.set(picture.number, picture);
    this.came(picture);
    const { number: timestamp, data } = picture;
    this.decoder.decode(new EncodedVideoChunk({ type: picture.key ? "key" : "delta", timestamp, data }));
  }

  out(frame) {
    const picture = this.under.get(frame.timestamp);
    this.under.delete(frame.timestamp);
    if (this.over || !picture) return frame.close();
    if (picture.even && this.last) this.evenly.take(frame, picture);
    else this.draw(frame, picture);
    // (one that waits for its time was dealt with too: the PC is not to wait with it)
    this.isShown(picture);
  }

  draw(frame, picture) {
    const { width, height } = picture.size;
    const { element } = this;
    if (element.width !== width || element.height !== height) {
      element.width = width;
      element.height = height;
    }
    this.paint.drawImage(frame, 0, 0, width, height);
    frame.close();
    this.appears(picture.size);
  }

  close() {
    if (this.over) return;
    super.close();
    this.evenly.close();
    if (this.decoder.state !== "closed") this.decoder.close();
  }
}

/** A video's pictures, shown as evenly as they were made rather than as the network brings
 * them: each a little after it came, by the PC's clock. */
class Evenly {
  constructor(draw) {
    Object.assign(this, { draw, waiting: [], ahead: null, asked: 0 });
  }

  take(frame, picture) {
    const made = picture.captured / 1000;
    // (how far this clock is from the PC's, by the picture that was quickest)
    const apart = picture.came - made;
    this.ahead = this.ahead === null ? apart : Math.min(this.ahead + 0.05, apart);
    this.waiting.push({ frame, picture, at: made + this.ahead + 50 });
    this.asked ||= requestAnimationFrame(() => this.show());
  }

  show() {
    this.asked = 0;
    const now = performance.now();
    let due = null;
    // (the newest whose time has come; those before it are over)
    while (this.waiting.length && (this.waiting[0].at <= now + 4 || this.waiting.length > 6)) {
      due?.frame.close();
      due = this.waiting.shift();
    }
    if (due) this.draw(due.frame, due.picture);
    if (this.waiting.length) this.asked = requestAnimationFrame(() => this.show());
  }

  close() {
    cancelAnimationFrame(this.asked);
    for (const { frame } of this.waiting) frame.close();
    this.waiting = [];
  }
}

// -- Media Source Extensions ------------------------------------------------------------------------

/** The film's clock: so many ticks a second. */
const TICKS = 90000;
/** How long a picture lasts in the film, in ticks: as long as a screen shows one. Shorter ones
 * are passed over where several come close together, and that way the last of them too. */
const LASTS = TICKS / 60;
/** The longest it gets where that is too short for the device (Pieces.missed), in ticks. */
const LASTS_LONG = TICKS / 10;
/** So long after it was given a picture the player has to show it, in milliseconds. */
const MISSED = 100;

/** Each picture as a piece of an MP4 file into a <video>.
 *
 * A film's pictures each have their time, and a player that has none for the next moment stops
 * and waits. That is used here: the film is made of the pictures alone, each for a moment only
 * (`LASTS`), one right after the other, however long nothing changed on the screen. So the
 * player is always at the film's end, waiting, and shows the next picture as soon as it has it.
 * It falls behind by a few pictures at most: the PC waits until they were seen. (Playing faster
 * to catch up made it hold back the last picture of all now and then; going to the end at once
 * would have it decode everything since the last keyframe.)
 *
 * On a slower device a picture's moment can be over before it is decoded: the player's clock goes
 * on as soon as it has it, stops at the film's end, and the picture is passed over without having
 * been shown (Android's emulators do so with every fourth). Then the player goes to that picture,
 * and those after it last longer, so that it does not happen again: `missed`.
 *
 * A player lets go of what it has shown only as far as the last keyframe: asked for more, it
 * throws away all of the film, and what comes after it too. So the PC, told that this is a film
 * (`way=file`), sends a keyframe once enough came after the last, and as it is shown all before
 * it goes. */
class Pieces extends Shows {
  constructor(place, drew, broke) {
    const video = document.createElement("video");
    super(place, drew, broke, video, HELD_BACK_FILM);
    Object.assign(video, { muted: true, playsInline: true, disableRemotePlayback: true, autoplay: true });
    video.style.objectFit = "fill";
    this.waiting = [];
    this.under = [];
    this.time = 0;
    this.lasts = LASTS;
    this.pieces = 0;
    this.old = 0; // (what is before this time of the film is not needed any more)
    const Source = globalThis.ManagedMediaSource || globalThis.MediaSource;
    this.source = new Source();
    this.source.addEventListener("sourceopen", () => this.feed(), { once: true });
    video.addEventListener("error", () => this.over || broke(video.error?.message || "the player failed"));
    this.address = URL.createObjectURL(this.source);
    video.src = this.address;
    // (hidden, but in the page: a player outside of it draws nothing)
    video.style.visibility = "hidden";
    place.append(video);
    video.play().catch(() => {}); // (muted: allowed everywhere; where not, nothing is shown)
    this.watches();
  }

  picture(picture) {
    this.waiting.push(picture);
    this.came(picture);
    this.feed();
  }

  /** What came, into the player: as many pieces at once as wait. */
  feed() {
    if (this.over || this.source.readyState !== "open" || this.buffer?.updating || !this.waiting.length) return;
    const parts = [];
    try {
      for (const picture of this.waiting) {
        const found = units(picture.data);
        if (picture.key) {
          const sps = found.find((unit) => kind(unit) === SPS);
          const pps = found.find((unit) => kind(unit) === PPS);
          const type = `video/mp4; codecs="${codecOf(sps)}"`;
          if (!this.buffer) {
            this.buffer = this.source.addSourceBuffer(type);
            this.buffer.addEventListener("updateend", () => this.fed());
          }
          parts.push(beginning(picture.size, sps, pps));
        }
        const nals = found.filter((unit) => kind(unit) !== SPS && kind(unit) !== PPS);
        parts.push(piece(++this.pieces, this.time, this.lasts, picture.key, nals));
        this.under.push({ picture, time: this.time / TICKS });
        this.time += this.lasts;
      }
      this.waiting.length = 0;
      this.buffer.appendBuffer(joined(parts));
    } catch (error) {
      this.broke(error.message);
    }
  }

  fed() {
    if (this.over) return;
    const { element: video, buffer, old } = this;
    clearTimeout(this.waits);
    this.waits = setTimeout(() => this.missed(), MISSED);
    if (this.waiting.length) return this.feed();
    if (video.paused) video.play().catch(() => {});
    if (!old || video.currentTime <= old) return;
    this.old = 0;
    buffer.remove(0, old);
  }

  /** The newest picture is not on the screen, though the player had it for a while. */
  missed() {
    const { element: video, under } = this;
    if (this.over || !under.length || document.hidden) return;
    const { time } = under[under.length - 1];
    // (its first picture is on its way, or it is going to one already; or it is still playing)
    if (!this.last || video.seeking || video.currentTime < time) {
      this.waits = setTimeout(() => this.missed(), MISSED);
      return;
    }
    this.lasts = Math.min(this.lasts * 3, LASTS_LONG);
    video.currentTime = time + 0.001;
  }

  /** Hears of the pictures the player has shown. (It does not say it of every one, but always
   * of the last.) */
  watches() {
    const { element: video } = this;
    if (video.requestVideoFrameCallback) {
      const each = (now, { mediaTime }) => {
        this.at(mediaTime);
        if (!this.over) video.requestVideoFrameCallback(each);
      };
      video.requestVideoFrameCallback(each);
    } else {
      // (a film that waits at its end shows its last picture, and says a time before it)
      const each = () => {
        if (video.readyState >= 2) this.at(video.currentTime + (1.5 * this.lasts) / TICKS);
        if (!this.over) requestAnimationFrame(each);
      };
      requestAnimationFrame(each);
    }
  }

  /** The film shows its picture of `time`: that one and all before it were shown. */
  at(time) {
    if (this.over) return;
    let last = null;
    while (this.under.length && this.under[0].time <= time + 0.0005) {
      last = this.under.shift();
      // (a little before it: it stays itself)
      if (last.picture.key && last.time) this.old = last.time - 0.001;
    }
    if (last) this.isShown(last.picture);
  }

  close() {
    if (this.over) return;
    super.close();
    clearTimeout(this.waits);
    this.element.removeAttribute("src");
    this.element.load();
    URL.revokeObjectURL(this.address);
  }
}

function joined(parts) {
  const all = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return all;
}

const u16 = (n) => [(n >> 8) & 255, n & 255];
const u32 = (n) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
const u64 = (n) => [...u32(Math.floor(n / 2 ** 32)), ...u32(n % 2 ** 32)];
const letters = (text) => [...text].map((letter) => letter.charCodeAt(0));
const none = (n) => new Array(n).fill(0);

/** A box of an MP4 file: its length, its name, what is in it (numbers, or other boxes). */
function box(name, ...inside) {
  const parts = inside.map((part) => (part instanceof Uint8Array ? part : Uint8Array.from(part)));
  const length = 8 + parts.reduce((sum, part) => sum + part.length, 0);
  return joined([Uint8Array.from([...u32(length), ...letters(name)]), ...parts]);
}

const STRAIGHT = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000].flatMap(u32);

/** The beginning of a film of one track, its pictures to come in pieces, of no known length. */
export function beginning({ width, height }, sps, pps) {
  const avcC = box("avcC", [1, sps[1], sps[2], sps[3], 0xff, 0xe1, ...u16(sps.length)], sps, [1, ...u16(pps.length)], pps);
  // (BT.709 in limited range, as the SPS says too)
  const colr = box("colr", [...letters("nclx"), ...u16(1), ...u16(1), ...u16(1), 0]);
  const avc1 = box(
    "avc1",
    [...none(6), ...u16(1), ...none(16), ...u16(width), ...u16(height), ...u32(0x480000), ...u32(0x480000)],
    [...none(4), ...u16(1), ...none(32), ...u16(24), 0xff, 0xff],
    avcC,
    colr,
  );
  const table = box(
    "stbl",
    box("stsd", [...none(4), ...u32(1)], avc1),
    box("stts", none(8)),
    box("stsc", none(8)),
    box("stsz", none(12)),
    box("stco", none(8)),
  );
  const here = box("dinf", box("dref", [...none(4), ...u32(1)], box("url ", [0, 0, 0, 1])));
  const media = box(
    "mdia",
    box("mdhd", [...none(12), ...u32(TICKS), ...none(4), 0x55, 0xc4, 0, 0]),
    box("hdlr", [...none(8), ...letters("vide"), ...none(12), ...letters("video"), 0]),
    box("minf", box("vmhd", [0, 0, 0, 1, ...none(8)]), here, table),
  );
  const track = box(
    "trak",
    box(
      "tkhd",
      [0, 0, 0, 3, ...none(8), ...u32(1), ...none(8), ...none(16), ...STRAIGHT],
      [...u16(width), 0, 0, ...u16(height), 0, 0],
    ),
    media,
  );
  return joined([
    box("ftyp", [...letters("iso5"), ...u32(0x200), ...letters("iso5"), ...letters("iso6"), ...letters("mp41")]),
    box(
      "moov",
      box("mvhd", [...none(12), ...u32(TICKS), ...none(4), ...u32(0x10000), 1, 0, ...none(10), ...STRAIGHT, ...none(24), ...u32(2)]),
      track,
      box("mvex", box("trex", [...none(4), ...u32(1), ...u32(1), ...none(12)])),
    ),
  ]);
}

/** One picture of the film: number `n`, at `time` for `lasts` ticks. */
export function piece(n, time, lasts, key, nals) {
  const size = nals.reduce((sum, unit) => sum + 4 + unit.length, 0);
  // (a keyframe depends on nothing; any other on others)
  const flags = key ? 0x2000000 : 0x1010000;
  const moof = (offset) =>
    box(
      "moof",
      box("mfhd", [...none(4), ...u32(n)]),
      box(
        "traf",
        box("tfhd", [0, 2, 0, 0, ...u32(1)]),
        box("tfdt", [1, 0, 0, 0, ...u64(time)]),
        // (where its bytes are, and of the one picture its length in time, its bytes, its flags)
        box("trun", [0, 0, 7, 1, ...u32(1), ...u32(offset), ...u32(lasts), ...u32(size), ...u32(flags)]),
      ),
    );
  const head = moof(moof(0).length + 8);
  const parts = [head, Uint8Array.from([...u32(size + 8), ...letters("mdat")])];
  for (const unit of nals) parts.push(Uint8Array.from(u32(unit.length)), unit);
  return joined(parts);
}
