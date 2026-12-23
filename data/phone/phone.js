// The page of a phone that is a panel. It is let in with a code from the PC, then it holds one
// answer open that does not end (/live): a message a line, which it passes on to the program
// in its worker (worker.js, Libre Panel's own renderer), fetches the files the program asks
// for and puts the frames it draws on the screen. It decides nothing about what is shown.
//
// All it says to the PC is how large its screen is and how many frames a second it manages.
//
// Its addresses are relative, and it looks for what is there rather than for which device this
// is: Libre Panel's app for Android is a shell round this page and offers a few things more
// (window.LibrePanelApp, below); without it the page has all it needs.

const HEADER = "X-Libre-Panel-Phone";
/** Lost: how long the last picture stays as it is, and the pauses before each new try. */
const PATIENCE = 5000;
const PAUSES = [1000, 2000, 4000, 8000, 15000];
/** Libre Panel quit, or the PC sleeps, or was lost for long: asked again seldom. */
const SELDOM = 30000;
const LONG_LOST = 600000;
/** The PC says something every eight seconds at least. */
const SILENCE = 25000;
/** Files fetched at once. */
const AT_ONCE = 4;
/** Whether the PC's own pictures (its screen, the Player) come as a stream (video.js). Else the PC
 * hears so and sends them as single pictures, which the program shows. */
const STREAMS = true;
/** The app's name on Android, for "Open in the app" ("": there is none), and the page about it,
 * where the same link leads on a device that has it not. */
const APP_ID = "io.github.syntensa.librepanel";
const APP_PAGE = "https://syntensa.github.io/libre-panel/";

const $ = (id) => document.getElementById(id);
const body = document.body;
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

// -- the words, in the app's language ------------------------------------------------------------

let words = {};
let language = "en";
const t = (text) => words[text] || text;

async function loadWords() {
  try {
    const told = await (await fetch("phone/words.json")).json();
    words = told.words;
    language = told.language;
    document.documentElement.lang = language;
  } catch (error) {
    // (the English it is)
  }
}

// -- what this device is --------------------------------------------------------------------------

/** What Libre Panel's app offers, where the page is in it: keepOn(bool) for the screen,
 * brightness(0..100) for its light, leave() where the PC no longer knows this device. */
const app = window.LibrePanelApp || null;
/** iOS and iPadOS, in every browser there: a home screen that opens pages by themselves. */
const homeScreen = "standalone" in navigator;
const root = document.documentElement;
const canFill = Boolean(root.requestFullscreen || root.webkitRequestFullscreen);
/** Opened from the home screen, without the browser round it. */
const standalone = navigator.standalone === true || matchMedia("(display-mode: standalone), (display-mode: fullscreen)").matches;

/** What Settings calls it until somebody gives it a name. */
function deviceName() {
  const agent = navigator.userAgent;
  if (/iPhone|iPod/.test(agent)) return "iPhone";
  if (/iPad/.test(agent) || (/Macintosh/.test(agent) && navigator.maxTouchPoints > 1)) return "iPad";
  const model = /Android[^;)]*; ([^;)]+?)(?: Build\/[^;)]*)?\)/.exec(agent);
  // (browsers of today say "K" for every model)
  if (model && model[1].trim().length > 1) return model[1].trim();
  if (/Android/.test(agent)) return /Mobile/.test(agent) ? t("Android phone") : t("Android tablet");
  return t("Browser");
}

const screenNow = () => ({
  width: Math.max(80, window.innerWidth),
  height: Math.max(80, window.innerHeight),
  ratio: window.devicePixelRatio || 1,
});

// -- the token --------------------------------------------------------------------------------------

let token = null;

function readToken() {
  const inAddress = /^#t=([\w-]{20,200})$/.exec(location.hash);
  if (inAddress) return inAddress[1];
  try {
    return localStorage.getItem("token");
  } catch (error) {
    return null; // (a private window)
  }
}

