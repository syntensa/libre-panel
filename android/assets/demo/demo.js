// The demonstration in Libre Panel's app for Android, for who has no PC at hand: the website's live
// panel (site/live, docs/WEBSITE.md), Libre Panel's own renderer with made-up readings, from the
// app's own files. A theme after the other, by itself or with a tap; nothing is loaded from
// anywhere else, and nothing is told to anybody.

/** The themes it goes through, and for how long it stays with each. */
const THEMES = {
  "lumen-v2": "Lumen v2",
  "arena-v2": "Arena v2",
  nimbus: "Nimbus",
  "encore-v2": "Encore v2",
  almanac: "Almanac",
};
const STAY = 15000;

/** A frame has no more pixels than a phone draws easily (rust/devices/src/phone.rs, MOST_PIXELS). */
const MOST = 1024000;

const canvas = document.getElementById("panel");
const name = document.getElementById("name");
const language = new URLSearchParams(location.search).get("language") === "de" ? "de" : "en";
const worker = new Worker("live/panel.js");
const themes = Object.keys(THEMES);
let theme = 0;
let choice = 0;
let mounted = "";
let shown = null;
let next = 0;
let hides = 0;

/** This screen as a panel, as Libre Panel makes one of a phone's (rust/devices/src/phone.rs,
 * model_of): its shape, both sides even, and about how large it is in the hand. */
function panel() {
  const { innerWidth: width, innerHeight: height, devicePixelRatio: ratio } = window;
  const scale = Math.min(ratio, Math.sqrt(MOST / (width * height)));
  const [short, long] = [width, height].map((side) => 2 * Math.round((side * scale) / 2)).sort((a, b) => a - b);
  const inch = (Math.hypot(width, height) / 150).toFixed(1);
  return { model: `phone-${short}x${long}-${inch}`, orientation: width < height ? "portrait" : "landscape" };
}

function show() {
  const on = panel();
  mounted = JSON.stringify(on);
  choice += 1;
  worker.postMessage({ type: "show", id: choice, what: { theme: themes[theme], ...on, transition: "light" } });
  clearTimeout(next);
  next = setTimeout(another, STAY);
}

function another() {
  theme = (theme + 1) % themes.length;
  show();
}

function fit() {
  if (!shown) return;
  const { innerWidth: width, innerHeight: height } = window;
  const scale = Math.min(width / shown.width, height / shown.height);
  // (its sides are even numbers: a pixel or two beside it are no edge worth seeing)
  const side = (own, whole) => `${whole - own * scale < 4 ? whole : Math.round(own * scale)}px`;
  canvas.style.width = side(shown.width, width);
  canvas.style.height = side(shown.height, height);
}

worker.onmessage = ({ data }) => {
  if (data.type === "shown" && data.id === choice) {
    shown = data.shown;
    fit();
    document.body.dataset.theme = shown.theme;
    name.textContent = THEMES[themes[theme]];
    name.hidden = false;
    clearTimeout(hides);
    hides = setTimeout(() => (name.hidden = true), 3000);
  } else if (data.type === "warned") {
    console.warn(`${data.theme}: ${data.warnings.join("; ")}`);
  } else if (data.type === "error") {
    console.error(data.message);
  }
};

const drawn = canvas.transferControlToOffscreen();
const base = new URL("live/", location.href).href;
worker.postMessage({ type: "init", canvas: drawn, base, language, fps: 25 }, [drawn]);
show();
worker.postMessage({ type: "run", on: true });

document.addEventListener("click", another);
document.addEventListener("visibilitychange", () => {
  worker.postMessage({ type: "run", on: !document.hidden });
  clearTimeout(next);
  if (!document.hidden) next = setTimeout(another, STAY);
});
let rests = 0;
window.addEventListener("resize", () => {
  fit();
  clearTimeout(rests);
  rests = setTimeout(() => JSON.stringify(panel()) !== mounted && show(), 300);
});
