// "Design with your AI assistant" on Start → Themes: Libre Panel's tools (`libre-panel mcp`,
// rust/app/src/mcp.rs) for the assistant a person already has. Whether Claude Code, Codex and
// Claude Desktop are here and know them, a click that adds them and one that takes them out
// again, and how to do it by hand (/api/assistants, mcp_setup.rs). Closed until it is opened:
// only then are the three looked for.

import { endpoints } from "../../core/api.js";
import { t } from "../../core/i18n.js";
import { html, useEffect, useRef, useState } from "../../lib/preact.js";
import { Icon } from "../../ui/icons.js";
import { toast, toastError } from "../../ui/toast.js";
import { Status, copyText } from "../settings/parts.js";

const NAMES = { claude: "Claude Code", codex: "Codex", desktop: "Claude Desktop" };

/** The address that opens the section: #/home/themes/your-assistant. */
export const ASSISTANT = "your-assistant";

function Line({ text, label }) {
  return html`<div class="command-row">
    <pre class="command" tabindex="0">${text}</pre>
    <button type="button" class="btn" aria-label=${label} onClick=${() => copyText(text)}>${t("Copy")}</button>
  </div>`;
}

/** What the person does by hand: the command, or the entry and the file it goes into. */
function ByHand({ program, state }) {
  const name = NAMES[program];
  const label = t("Copy it for {name}", { name });
  return html`<details class="assistant-hand">
    <summary>${t("Do it by hand")}</summary>
    ${state.command
      ? html`<p class="muted">${t("In a terminal:")}</p>
          <${Line} text=${state.command} label=${label} />
          <p class="muted">${t("And to take it out again:")}</p>
          <${Line} text=${state.removal} label=${t("Copy it for {name}", { name })} />`
      : html`<p class="muted">${t("In {file}, beside what is there:", { file: state.file })}</p>
          <${Line} text=${state.entry} label=${label} />`}
  </details>`;
}

function Program({ program, state, busy, change }) {
  const name = NAMES[program];
  const status = state.problem
    ? html`<${Status} tone="error">${t("{file} cannot be read: {error}", { file: state.file, error: state.problem })}<//>`
    : state.elsewhere
      ? html`<${Status} tone="warn">${t("Set up for a Libre Panel in another place")}<//>`
      : state.set
        ? html`<${Status} tone="ok">${t("Knows Libre Panel's tools")}<//>`
        : html`<${Status}>${state.found ? t("Not set up yet") : t("Not found on this PC")}<//>`;
  const add = html`<button type="button" class="btn btn-primary" disabled=${busy || !state.can}
    onClick=${() => change(program, "add")}>${state.elsewhere ? t("Set up again") : t("Set up")}</button>`;
  return html`<div class="assistant-row" data-assistant=${program}>
    <div class="assistant-head">
      <span class="assistant-name"><strong>${name}</strong>${status}</span>
      ${state.can
        ? html`<span class="assistant-buttons">
            ${state.set && !state.elsewhere ? null : add}
            ${state.set
              ? html`<button type="button" class="btn" disabled=${busy} onClick=${() => change(program, "remove")}>${t("Remove")}</button>`
              : null}
          </span>`
        : null}
    </div>
    ${state.found && !state.can && !state.problem
      ? html`<p class="muted">${t("Its program is not on this PC's PATH: add the tools by hand.")}</p>`
      : null}
    <${ByHand} program=${program} state=${state} />
  </div>`;
}

export function AssistantSection({ asked }) {
  const [open, setOpen] = useState(asked);
  const [info, setInfo] = useState(null); // the three programs; null while they are looked for
  const [busy, setBusy] = useState(false);
  const section = useRef(null);
  useEffect(() => {
    if (!asked) return;
    setOpen(true);
    section.current?.scrollIntoView({ block: "start" });
  }, [asked]);
  useEffect(() => {
    if (open) endpoints.assistants().then(setInfo).catch(toastError);
  }, [open]);
  const change = async (program, action) => {
    const name = NAMES[program];
    setBusy(true);
    try {
      setInfo(await endpoints.setAssistant(program, action));
      const said =
        action === "remove"
          ? t("Libre Panel's tools are out of {name}'s settings.", { name })
          : program === "desktop"
            ? t("{name} knows Libre Panel's tools once you quit it and start it again.", { name })
            : t("{name} knows Libre Panel's tools from its next session on.", { name });
      toast(said, { kind: "success" });
    } catch (error) {
      toastError(error);
    } finally {
      setBusy(false);
    }
  };
  const body = html`<div id="your-assistant" class="community-body assistant-body">
    <p>${t("Say, for example: “Make me a theme for my panel like an old tube radio, amber on black, with the processor as a dial.” The assistant makes it, looks at the picture, corrects it and shows it on the panel; your other themes stay as they are.")}</p>
    <p class="muted">${t("Libre Panel contains no AI and sends nothing itself. What you write, the theme and its pictures with made-up readings go to the maker of your assistant; your PC's real readings only if you ask for them.")}</p>
    ${info
      ? Object.keys(NAMES).map(
          (program) => html`<${Program} key=${program} program=${program} state=${info[program]} busy=${busy} change=${change} />`,
        )
      : html`<p class="community-note muted" role="status">${t("Looking for your assistants…")}</p>`}
    <p class="muted">${t("Another assistant that speaks the Model Context Protocol (MCP) takes the same command.")}</p>
  </div>`;
  return html`<section class="community-themes assistant-section" ref=${section}>
    <button type="button" class="community-toggle" aria-expanded=${String(open)}
      aria-controls=${open ? "your-assistant" : undefined} onClick=${() => setOpen(!open)}>
      <${Icon} name=${open ? "chevron-down" : "chevron-right"} size=${16} />
      <span class="community-text">
        <span class="community-title"><strong>${t("Design with your AI assistant")}</strong></span>
        <span class="community-lead">${t("Tell Claude Code, Codex or Claude Desktop what your panel should look like, and watch it appear.")}</span>
      </span>
    </button>
    ${open ? body : null}
  </section>`;
}