function keepToken(value) {
  token = value;
  try {
    if (value) localStorage.setItem("token", value);
    else localStorage.removeItem("token");
  } catch (error) {
    // (kept while the page is open)
  }
  // That home screen opens the page with a memory of its own, which knows no token: there
  // it is in the address the icon is made from. What follows the # is sent to nobody.
  const mark = value && homeScreen && !standalone ? `#t=${value}` : "";
  history.replaceState(null, "", location.pathname + mark);
}

const ask = (path, told) =>
  fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...(token ? { [HEADER]: token } : {}) },
    body: JSON.stringify(told),
  });

// -- the screen stays on ----------------------------------------------------------------------------

// The way made for it, the wake lock, is there only on https, which an address at home has not.
// So a black, silent video plays behind the panel: browsers keep the screen on for one. It goes
// back to its beginning by hand, as Safari lets the screen sleep over one that loops by itself;
// and it has a sound track, for Safari unmuted, or it counts for none.
const awake = {
  lock: null,
  on: false,
  async start() {
    this.on = true;
    if (app?.keepOn) {
      app.keepOn(true);
      return true;
    }
    if (navigator.wakeLock) {
      try {
        this.lock = await navigator.wakeLock.request("screen");
        return true;
      } catch (error) {
        // (a battery that is low: then the video)
      }
    }
    const video = $("awake");
    video.muted = !homeScreen;
    try {
      await video.play();
    } catch (error) {
      return false;
    }
    const from = video.currentTime;
    await wait(1500);
    return !this.on || (!video.paused && video.currentTime !== from);
  },
  stop() {
    this.on = false;
    app?.keepOn?.(false);
    if (this.lock) this.lock.release().catch(() => {});
    this.lock = null;
    $("awake").pause();
  },
};
$("awake").addEventListener("timeupdate", (event) => {
  const video = event.target;
  if (video.duration - video.currentTime < 2) video.currentTime = 0;
});
$("awake").addEventListener("ended", (event) => {
  event.target.currentTime = 0;
  if (awake.on) event.target.play().catch(() => {});
});

/** Asked for by a tap only; where a browser has none (an iPhone's), the page stays as it is. */
async function fullScreen() {
  if (app || standalone || document.fullscreenElement || document.webkitFullscreenElement) return;
  try {
    if (root.requestFullscreen) await root.requestFullscreen({ navigationUI: "hide" });
    else if (root.webkitRequestFullscreen) root.webkitRequestFullscreen();
  } catch (error) {
    // (not allowed here)
  }
}

function leaveFullScreen() {
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  else if (document.webkitFullscreenElement) document.webkitExitFullscreen();
}

// -- what the page says over the panel -------------------------------------------------------------

let noteTimer = 0;

/** A short word at the bottom; it goes after `ms`, or stays (0). "" takes it away. */
function note(text, ms = 0) {
  clearTimeout(noteTimer);
  $("note").textContent = text;
  $("note").hidden = !text;
  if (text && ms) noteTimer = setTimeout(() => note(""), ms);
}

/** How the panel looks while the PC is there ("") or is not ("lost": dimmed, "dark": black). */
function look(how) {
  body.classList.toggle("lost", how === "lost");
  body.classList.toggle("dark", how === "dark");
}

// -- the frames ----------------------------------------------------------------------------------------

const canvas = $("panel");
const paint = canvas.getContext("2d", { alpha: STREAMS });
let round = "";

/** The panel as large as the screen lets it be, whatever its frames' own size. */
function fit() {
  const { innerWidth: width, innerHeight: height } = window;
  const scale = Math.min(width / canvas.width, height / canvas.height);
  canvas.style.width = `${Math.round(canvas.width * scale)}px`;
  canvas.style.height = `${Math.round(canvas.height * scale)}px`;
}

