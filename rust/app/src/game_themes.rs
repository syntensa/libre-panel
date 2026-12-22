//! The themes games have of their own, for Settings (`/api/game-themes`): read from
//! config.toml's `[modes.game.themes]` and written to it one game at a time, with the games
//! Libre Panel knows to choose from: the one that runs, those played last (the memory service
//! keeps them) and those the game service found installed. Nothing is looked for here: what
//! is not known already is not offered, and a game's name can always be typed.

use lp_config::edit::Change;
use lp_config::{same_game, Config};
use lp_py::toml::Toml;
use lp_py::{Dict, Value};
use lp_theme::versions;

use crate::settings::{Refusal, Settings};

const TABLE: &str = "modes.game.themes";
const MODE: &str = "game";
/// how long a game's name may be
const LONGEST: usize = 120;

type Answer = Result<Value, Refusal>;

fn refusal(message: impl Into<String>, status: u16) -> Refusal {
    Refusal {
        message: message.into(),
        status,
    }
}

fn texts(value: Option<&Value>) -> Vec<String> {
    let items = value.and_then(Value::as_list).unwrap_or(&[]);
    let items = items.iter().filter_map(Value::as_str);
    items.map(str::to_string).collect()
}

/// The games to offer, each once: the one that runs (by its `running` names), those `played`,
/// the newest first, and those `installed`; without those that have a theme already.
fn offered(
    config: &Config,
    running: &[String],
    played: Vec<String>,
    installed: Vec<String>,
) -> Vec<String> {
    let mode = config.modes.get(MODE).cloned().unwrap_or_default();
    let name = running.first().cloned();
    let runs = name.filter(|_| mode.theme_of(running).is_none());
    let mut games: Vec<String> = Vec::new();
    for game in runs.into_iter().chain(played).chain(installed) {
        let known = |other: &String| same_game(other, &game);
        if !mode.themes.keys().any(known) && !games.iter().any(known) {
            games.push(game);
        }
    }
    games
}

impl Settings<'_> {
    /// `{themes, running, games}`: each game with a theme of its own (`game` as config.toml
    /// has it, `theme`, and `missing` where that theme is not installed), the name of the game
    /// that runs (None: none does), and the games to offer.
    pub fn game_themes(&self) -> Answer {
        let config = lp_config::load_config(self.config_file, lp_config::platform())
            .map_err(|why| refusal(why.msg, 409))?;
        let places = self.home.places();
        let mode = config.modes.get(MODE);
        let themes = (mode.iter().flat_map(|mode| &mode.themes))
            .filter(|(_, theme)| !theme.is_empty())
            .map(|(game, theme)| {
                let missing = versions::find_theme(theme, &places).is_err();
                let mut row = Dict::default();
                row.insert("game".into(), Value::Str(game.clone()));
                row.insert("theme".into(), Value::Str(theme.clone()));
                row.insert("missing".into(), Value::Bool(missing));
                Value::Dict(row)
            })
            .collect();
        let service = (self.controls.as_ref()).and_then(|app| app.service_status(MODE));
        let told = |key: &str| match &service {
            Some(Value::Dict(told)) => texts(told.get(key)),
            _ => Vec::new(),
        };
        let running = told("running");
        let played = crate::history::played(&crate::history::database(&config));
        let games = offered(&config, &running, played, told("games"));
        let mut answer = Dict::default();
        answer.insert("themes".into(), Value::List(themes));
        answer.insert(
            "running".into(),
            running.first().cloned().map_or(Value::None, Value::Str),
        );
        answer.insert(
            "games".into(),
            Value::List(games.into_iter().map(Value::Str).collect()),
        );
        Ok(Value::Dict(answer))
    }

    /// `{"game": "Elden Ring", "theme": "arena-v2"}`: the theme that game has of its own,
    /// written to config.toml; `"theme": null` takes the game out. A game that is there under
    /// the same name in another case is that one.
    pub fn set_game_theme(&self, asked: &Value) -> Answer {
        let expected = "expected {\"game\": its name, \"theme\": a theme's name, or null}";
        let Value::Dict(asked) = asked else {
            return Err(refusal(expected, 400));
        };
        let game = asked.get("game").and_then(Value::as_str).map(lp_py::strip);
        let Some(game) = game.filter(|game| !game.is_empty()) else {
            return Err(refusal(expected, 400));
        };
        if game.chars().count() > LONGEST || game.chars().any(char::is_control) {
            return Err(refusal(
                format!("game: one line of at most {LONGEST} characters"),
                400,
            ));
        }
        let theme = match asked.get("theme") {
            Some(Value::None) => None,
            Some(Value::Str(theme)) if !theme.is_empty() => {
                versions::find_theme(theme, &self.home.places())
                    .map_err(|why| refusal(why.msg, 400))?;
                Some(theme.clone())
            }
            _ => return Err(refusal(expected, 400)),
        };
        let config = lp_config::load_config(self.config_file, lp_config::platform())
            .map_err(|why| refusal(why.msg, 409))?;
        let mode = config.modes.get(MODE);
        let mut kept = mode.iter().flat_map(|mode| mode.themes.keys());
        let written = match mode.is_some_and(|mode| mode.themes.contains_key(game)) {
            true => Some(game.to_string()),
            false => kept.find(|other| same_game(other, game)).cloned(),
        };
        // (one that is not there is not taken out: the file stays as it is)
        if theme.is_some() || written.is_some() {
            let game = written.unwrap_or_else(|| game.to_string());
            let change = Change::Entry(TABLE.into(), game, theme.map(Toml::Str));
            lp_config::edit::edit_config(&[change], self.config_file, lp_config::platform())
                .map_err(|why| refusal(why.msg, 409))?;
        }
        self.game_themes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn the_games_offered_begin_with_the_one_that_runs_and_name_each_once() {
        let config = |themes: &str| {
            let text = format!("[modes.game.themes]\n{themes}");
            let data = lp_py::toml::loads(&text).unwrap();
            lp_config::parse_config(&data, None, "linux").unwrap()
        };
        let running = names(&["Hades", "hades.exe", "steam:1145360"]);
        let played = || names(&["Celeste", "HADES", "Portal 2"]);
        let installed = || names(&["Balatro", "Hades", "portal 2", "Terraria"]);
        let of = |themes: &str, running: &[String]| {
            offered(&config(themes), running, played(), installed())
        };
        assert_eq!(
            of("", &running),
            names(&["Hades", "Celeste", "Portal 2", "Balatro", "Terraria"])
        );
        // without those that have a theme, in whatever case
        assert_eq!(
            of("'celeste' = 'a'\n'TERRARIA' = 'b'", &[]),
            names(&["HADES", "Portal 2", "Balatro"])
        );
        // the one that runs is not offered first where its program has a theme
        assert_eq!(
            of("'hades.exe' = 'a'", &running),
            names(&["Celeste", "Portal 2", "Balatro", "Terraria"])
        );
    }
}
