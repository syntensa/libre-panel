// The page that reads a USB capture. The file stays in this browser: the page's
// Content-Security-Policy lets it open no connection at all (connect-src 'none'), not even to
// its own site, so the program that reads the file (rust/usbtrace as WebAssembly, program.js)
// comes as a script, before any file is chosen. It runs in a worker, which is made of a part of
// this script: such a worker is under the page's own rule, one from an address would not be.
"use strict";

(() => {
  document.documentElement.className = "js";

  // -- the worker ---------------------------------------------------------------------------------

  // (its text goes into the worker as it is: it can use nothing from outside itself)
  function reading() {
    const PIECE = 4 * 1024 * 1024;
    self.onmessage = async ({ data: { program, file } }) => {
      try {
        const { instance } = await WebAssembly.instantiate(program, {});
        const run = instance.exports;
        const there = (length) => new Uint8Array(run.memory.buffer, run.here(), length);
        const word = (length) => new TextDecoder().decode(there(length));
        // twice: first which devices there are, then the panels among them (rust/usbtrace)
        for (let round = 0; round < 2; round++) {
          for (let at = 0; at < file.size; at += PIECE) {
            const piece = new Uint8Array(await file.slice(at, at + PIECE).arrayBuffer());
            const room = run.room(piece.length);
            new Uint8Array(run.memory.buffer, room, piece.length).set(piece);
            run.feed(piece.length);
            self.postMessage({ part: (round + (at + piece.length) / file.size) / 2 });
          }
          if (round === 0) {
            const panels = run.again();
            if (panels < 0) {
              self.postMessage({ refused: word(-panels) });
              return;
            }
            if (panels === 0) break;
          }
        }
        const found = JSON.parse(word(run.finish()));
        const pictures = there(run.pictures()).slice();
        self.postMessage({ found, pictures, memory: run.memory.buffer.byteLength }, [pictures.buffer]);
      } catch (error) {
        self.postMessage({ failed: String(error) });
      }
    };
  }

  // -- the page -----------------------------------------------------------------------------------

  const words = JSON.parse(document.getElementById("capture-words").textContent);
  const at = (id) => document.getElementById(id);
  const filled = (text, values) => text.replace(/\{(\w+)\}/g, (whole, key) => (key in values ? values[key] : whole));
  const drop = at("drop"), input = at("file"), state = at("state"), bar = at("part");
  const result = at("result"), sentences = at("sentences"), shots = at("shots"), report = at("report");
  const copy = at("copy"), copied = at("copied");
  let worker = null, addresses = [];

  if (!("Worker" in window && "WebAssembly" in window && "DecompressionStream" in window)) {
    state.textContent = words.old;
    input.disabled = true;
    return;
  }

  // The program as program.js holds it: packed (gzip) and written as text.
  async function program() {
    const packed = Uint8Array.from(atob(window.captureProgram), (c) => c.charCodeAt(0));
    const stream = new Blob([packed]).stream().pipeThrough(new DecompressionStream("gzip"));
    return new Response(stream).arrayBuffer();
  }

  // Several names as a sentence has them: "a, b and c".
  const joined = (names) => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} ${words.and} ${names[names.length - 1]}`);
  const number = (n, digits) => n.toLocaleString(document.documentElement.lang, { maximumFractionDigits: digits });

  // What is said of one panel: the plain sentence first, then what goes with it.
  function told(panel) {
    const names = panel.protocols.map((id, n) => words.protocols[id] || panel.names[n]);
    const size = panel.width ? `${panel.width} × ${panel.height}` : "";
    let first = words.unknown;
    if (panel.found === "known") first = filled(names.length > 1 ? words.oneOf : words.known, { protocol: joined(names) });
    if (panel.found === "like") first = filled(words.like, { protocol: names[0] });
    if (panel.found === "silent") return [filled(words.silent, { protocol: names[0] }), words.silentMore];
    const more = [];
    if (panel.models.length === 1) more.push(filled(words.model, { model: panel.models[0] }));
    if (panel.models.length > 1) more.push(filled(words.models, { models: joined(panel.models) }));
    if (panel.nearest && size) more.push(filled(panel.found === "known" ? words.otherSize : words.nearest, { size, model: panel.nearest }));
    if (panel.form && size) more.push(filled(panel.rate > 0 ? words.picturesAt : words.pictures, { form: panel.form.split(",")[0], size, rate: number(panel.rate, 1) }));
    if (panel.found === "known") more.push(filled(panel.news === 0 ? words.nothingNew : panel.news === 1 ? words.oneNew : words.new, { n: panel.news }));
    return [first, more.join(" ")];
  }

  function show(found, bytes) {
    sentences.replaceChildren();
    const say = (first, more) => {
      const item = document.createElement("div");
      const head = document.createElement("h2");
      head.textContent = first;
      item.append(head);
      if (more) {
        const text = document.createElement("p");
        text.textContent = more;
        item.append(text);
      }
      sentences.append(item);
    };
    for (const panel of found.panels) say(...told(panel));
    if (!found.panels.length) say(words.none, words.noneMore);
    const others = found.others.map(([kind, n]) => (n > 1 ? `${words.others[kind]} (${n}×)` : words.others[kind]));
    const beside = [];
    if (others.length) beside.push(filled(words.beside, { others: joined(others) }));
    if (found.cut) beside.push(words.cut);
    at("beside").textContent = beside.join(" ");
    at("beside").hidden = !beside.length;

    shots.replaceChildren();
    for (const panel of found.panels) {
      for (const shot of panel.pictures) {
        const data = bytes.subarray(shot.at, shot.at + shot.length);
        let picture;
        if (shot.kind === "rgba") {
          picture = document.createElement("canvas");
          [picture.width, picture.height] = [shot.width, shot.height];
          const pixels = new ImageData(new Uint8ClampedArray(data), shot.width, shot.height);
          picture.getContext("2d").putImageData(pixels, 0, 0);
          picture.setAttribute("role", "img");
          picture.setAttribute("aria-label", filled(words.shot, { size: `${shot.width} × ${shot.height}` }));
        } else {
          picture = document.createElement("img");
          const address = URL.createObjectURL(new Blob([data], { type: `image/${shot.kind}` }));
          addresses.push(address);
          picture.alt = filled(words.shot, { size: `${shot.width} × ${shot.height}` });
          picture.src = address;
        }
        const item = document.createElement("li");
        item.append(picture);
        shots.append(item);
      }
    }
    at("pictures").hidden = !shots.childElementCount;

    report.textContent = found.report;
    copied.textContent = "";
    result.hidden = false;
  }

  function settled(text, bad) {
    state.textContent = text;
    state.classList.toggle("is-bad", Boolean(bad));
    bar.hidden = true;
    drop.classList.remove("is-reading");
    if (worker) worker.terminate();
    worker = null;
  }

  async function read(file) {
    settled("");
    result.hidden = true;
    addresses.forEach((address) => URL.revokeObjectURL(address));
    addresses = [];
    drop.classList.add("is-reading");
    bar.value = 0;
    bar.hidden = false;
    state.textContent = words.reading;
    const began = performance.now();
    const text = `(${reading})()`;
    const address = URL.createObjectURL(new Blob([text], { type: "text/javascript" }));
    const mine = new Worker(address);
    worker = mine;
    mine.onmessage = ({ data }) => {
      if (worker !== mine) return; // (another file was chosen meanwhile)
      if (data.part !== undefined) {
        bar.value = data.part;
      } else if (data.refused) {
        settled(words.refused[data.refused] || words.refused.other, true);
      } else if (data.failed) {
        console.error(data.failed);
        settled(words.failed, true);
      } else {
        const seconds = (performance.now() - began) / 1000;
        settled(filled(words.done, { mb: number(file.size / 1e6, 1), seconds: number(seconds, 1) }));
        result.dataset.memory = data.memory;
        show(data.found, data.pictures);
        result.scrollIntoView({ block: "start" });
        sentences.focus({ preventScroll: true });
      }
    };
    mine.onerror = () => {
      if (worker === mine) settled(words.failed, true);
    };
    URL.revokeObjectURL(address);
    const bytes = await program();
    mine.postMessage({ program: bytes, file }, [bytes]);
  }

  input.addEventListener("change", () => {
    if (input.files.length) read(input.files[0]);
    input.value = ""; // (the same file again is a new choice)
  });
  // a file dropped anywhere on the page is meant for it, not for the browser to open
  for (const name of ["dragover", "drop"]) window.addEventListener(name, (event) => event.preventDefault());
  window.addEventListener("dragover", () => drop.classList.add("is-over"));
  window.addEventListener("dragleave", (event) => {
    if (!event.relatedTarget) drop.classList.remove("is-over");
  });
  window.addEventListener("drop", (event) => {
    drop.classList.remove("is-over");
    if (event.dataTransfer.files.length) read(event.dataTransfer.files[0]);
  });

  copy.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(report.textContent);
    } catch (error) {
      // (a browser that does not let a page do that: the text selected, to be copied by hand)
      getSelection().selectAllChildren(report);
      copied.textContent = words.selected;
      return;
    }
    copied.textContent = words.copied;
  });
})();