function show({ frame, width, height }) {
  const began = performance.now();
  if (canvas.hidden) note(""); // (the first one is here)
  if (canvas.width !== width || canvas.height !== height || canvas.hidden) {
    canvas.width = width;
    canvas.height = height;
    canvas.hidden = false;
    fit();
  }
  const pixels = new Uint8ClampedArray(frame);
  paint.putImageData(new ImageData(pixels, width, height), 0, 0);
  // (one with nothing at its corner is for over the stream: a notice, and clear round it)
  const clear = pixels[3] === 0;
  canvas.classList.toggle("clear", clear);
  if (!clear && !streaming) endStream();
  const edge = clear ? round : `rgb(${pixels[0]}, ${pixels[1]}, ${pixels[2]})`;
  if (edge !== round) body.style.setProperty("--round", (round = edge));
  // (the buffer goes back, for the next frame)
  worker.postMessage({ drawn: performance.now() - began, frame }, [frame]);
}

// -- the program, in its worker ------------------------------------------------------------------------

let worker = null;
let stats = { fps: 0, frame_ms: 0, warnings: [] };
let failures = [];

function startProgram() {
  if (worker) worker.terminate();
  waiting.length = 0;
  worker = new Worker("phone/worker.js");
  worker.onmessage = ({ data }) => {
    if (data.frame) show(data);
    else if (data.needs) {
      waiting.push(...data.needs);
      data.needs.forEach(nextFile);
    }
    else if (data.stats) stats = data.stats;
    else if (data.failed) failed(data);
  };
  worker.onerror = (event) => failed({ failed: event.message || "the worker did not start" });
  worker.postMessage({ start: { language } });
}

/** The program stopped, or did not begin: it begins anew after a moment; where that goes on, this
 * browser cannot run it. */
async function failed({ failed: why }) {
  console.error(why);
  const now = Date.now();
  failures = [...failures.filter((at) => now - at < 60000), now];
  worker.terminate();
  if (failures.length > 3) {
    worker = null;
    failures = [];
    stopVisits();
    awake.stop();
    leaveFullScreen();
    startPage(t("This browser is too old to draw the panel. Update it, or try another one."));
    return;
  }
  await wait(1000);
  startProgram();
  current?.abort(); // (a new visit is told everything from the start)
}

// -- the files the program asks for ----------------------------------------------------------------------

/** by their SHA-256 */
const waiting = [];
let fetching = 0;

/** A few at a time. */
async function nextFile() {
  if (fetching >= AT_ONCE || !waiting.length) return;
  const name = waiting.shift();
  const whose = worker;
  let bytes = null;
  fetching += 1;
  try {
    for (let tries = 0; tries < 3; tries++) {
      try {
        const answer = await fetch(`file/${name}`, { headers: { [HEADER]: token } });
        if (answer.ok) bytes = await answer.arrayBuffer();
        break; // (one the PC no longer names is no longer needed)
      } catch (error) {
        await wait(1000);
      }
    }
  } finally {
    fetching -= 1;
    if (whose === worker) {
      if (bytes) worker.postMessage({ file: name, bytes }, [bytes]);
      else worker.postMessage({ missed: name });
    }
    nextFile();
  }
}

// -- the PC's own pictures as a stream -------------------------------------------------------------------------

// `{"t": "video", "on": true}`: from now on what is shown comes from /video, until `on` is false.
// video.js shows it: its `open({ place, url, headers, shown, failed })` puts what it draws into
// `place`, calls `shown` with its first picture and `failed` where it cannot go on, and gives
// back `{ close() }`. The program hears of the stream with that first picture, and from then on
// draws the notices alone, clear round them, over it; until then the panel stays as it is. The
// stream's last picture stays until the panel's next whole frame. So neither flashes.
let player = null;
let streaming = false;
let turn = 0;
let refused = !STREAMS;

async function stream(line) {
  streaming = JSON.parse(line).on === true;
  if (!streaming) {
    if (!body.classList.contains("streams")) endStream(); // (none was seen yet)
    if (!refused) worker.postMessage({ line });
    return;
  }
  if (player) return;
  if (refused) return refuseStream();
  const mine = ++turn;
  try {
    const { open } = await import("./video.js");
    const made = await open({
      place: $("stream"),
      url: "video",
      headers: { [HEADER]: token },
      shown: () => {
        if (mine !== turn || !streaming) return;
        body.classList.add("streams");
        worker.postMessage({ line });
      },
      failed: () => mine === turn && refuseStream(),
    });
    if (mine === turn && streaming) player = made;
    else made.close();
  } catch (error) {
    if (mine === turn) refuseStream();
  }
}

