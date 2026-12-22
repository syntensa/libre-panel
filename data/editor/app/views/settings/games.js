// Settings → Game mode and more → Game mode: a theme for a game ([modes.game.themes] in
// config.toml). Each game that has one is a row, its theme chosen from the list the pages use;
// a new one is typed, or picked from the games Libre Panel knows already (the one that runs
// first, then those played, then those installed: /api/game-themes).

import { normalTheme } from "../../core/actions.js";
import { endpoints } from "../../core/api.js";
import { t } from "../../core/i18n.js";
import { store } from "../../core/state.js";
import { html, useEffect, useRef, useState } from "../../lib/preact.js";
import { IconButton } from "../../ui/controls.js";
import { Icon } from "../../ui/icons.js";
import { toastError } from "../../ui/toast.js";
import { PageThemeSelect } from "../design/pages.js";
import { SettingRow } from "./parts.js";

/** The theme a new game starts with: what game mode shows now, so that nothing changes on the
 * panel until another is chosen; one that is there. */
function firstTheme(page) {
  const there = new Set(store.get().themes.map((item) => item.id));
  return [page.theme, normalTheme(), ...(page.suggested || [])].find((id) => there.has(id));
}

/** One game, its name in whatever case. */
const same = (one, other) => one.toLowerCase() === other.toLowerCase();

/** The games with a theme of their own. `page`: game mode's page; `running`: the game the
 * service found, if any (another one: the list to choose from is asked for anew). */
export function GameThemes({ page, running }) {
  const [state, setState] = useState(null);
  const [name, setName] = useState("");
  const list = useRef(null);
  const added = useRef(null); // the game just added: its theme is chosen next
  useEffect(() => {
    let alive = true;
    endpoints
      .gameThemes()
      .then((data) => alive && setState(data))
      .catch(toastError);
    return () => {
      alive = false;
    };
  }, [running]);
  const choose = (game) => {
    const row = [...(list.current?.children || [])].find((item) => same(item.dataset.game, game));
    row?.querySelector("select")?.focus();
  };
  useEffect(() => {
    if (added.current) choose(added.current);
    added.current = null;
  }, [state]);
  if (!state) return null;
  const set = async (game, theme) => {
    try {
      setState(await endpoints.setGameTheme(game, theme));
      return true;
    } catch (error) {
      toastError(error);
      return false;
    }
  };
  const add = async (event) => {
    event.preventDefault();
    const game = name.trim();
    if (state.themes.some((item) => same(item.game, game))) { // (it has one: that is chosen)
      setName("");
      choose(game);
      return;
    }
    const theme = firstTheme(page);
    if (!game || !theme) return;
    added.current = game;
    if (await set(game, theme)) setName("");
    else added.current = null;
  };
  return html`<${SettingRow} stacked class="game-themes" title=${t("A theme for a game")}
      hint=${t("Shown while that game runs; every other game shows the one above. The game by its name, or by its program's file (game.exe).")}>
    ${state.themes.length
      ? html`<ul class="game-theme-list" ref=${list} aria-label=${t("Games with a theme of their own")}>
          ${state.themes.map(
            ({ game, theme, missing }) => html`<li key=${game} data-game=${game}>
              <span class="game-theme-name" title=${game}>${game}</span>
              <${PageThemeSelect} page="game" theme=${theme} suggested=${page.suggested || []} normal=${false} missing=${missing}
                label=${t("Theme for {name}", { name: game })} onChoose=${(id) => set(game, id)} />
              <${IconButton} icon="close" label=${t("Remove {name}", { name: game })} onClick=${() => set(game, null)} />
            </li>`,
          )}
        </ul>`
      : null}
    <form class="game-theme-add" onSubmit=${add}>
      <input type="text" class="input" list="games-known" aria-label=${t("Name of a game")} placeholder=${t("Name of a game")}
        value=${name} maxlength="120" autocomplete="off" spellcheck="false" onInput=${(event) => setName(event.currentTarget.value)} />
      <datalist id="games-known">
        ${state.games.map((game) => html`<option key=${game} value=${game} label=${game === state.running ? t("runs now") : undefined}></option>`)}
      </datalist>
      <button type="submit" class="btn" disabled=${!name.trim()}><${Icon} name="plus" size=${15} /> ${t("Add")}</button>
    </form>
  <//>`;
}
