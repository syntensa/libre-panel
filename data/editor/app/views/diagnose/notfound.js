// Status → Diagnose → My panel is not found: what is plugged in on USB, as the system lists it
// (/api/devices, panel_report.rs), to copy into the project's form for a panel Libre Panel does not
// know. Asked for on a click alone, and nothing is sent to a device. The search and the notice "No
// panel found" lead here.

import { endpoints } from "../../core/api.js";
import { t } from "../../core/i18n.js";
import { html, useState } from "../../lib/preact.js";
import { navigate } from "../../shell/views.js";
import { Icon } from "../../ui/icons.js";
import { toastError } from "../../ui/toast.js";
import { copyText } from "../settings/parts.js";

/** Shows the card, wherever the person is (the page is drawn first). */
export function toNotFound(tries = 20) {
  if (tries === 20) navigate("live", "diagnose");
  const card = document.getElementById("diagnose-notfound");
  if (card) card.scrollIntoView({ block: "center" });
  else if (tries) setTimeout(() => toNotFound(tries - 1), 50);
}

export function NotFound() {
  const [data, setData] = useState(null);
  const [busy, setBusy] = useState(false);
  const look = async (all) => {
    setBusy(true);
    try {
      setData({ ...(await endpoints.plugged(all)), all });
    } catch (error) {
      toastError(error);
    } finally {
      setBusy(false);
    }
  };
  let body;
  if (!data) {
    body = html`<div class="diagnose-actions">
      <button type="button" class="btn" data-notfound="show" disabled=${busy} onClick=${() => look(false)}>${busy ? t("Looking …") : t("Show what is plugged in")}</button>
    </div>`;
  } else {
    body = html`<div class="doctor-report"><pre tabindex="0" aria-label=${t("What is connected")}>${data.text}</pre></div>
      <div class="diagnose-actions">
        <a class="btn btn-primary" data-notfound="form" href=${data.form} target="_blank" rel="noopener noreferrer">
          ${t("Open the report form")}<${Icon} name="external" size=${14} />
        </a>
        <button type="button" class="btn" data-notfound="copy" onClick=${() => copyText(data.text)}>${t("Copy the report")}</button>
        <button type="button" class="link-btn" data-notfound="again" disabled=${busy} onClick=${() => look(false)}>${t("Look again")}</button>
        ${data.left_out && !data.all ? html`<button type="button" class="link-btn" data-notfound="all" disabled=${busy} onClick=${() => look(true)}>${t("List everything on USB")}</button>` : null}
      </div>
      <p class="muted diagnose-hint">${data.filled ? t("The form on GitHub opens with this filled in.") : t("This is too long to fill in the form with it: copy the report and paste it there.")} ${t("What helps too: the name of the program the maker has for the panel, a photo of the panel and of the label on its back, its size in inches and in pixels.")}</p>
      <p class="muted diagnose-hint">${t("Everyone can read a report on GitHub. Serial numbers are not shown whole, your name and your folders are not in it; have a look before you send it.")}</p>`;
  }
  return html`<section class="settings-card diagnose-notfound" id="diagnose-notfound" aria-labelledby="diagnose-notfound-title">
    <div class="settings-card-head split">
      <div>
        <h2 id="diagnose-notfound-title">${t("My panel is not found")}</h2>
        <p>${t("Libre Panel does not know every panel. Plug yours in, and this shows what the system says of it: its USB ids, its connections, its driver. From that the project can tell what kind of panel it is. Nothing is sent to a device.")}</p>
      </div>
    </div>
    <div class="diagnose-body">${body}</div>
  </section>`;
}