function endStream() {
  if (!player && !body.classList.contains("streams")) return;
  turn += 1;
  body.classList.remove("streams");
  player?.close();
  player = null;
  $("stream").replaceChildren();
}

/** This browser cannot: the PC hears it at once, and sends single pictures instead. */
function refuseStream() {
  refused = true;
  streaming = false;
  endStream();
  tell();
}

// -- how light it is ----------------------------------------------------------------------------------------------

/** The panel's brightness goes to the screen itself where the app can set that; the program then
 * hears of full light and dims nothing itself (but dark stays dark: no screen goes out). */
function light(line) {
  if (!app?.brightness) return line;
  const told = JSON.parse(line);
  app.brightness(Math.round(told.brightness));
  return told.brightness > 0 ? JSON.stringify({ ...told, brightness: 100 }) : line;
}

// -- the visits ---------------------------------------------------------------------------------------------

/** The visit under way (its AbortController); none between two. */
let current = null;
let goes = false;
let build = null;
let wake = () => {};
let told = "";

/** A pause that ends early where something says that a try is worth it now. */
const pause = (ms) =>
  new Promise((done) => {
    const timer = setTimeout(done, ms);
    wake = () => {
      clearTimeout(timer);
      done();
    };
  });

function stopVisits() {
  goes = false;
  current?.abort();
  wake();
}

/** One visit, until it ends: why ("lost", or what the PC's goodbye says). */
async function visit() {
  const abort = new AbortController();
  current = abort;
  let watch = 0;
  const heard = () => {
    clearTimeout(watch);
    watch = setTimeout(() => abort.abort(), SILENCE);
  };
  let farewell = "lost";
  let telling = 0;
  try {
    heard();
    const at = screenNow();
    told = JSON.stringify(at);
    const query = new URLSearchParams(at);
    const answer = await fetch(`live?${query}`, { headers: { [HEADER]: token }, signal: abort.signal, cache: "no-store" });
    if (answer.status === 403) {
      const { reason } = await answer.json();
      return reason === "token" ? "removed" : "lost";
    }
    if (!answer.ok) return "lost";
    // (Libre Panel was updated while this page was open: the page of now, and on it goes)
    const now = answer.headers.get("X-Libre-Panel-Build");
    if (build && now && now !== build) {
      sessionStorage.setItem("goes", "1");
      location.reload();
      return "reloads";
    }
    build = now;
    arrived();
    telling = setInterval(tell, 10000);
    const reader = answer.body.getReader();
    const decoder = new TextDecoder();
    let rest = "";
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      heard();
      const piece = decoder.decode(value, { stream: true });
      if (!piece.includes("\n")) {
        rest += piece;
        continue;
      }
      const lines = (rest + piece).split("\n");
      rest = lines.pop();
      for (const line of lines) {
        const kind = /^\{\s*"t":\s*"(\w+)"/.exec(line);
        if (!kind || kind[1] === "alive") continue;
        if (kind[1] === "bye") farewell = JSON.parse(line).why || "lost";
        else if (kind[1] === "light") worker.postMessage({ line: light(line) });
        else if (kind[1] === "video") stream(line);
        else worker.postMessage({ line });
      }
      if (farewell !== "lost") break;
    }
  } catch (error) {
    // (gone: the pause, then another try)
  } finally {
    clearTimeout(watch);
    clearInterval(telling);
    abort.abort();
    current = null;
    streaming = false; // (its last picture stays as the panel's does; a new visit says anew)
    turn += 1;
    player?.close();
    player = null;
  }
  return farewell;
}

/** What the page says of itself. */
function tell() {
  if (current) ask("told", refused ? { ...stats, video: false } : stats).catch(() => {});
}

let lostTimer = 0;
let lostSince = 0;
let tries = 0;

