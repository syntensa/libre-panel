// What Libre Panel's program for browsers (panel.wasm.gz, rust/web) stands on: WebAssembly on
// WASI, as the website's live panel has it (site/live/panel.js, whose shim this is). It reads
// one file here, the time zone; everything else it needs it is given (program.js).
"use strict";

// -- a WASI (preview 1) for a program that only reads ---------------------------------------

function makeWasi(files, options) {
  options = options || {};
  const log = options.log || ((line) => console.log(line));
  const seen = options.opened || null;
  const ERR = { ok: 0, badf: 8, inval: 28, noent: 44, nosys: 52, notdir: 54 };
  const DIR = 3, FILE = 4, CHAR = 2;
  const dirs = new Map([["/", new Set()]]);
  /// A file's folders, from the top down to its own: what a listing and a stat find.
  function listed(path) {
    const parts = path.split("/").filter(Boolean);
    let at = "/";
    for (let i = 0; i < parts.length; i++) {
      dirs.get(at).add(parts[i]);
      at = at === "/" ? "/" + parts[i] : at + "/" + parts[i];
      if (i < parts.length - 1 && !dirs.has(at)) dirs.set(at, new Set());
    }
  }
  for (const path of files.keys()) listed(path);
  const open = new Map([[3, { path: "/", dir: true, pos: 0 }]]);
  const encoder = new TextEncoder(), decoder = new TextDecoder();
  let nextFd = 4;
  let memory = null;
  const view = () => new DataView(memory.buffer);
  const bytes = (ptr, len) => new Uint8Array(memory.buffer, ptr, len);
  const text = (ptr, len) => decoder.decode(bytes(ptr, len));
  const pending = { 1: "", 2: "" };

  function resolve(base, path) {
    const out = base === "/" ? [] : base.split("/").filter(Boolean);
    for (const part of path.split("/")) {
      if (!part || part === ".") continue;
      if (part === "..") out.pop();
      else out.push(part);
    }
    return "/" + out.join("/");
  }
  function stat(ptr, path) {
    const v = view();
    const isDir = dirs.has(path);
    const file = files.get(path);
    if (!isDir && !file) return ERR.noent;
    for (let i = 0; i < 64; i += 8) v.setBigUint64(ptr + i, 0n, true);
    v.setUint8(ptr + 16, isDir ? DIR : FILE);
    v.setBigUint64(ptr + 24, 1n, true);
    v.setBigUint64(ptr + 32, BigInt(isDir ? 0 : file.length), true);
    return ERR.ok;
  }
  const calls = {
    environ_sizes_get(count, size) {
      view().setUint32(count, 0, true);
      view().setUint32(size, 0, true);
      return ERR.ok;
    },
    environ_get() { return ERR.ok; },
    clock_time_get(id, precision, out) {
      const ms = id === 0 ? Date.now() : performance.now();
      view().setBigUint64(out, BigInt(Math.round(ms * 1e6)), true);
      return ERR.ok;
    },
    random_get(ptr, len) {
      const block = bytes(ptr, len);
      for (let i = 0; i < len; i += 65536) {
        crypto.getRandomValues(block.subarray(i, Math.min(len, i + 65536)));
      }
      return ERR.ok;
    },
    proc_exit(code) { throw new Error("the program stopped (" + code + ")"); },
    sched_yield() { return ERR.ok; },
    poll_oneoff(subs, events, count, done) {
      // (a wait: none here, the worker's own timer paces the frames)
      const v = view();
      for (let i = 0; i < count; i++) {
        const at = events + i * 32;
        v.setBigUint64(at, v.getBigUint64(subs + i * 48, true), true);
        v.setUint16(at + 8, 0, true);
        v.setUint8(at + 10, v.getUint8(subs + i * 48 + 8));
      }
      v.setUint32(done, count, true);
      return ERR.ok;
    },
    fd_write(fd, iovs, count, written) {
      const v = view();
      let total = 0;
      for (let i = 0; i < count; i++) {
        const ptr = v.getUint32(iovs + i * 8, true), len = v.getUint32(iovs + i * 8 + 4, true);
        if (fd === 1 || fd === 2) {
          pending[fd] += text(ptr, len);
          const lines = pending[fd].split("\n");
          pending[fd] = lines.pop();
          lines.forEach(log);
        }
        total += len;
      }
      v.setUint32(written, total, true);
      return fd === 1 || fd === 2 ? ERR.ok : ERR.badf;
    },
    fd_read(fd, iovs, count, read) {
      const entry = open.get(fd);
      if (!entry || entry.dir) {
        if (fd !== 0) return ERR.badf;
        view().setUint32(read, 0, true);
        return ERR.ok;
      }
      const v = view();
      let total = 0;
      for (let i = 0; i < count; i++) {
        const ptr = v.getUint32(iovs + i * 8, true), len = v.getUint32(iovs + i * 8 + 4, true);
        const take = Math.min(len, entry.data.length - entry.pos);
        if (take <= 0) break;
        bytes(ptr, take).set(entry.data.subarray(entry.pos, entry.pos + take));
        entry.pos += take;
        total += take;
      }
      v.setUint32(read, total, true);
      return ERR.ok;
    },
    fd_seek(fd, offset, whence, out) {
      const entry = open.get(fd);
      if (!entry || entry.dir) return ERR.badf;
      const base = whence === 0 ? 0 : whence === 1 ? entry.pos : entry.data.length;
      const pos = base + Number(offset);
      if (pos < 0) return ERR.inval;
      entry.pos = pos;
      view().setBigUint64(out, BigInt(pos), true);
      return ERR.ok;
    },
    fd_close(fd) { return open.delete(fd) ? ERR.ok : ERR.badf; },
    fd_fdstat_get(fd, out) {
      const v = view();
      const entry = open.get(fd);
      if (!entry && fd > 2) return ERR.badf;
      for (let i = 0; i < 24; i += 8) v.setBigUint64(out + i, 0n, true);
      v.setUint8(out, fd <= 2 ? CHAR : entry.dir ? DIR : FILE);
      v.setBigUint64(out + 8, 0xffffffffffffffffn, true);
      v.setBigUint64(out + 16, 0xffffffffffffffffn, true);
      return ERR.ok;
    },
    fd_fdstat_set_flags() { return ERR.ok; },
    fd_filestat_get(fd, out) {
      const entry = open.get(fd);
      return entry ? stat(out, entry.path) : ERR.badf;
    },
    fd_prestat_get(fd, out) {
      if (fd !== 3) return ERR.badf;
      view().setUint8(out, 0);
      view().setUint32(out + 4, 1, true);
      return ERR.ok;
    },
    fd_prestat_dir_name(fd, ptr, len) {
      if (fd !== 3) return ERR.badf;
      bytes(ptr, len).set(encoder.encode("/").subarray(0, len));
      return ERR.ok;
    },
    fd_readdir(fd, buf, len, cookie, used) {
      const entry = open.get(fd);
      if (!entry || !entry.dir) return ERR.badf;
      const names = [...dirs.get(entry.path)].sort();
      let at = 0;
      for (let i = Number(cookie); i < names.length && at < len; i++) {
        const name = encoder.encode(names[i]);
        const head = new DataView(new ArrayBuffer(24));
        head.setBigUint64(0, BigInt(i + 1), true);
        head.setBigUint64(8, BigInt(i + 1), true);
        head.setUint32(16, name.length, true);
        head.setUint8(20, dirs.has(resolve(entry.path, names[i])) ? DIR : FILE);
        const record = new Uint8Array(24 + name.length);
        record.set(new Uint8Array(head.buffer));
        record.set(name, 24);
        const take = Math.min(record.length, len - at);
        bytes(buf + at, take).set(record.subarray(0, take));
        at += take;
      }
      view().setUint32(used, at, true);
      return ERR.ok;
    },
    path_filestat_get(fd, flags, ptr, len, out) {
      const entry = open.get(fd);
      if (!entry || !entry.dir) return ERR.badf;
      return stat(out, resolve(entry.path, text(ptr, len)));
    },
    path_open(fd, dirflags, ptr, len, oflags, rights, inheriting, fdflags, out) {
      const entry = open.get(fd);
      if (!entry || !entry.dir) return ERR.badf;
      const path = resolve(entry.path, text(ptr, len));
      if (oflags & 1 || oflags & 8) return ERR.nosys; // (nothing is written here)
      if (dirs.has(path)) {
        open.set(nextFd, { path, dir: true, pos: 0 });
      } else if (files.has(path)) {
        if (oflags & 2) return ERR.notdir;
        if (seen) seen.add(path);
        open.set(nextFd, { path, dir: false, pos: 0, data: files.get(path) });
      } else {
        return ERR.noent;
      }
      view().setUint32(out, nextFd++, true);
      return ERR.ok;
    },
    path_readlink() { return ERR.inval; },
  };
  return {
    imports: { wasi_snapshot_preview1: calls },
    start(instance) {
      memory = instance.exports.memory;
      if (instance.exports._initialize) instance.exports._initialize();
    },
    listed,
  };
}

