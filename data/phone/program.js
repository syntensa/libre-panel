// Libre Panel's program for browsers as the phone's page uses it: each of its exports as a
// function (rust/web: texts and files are put into its memory, answers read out of it).
"use strict";

async function openProgram(options) {
  const x = await programExports();
  const encoder = new TextEncoder(), decoder = new TextDecoder();
  const bytes = (ptr, length) => new Uint8Array(x.memory.buffer, ptr, length);
  const said = () => decoder.decode(bytes(x.lp_said(), x.lp_said_len()));

  /// `call` with these pieces of memory, each as its place and its length.
  function given(pieces, call) {
    const places = pieces.map((piece) => {
      const ptr = x.lp_alloc(piece.length);
      bytes(ptr, piece.length).set(piece);
      return ptr;
    });
    const failed = call(...pieces.flatMap((piece, n) => [places[n], piece.length]));
    pieces.forEach((piece, n) => x.lp_free(places[n], piece.length));
    if (failed) throw new Error(said());
  }

  /// The files (by their names) that are missing before all that was told holds.
  const missing = () => JSON.parse(said() || "[]");

  given([encoder.encode(JSON.stringify(options))], x.lp_live_start);
  return {
    /// A message of the PC's; the files still missing.
    live(line, now) {
      given([encoder.encode(line)], (ptr, length) => x.lp_live(ptr, length, now));
      return missing();
    },
    /// A file that was missing; those that still are (it may name others).
    file(name, data) {
      given([encoder.encode(name), data], x.lp_file);
      return missing();
    },
    /// The frame at `now` (seconds), its RGBA pixels in the program's memory, for at once; null
    /// while there is nothing to show.
    frame(now, localMs) {
      const ptr = x.lp_frame(now, localMs);
      if (!ptr) {
        const why = said();
        if (why) throw new Error(why);
        return null;
      }
      const width = x.lp_width(), height = x.lp_height();
      return { width, height, pixels: bytes(ptr, width * height * 4) };
    },
    /// Seconds until the next frame is worth drawing.
    due: () => x.lp_due(),
    /// Whether the last frame is another than the one before it.
    changed: () => !!x.lp_changed(),
    /// What the last frame is to a video under it: 0 there is none, 1 it lies over one, 2 one
    /// shows and nothing lies over it.
    over: () => x.lp_over(),
    /// How many frames a second this phone draws.
    fps: (rate) => x.lp_fps(rate),
    /// What went wrong while the theme drew, each once.
    warnings: () => (x.lp_warnings && !x.lp_warnings() ? JSON.parse(said()) : []),
  };
}
