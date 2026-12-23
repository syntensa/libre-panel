// Settings → Panel → Phone or tablet as a panel: a code for one (as a QR code its camera reads,
// and to type), what may stand in the way where none comes, and the phones that are panels:
// whether each is there, its name, and its removal.

import { t } from "../../core/i18n.js";
import { loadPhones, phoneAction } from "../../core/phones.js";
import { loadPanelInfo, loadSettings, useCatalog } from "../../core/settings.js";
import { useStore } from "../../core/state.js";
import { html, useEffect, useRef, useState } from "../../lib/preact.js";
import { Select, Toggle } from "../../ui/controls.js";
import { confirmDialog, promptDialog } from "../../ui/dialog.js";
import { toast, toastError } from "../../ui/toast.js";
import { Card, CommitField, Note, SettingRow, Status } from "./parts.js";

/** What changes config.toml's panels too: Settings reads them again. */
async function act(action, more) {
  try {
    const phones = await phoneAction(action, more);
    if (action !== "rename") await Promise.all([loadSettings(), loadPanelInfo()]);
    return phones;
  } catch (error) {
    toastError(error);
    return null;
  }
}

/** A phone taken out of the panels, once the person is sure. */
export async function removePhone(phone) {
  const sure = await confirmDialog({
    title: t("Remove {name}?", { name: phone.name }),
    message: t("It no longer shows anything, and its panel with its theme goes from the settings. To use it again, connect it with a new code."),
    confirm: t("Remove"),
  });
  if (sure) await act("remove", { id: phone.id });
}

/** How a phone is doing: there, with its screen and the frames it manages, or since when not. */
export function PhoneStatus({ phone }) {
  if (phone.connected) {
    const facts = [
      t("Connected"),
      phone.screen ? `${phone.screen[0]} × ${phone.screen[1]}` : "",
      phone.fps ? t("up to {n} frames a second", { n: Math.round(phone.fps) }) : "",
    ];
    return html`<${Status} tone="ok">${facts.filter(Boolean).join(" · ")}<//>`;
  }
  if (!phone.known) return html`<${Status} tone="warn">${t("From another computer's settings: connect it here again.")}<//>`;
  if (!phone.panel) return html`<${Status} tone="warn">${t("Its panel is no longer in the settings: remove it, then connect it again.")}<//>`;
  return html`<${Status}>${
    phone.seen ? t("Not connected, last here {time}", { time: new Date(phone.seen * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" }) }) : t("Not connected")
  }<//>`;
}

function PhoneRow({ phone, busy }) {
  const rename = async () => {
    const name = await promptDialog({ title: t("Rename {name}", { name: phone.name }), label: t("Name"), value: phone.name, confirm: t("Rename") });
    if (name) act("rename", { id: phone.id, name });
  };
  const place = phone.panel ? t("Panel {number}", { number: phone.panel }) : "";
  return html`<${SettingRow} title=${phone.name} hint=${place} status=${html`<${PhoneStatus} phone=${phone} />`} class="phone-row" data-phone=${phone.id}>
    ${phone.connected
      ? null
      : html`<button type="button" class="btn" disabled=${busy} title=${t("A new code for this device, when the PC's address changed or its browser forgot it: its theme and settings stay")}
          onClick=${() => act("pair", { id: phone.id })}>${t("Connect again")}</button>`}
    ${phone.known ? html`<button type="button" class="btn" onClick=${rename}>${t("Rename")}</button>` : null}
    <button type="button" class="btn" onClick=${() => removePhone(phone)}>${t("Remove")}</button>
  <//>`;
}

/** Black on white with its light edge, in every look of the app: a camera needs it so. */
function QrCode({ way }) {
  return html`<svg class="phone-qr" viewBox=${`0 0 ${way.side} ${way.side}`} role="img" shape-rendering="crispEdges"
    aria-label=${t("QR code of the address and the code")}>
    <rect width=${way.side} height=${way.side} fill="#ffffff" />
    <path d=${way.path} fill="#000000" />
  </svg>`;
}

const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

/** What may keep a phone from this PC, once a minute went by and none came. */
function Hints({ port, windows, several }) {
  return html`<${Note} tone="warn">
    <strong>${t("No device has reached this PC yet.")}</strong>
    <ul class="phone-hints">
      <li>${t("Is it in the same network? Switch its mobile data off for a moment. A guest Wi-Fi often keeps devices from one another.")}</li>
      <li>
        ${windows
          ? t("Did you allow Libre Panel when Windows asked? Otherwise: Windows Security, Firewall & network protection, “Allow an app through firewall”: tick Libre Panel for private networks. The network itself must be set as private, too.")
          : t("A firewall on this PC may keep the port closed: it has to let in {port}/TCP from your home network (with ufw: sudo ufw allow {port}/tcp).", { port })}
      </li>
      ${several ? html`<li>${t("This PC has several addresses: try another one above.")}</li>` : null}
    </ul>
  <//>`;
}