function arrived() {
  clearTimeout(lostTimer);
  lostTimer = lostSince = tries = 0;
  look("");
  note(canvas.hidden ? t("Waiting for the first picture…") : "");
}

/** Visit after visit, as long as the page is to show the panel. */
async function visits() {
  if (goes) return;
  goes = true;
  while (goes) {
    if (document.hidden) {
      await pause(3600000); // (until it is seen again)
      continue;
    }
    const why = await visit();
    if (!goes || why === "reloads") return;
    if (why === "removed") return forgotten();
    if (why === "elsewhere") {
      goes = false;
      look("lost");
      note(t("The panel is open in another window of this device. Tap to show it here."));
      return;
    }
    if (why === "quit" || why === "sleep") {
      clearTimeout(lostTimer);
      lostSince = lostSince || Date.now();
      look("dark");
      note(why === "sleep" ? t("The PC is asleep.") : t("Libre Panel is not running on the PC."));
      await pause(SELDOM);
      continue;
    }
    if (document.hidden) continue;
    if (!lostSince) {
      lostSince = Date.now();
      lostTimer = setTimeout(() => {
        look("lost");
        note(t("The PC does not answer. Trying again…"));
      }, PATIENCE);
    }
    const long = Date.now() - lostSince > LONG_LOST;
    if (long) look("dark");
    await pause(long || body.classList.contains("dark") ? SELDOM : PAUSES[Math.min(tries++, PAUSES.length - 1)]);
  }
}

/** The PC no longer knows this device: from the start again. */
function forgotten() {
  goes = false;
  clearTimeout(lostTimer);
  lostTimer = lostSince = 0;
  keepToken(null);
  awake.stop();
  leaveFullScreen();
  startPage(t("This device is no longer paired. Make a new code on the PC."));
  app?.leave?.();
}

// Turned, or its window changed: told once it has rested half a second.
let restTimer = 0;
window.addEventListener("resize", () => {
  if (!canvas.hidden) fit();
  clearTimeout(restTimer);
  restTimer = setTimeout(() => {
    const at = screenNow();
    if (!current || JSON.stringify(at) === told) return;
    told = JSON.stringify(at);
    ask("screen", at).catch(() => {});
  }, 500);
});

// Out of sight nothing is drawn, and after a moment nothing is asked for either.
let hideTimer = 0;
document.addEventListener("visibilitychange", () => {
  clearTimeout(hideTimer);
  if (!body.classList.contains("runs")) return;
  worker?.postMessage({ hidden: document.hidden });
  if (document.hidden) {
    hideTimer = setTimeout(() => current?.abort(), 5000);
  } else {
    if (awake.on) awake.start();
    wake();
  }
});
window.addEventListener("online", () => wake());

// -- the start -------------------------------------------------------------------------------------------------

let code = "";

function startPage(wrong = "") {
  body.classList.remove("runs", "lost", "dark");
  endStream();
  canvas.hidden = true;
  note("");
  const typing = !token && !code;
  $("lead").textContent = typing
    ? t("On the PC, open Libre Panel, Settings, Panel, “Phone or tablet as a panel”, and type the code it shows.")
    : token && !code
      ? t("This device is a panel of your PC.")
      : t("This device becomes a panel of your PC and shows Libre Panel's screens.");
  $("code-label").textContent = t("Code");
  $("code-field").hidden = !typing;
  $("wrong").textContent = wrong;
  $("wrong").hidden = !wrong;
  $("go").textContent = typing ? t("Connect") : t("Start now");
  $("go").disabled = false;
  openInApp();
  // (a browser that cannot fill the screen does so from the home screen)
  const home = homeScreen && !canFill && !standalone;
  $("hints").hidden = Boolean(app);
  $("hints-title").textContent = home ? t("Full screen, and a screen that stays on") : t("If the screen goes dark");
  const hints = [];
  if (home) hints.push(t("Full screen: once it runs, tap Share, then “Add to Home Screen”, and open Libre Panel from there."));
  hints.push(
    homeScreen
      ? t("Screen on: in this device's settings, Display & Brightness, set Auto-Lock to Never.")
      : t("Screen on: in this device's settings, under Display, choose the longest screen timeout. “Stay awake” in the developer options keeps it on while it charges."),
  );
  hints.push(t("Leave it on its charger."));
  $("hints-list").replaceChildren(
    ...hints.map((hint) => {
      const item = document.createElement("li");
      item.textContent = hint;
      return item;
    }),
  );
  $("start").hidden = false;
}

