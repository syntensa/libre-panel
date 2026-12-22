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

  given([encoder.encode(JSON.stringify(options))], x.lp_live_start);
  return {
    /// A message of the PC's; the files (by their SHA-256) that are missing before it counts.
    live(line, now) {
      given([encoder.encode(line)], (ptr, length) => x.lp_live(ptr, length, now));
      const missing = said();
      return missing ? JSON.parse(missing) : [];
    },
    file(name, data) {
      given([encoder.encode(name), data], x.lp_file);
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
    /// What went wrong while the theme drew, each once.
    warnings: () => (x.lp_warnings && !x.lp_warnings() ? JSON.parse(said()) : []),
  };
}