/** A code that is open: the QR code, the address and the code to type, and the time left. */
function Pairing({ state }) {
  const { pairing, port } = state;
  const catalog = useCatalog();
  const windows = catalog?.platform === "win32";
  const [chosen, setChosen] = useState("");
  const { ways } = pairing;
  const way = ways.find((one) => one.url === chosen) || ways[0];
  const again = state.phones.find((phone) => phone.id === pairing.again);
  return html`<div class="phone-pairing" data-pairing>
    ${way ? html`<${QrCode} way=${way} />` : null}
    <div class="phone-steps">
      <strong>${again ? t("Connect {name} again", { name: again.name }) : t("On the phone or tablet")}</strong>
      <ol>
        <li>${t("Join the same Wi-Fi as this PC.")}</li>
        <li>${t("Point the camera at the code and open the address it shows.")}</li>
        <li>${t("Tap “Start now”.")}</li>
      </ol>
      ${windows
        ? html`<p class="muted">${t("Windows asks the first time whether Libre Panel may use the network: allow it, for private networks.")}</p>`
        : null}
      ${way
        ? html`<p class="phone-typed">
            <span>${t("Or type this in its browser:")}</span>
            <span class="mono" data-url>${way.url}</span>
            ${pairing.named ? html`<span class="muted">${t("or")}</span><span class="mono" data-named>${pairing.named}</span>` : null}
          </p>`
        : html`<${Note} tone="warn">${t("This PC is in no home network right now.")}<//>`}
      <p class="phone-code"><span class="muted">${t("Code")}</span> <b class="mono" data-code>${pairing.code}</b></p>
      ${ways.length > 1
        ? html`<${Select}
            label=${t("This PC's address")}
            value=${way.url}
            onChange=${setChosen}
            options=${ways.map((one) => ({ value: one.url, label: `${one.url.slice(7, -1).split(":")[0]} · ${one.adapter}` }))}
          />`
        : null}
      <div class="phone-pairing-actions">
        <button type="button" class="btn" onClick=${() => act("cancel")}>${t("Cancel")}</button>
        <button type="button" class="btn" onClick=${() => act("pair", pairing.again ? { id: pairing.again } : {})}>${t("New code")}</button>
        <span class="muted" role="timer">${t("Good for {time} more, for one device", { time: clock(pairing.left_s) })}</span>
      </div>
    </div>
    ${pairing.nobody ? html`<${Hints} port=${port} windows=${windows} several=${ways.length > 1} />` : null}
  </div>`;
}

export function PhonesCard() {
  const state = useStore((s) => s.phones);
  const broken = useStore((s) => Boolean(s.settingsError)); // (no panel is added to it meanwhile)
  const [busy, setBusy] = useState(false);
  const open = Boolean(state?.pairing);
  // (looked at each second while a code is open, so that the phone's arrival shows at once)
  useEffect(() => {
    loadPhones();
    const timer = setInterval(() => !document.hidden && loadPhones(), open ? 1000 : 4000);
    return () => clearInterval(timer);
  }, [open]);
  // the phone that came in with the code: said, and the settings read again, its panel is there
  const last = useRef(null);
  useEffect(() => {
    const before = last.current;
    last.current = state;
    if (!before?.pairing || !state || state.pairing) return;
    const known = (phone) => before.phones.some((one) => one.id === phone.id && one.known && one.connected === phone.connected);
    const came = state.phones.find((phone) => phone.known && !known(phone));
    if (!came) return;
    toast(t("{name} is connected.", { name: came.name }), { kind: "success" });
    loadSettings();
    loadPanelInfo();
  }, [state]);
  if (state === undefined || broken) return null;
  const title = t("Phone or tablet as a panel");
  const text = t("An old phone or a tablet shows Libre Panel's screens in its browser, full screen. There is nothing to install on it.");
  if (!state) {
    return html`<${Card} id="phones" title=${title} text=${text}>
      <${SettingRow} title=${t("Connect a device")} hint=${t("For this Libre Panel has to run in the background: start it from the Start menu or your list of apps.")} />
    <//>`;
  }
  const { phones, place, on } = state;
  const full = place === "full";
  const pair = async () => {
    setBusy(true);
    await act("pair");
    setBusy(false);
  };
  const where = full
    ? t("Libre Panel drives at most {count} panels at once: remove one before you add a phone.", { count: state.most })
    : place === "first"
      ? t("There is no other panel: it becomes your first one.")
      : t("It is added to your other panels, with a theme of its own.");
  return html`<${Card} id="phones" title=${title} text=${text}>
    ${state.problem
      ? html`<div class="settings-row"><${Note} tone="error">${state.problem}<//></div>
          <${SettingRow} title=${t("Port for phones")} hint=${t("From 1024 to 65535. Devices that are connected already need a new code after a change.")}>
            <${CommitField} label=${t("Port for phones")} value=${String(state.port)} mono class="phone-port"
              onCommit=${(port) => act("port", { port: Number(port) || 0 })} />
          <//>`
      : null}
    ${open
      ? html`<${Pairing} state=${state} />`
      : html`<${SettingRow} title=${t("Connect a device")} hint=${where} data-connect>
          <button type="button" class="btn btn-primary" disabled=${busy || full} onClick=${pair}>${t("Show the code")}</button>
        <//>`}
    ${phones.map((phone) => html`<${PhoneRow} key=${phone.id} phone=${phone} busy=${open} />`)}
    ${phones.length
      ? html`<${SettingRow} title=${t("Phones may connect")} hint=${t("Off: this PC no longer answers them, and they stay known.")}>
          <${Toggle} label=${t("Phones may connect")} checked=${on} onChange=${(value) => act(value ? "on" : "off")} />
        <//>`
      : null}
    <div class="settings-row phone-caution"><${Note}>
      ${t("Good to know: every device in your network can open the phones' page, and what a panel shows, titles of music too, goes over it unencrypted. Use it only in a network of your own, not in one you share with strangers, and never forward its port in your router.")}
    <//></div>
  <//>`;
}