/** "Open in the app", on Android, while the device is not paired: with the PC's address and the
 * code, where there is one. (What follows the # is the link's own there, not the page's: which
 * app, and where the browser goes when there is none.) */
function openInApp() {
  const offered = Boolean(APP_ID && !app && !token && /Android/.test(navigator.userAgent));
  $("in-app").hidden = !offered;
  if (!offered) return;
  const told = new URLSearchParams({ address: location.host, code: code.replace("-", "") });
  const about = encodeURIComponent(`${APP_PAGE}${language === "de" ? "de/" : ""}#android-app`);
  $("in-app").href =
    `intent://pair?${told}#Intent;scheme=librepanel;package=${APP_ID};S.browser_fallback_url=${about};end`;
  $("in-app").textContent = t("Open in the app");
}

/** The panel, from now on. `tapped`: by a tap, which a full screen needs. */
async function run(tapped) {
  $("start").hidden = true;
  body.classList.add("runs");
  if (!worker) startProgram();
  visits();
  if (tapped && (await tapped) === false) {
    // (said once the panel is there: until then the note says what is waited for)
    while (canvas.hidden && goes) await wait(500);
    if (goes) note(t("This browser may let the screen go dark: set a longer screen timeout in this device's settings."), 12000);
  }
}

$("enter").addEventListener("submit", async (event) => {
  event.preventDefault();
  if ($("go").disabled) return;
  const given = code || $("code").value;
  if (!token && !given.trim()) return $("code").focus();
  $("go").disabled = true;
  $("wrong").hidden = true;
  $("code").blur();
  // (both need the tap itself: before anything is waited for)
  const kept = awake.start();
  const full = Promise.race([fullScreen(), wait(1500)]);
  if (given && (code || !token)) {
    let wrong = "";
    try {
      const answer = await ask("pair", { code: given, name: deviceName(), screen: screenNow() });
      const said = await answer.json();
      if (answer.ok) keepToken(said.token);
      else wrong = said.error;
    } catch (error) {
      wrong = t("The PC does not answer. Is it on, and in the same Wi-Fi as this device?");
    }
    code = "";
    if (wrong) {
      awake.stop();
      startPage(wrong);
      if (!token) $("code").focus();
      await full; // (it may be on its way still, and would stay)
      leaveFullScreen();
      return;
    }
  }
  await full;
  run(kept);
});

// a tap on the panel: the full screen again, where it was left, and the screen kept on
document.addEventListener("click", () => {
  if (!body.classList.contains("runs")) return;
  fullScreen();
  awake.start();
  if (!goes && token) {
    note("");
    look("");
    visits();
  } else {
    wake();
  }
});

async function begin() {
  await loadWords();
  const inAddress = /^#([A-Za-z0-9]{4}-?[A-Za-z0-9]{4})$/.exec(location.hash);
  token = readToken();
  if (inAddress) {
    code = inAddress[1];
    history.replaceState(null, "", location.pathname);
  }
  let again = false;
  try {
    again = sessionStorage.getItem("goes") === "1";
    sessionStorage.removeItem("goes");
  } catch (error) {
    // (a private window)
  }
  if (token && !code) keepToken(token);
  if (token && !code && (again || app)) {
    // (no tap: the app needs none, and before an update there was one)
    run(app ? awake.start() : null);
    if (!app) note(t("Tap for the full screen."), 10000);
    return;
  }
  startPage();
  if (app && code) $("enter").requestSubmit(); // (tapped already, on the link that led here)
}

begin();