/// A time zone's file (TZif, version 1) for a zone that keeps one offset from UTC, in seconds
/// east of it: 44 bytes of header (the name, the version and six counts), then one kind of
/// time (its offset, no summer time, its name the first) and the letters of that name.
function fixedZone(seconds) {
  const data = new Uint8Array(44 + 6 + 4);
  const view = new DataView(data.buffer);
  data.set([0x54, 0x5a, 0x69, 0x66]); // "TZif"
  view.setUint32(36, 1); // kinds of time
  view.setUint32(40, 4); // letters of names
  view.setInt32(44, seconds);
  data.set([0x2d, 0x30, 0x30, 0], 50); // "-00": a zone without a name of its own
  return data;
}

/// The program, begun: what it exports. (The server says that the file is gzip and the browser
/// opens it: older ones cannot by themselves.)
async function programExports() {
  const east = -new Date().getTimezoneOffset() * 60;
  const wasi = makeWasi(new Map([["/etc/localtime", fixedZone(east)]]));
  const answer = await fetch("panel.wasm.gz");
  if (!answer.ok) throw new Error("panel.wasm.gz: " + answer.status);
  const { instance } = await WebAssembly.instantiate(await answer.arrayBuffer(), wasi.imports);
  wasi.start(instance);
  return instance.exports;
}
