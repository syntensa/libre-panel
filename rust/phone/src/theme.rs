//! A theme as the messages carry it: every field as it is, to the bit. (Not theme.json: that
//! would be read, checked and completed anew, and the phone decides nothing by itself.)

use lp_py::{Dict, Value};
use lp_theme::model::LightField;
use lp_theme::Theme;

fn text(text: &Option<String>) -> Value {
    text.clone().map_or(Value::None, Value::Str)
}

fn table(table: &Option<Dict>) -> Value {
    table.clone().map_or(Value::None, Value::Dict)
}

fn texts(texts: &[String]) -> Value {
    Value::List(texts.iter().cloned().map(Value::Str).collect())
}

/// The theme as a table of its fields (its folder and its warnings are left out).
pub fn written(theme: &Theme) -> Value {
    let widgets = theme.widgets.iter().cloned().map(Value::Dict).collect();
    let gradient = theme.background_gradient.as_ref();
    let field = theme.background_field.as_ref();
    let fields: [(&str, Value); 26] = [
        ("name", theme.name.clone().into()),
        ("width", theme.width.into()),
        ("height", theme.height.into()),
        ("widgets", Value::List(widgets)),
        ("author", theme.author.clone().into()),
        ("license", theme.license.clone().into()),
        ("description", theme.description.clone().into()),
        ("collection", theme.collection.clone().into()),
        ("background_color", theme.background_color.clone().into()),
        ("background_image", text(&theme.background_image)),
        (
            "background_gradient",
            gradient.map_or(Value::None, |(a, b)| texts(&[a.clone(), b.clone()])),
        ),
        (
            "background_direction",
            theme.background_direction.clone().into(),
        ),
        (
            "background_field",
            field.map_or(Value::None, |f| {
                texts(&[
                    f.look.clone(),
                    f.moves.clone(),
                    f.load.clone(),
                    f.colours.clone(),
                ])
            }),
        ),
        ("refresh_ms", theme.refresh_ms.clone()),
        ("model", theme.model.clone().into()),
        ("palette", Value::Dict(theme.palette.clone())),
        ("font", theme.font.clone().into()),
        ("smoothing_ms", theme.smoothing_ms.into()),
        ("shine", theme.shine.as_deref().map_or(Value::None, texts)),
        ("screen", table(&theme.screen)),
        ("toast", Value::Dict(theme.toast.clone())),
        ("grid", table(&theme.grid)),
        ("style", table(&theme.style)),
        ("look", Value::Dict(theme.look.clone())),
        ("switches", Value::Dict(theme.switches.clone())),
        ("detached", Value::Dict(theme.detached.clone())),
    ];
    let fields = fields.into_iter();
    Value::Dict(
        fields
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

/// The theme of such a table, in the folder `root`.
pub fn read(mut fields: Dict, root: std::path::PathBuf) -> Result<Theme, String> {
    let missing = |key: &str| format!("the theme's {key} is not told");
    let mut take = |key: &str| fields.shift_remove(key).unwrap_or(Value::None);
    let text = |key: &str, value: Value| match value {
        Value::Str(text) => Ok(text),
        _ => Err(missing(key)),
    };
    let or_none = |value: Value| match value {
        Value::Str(text) => Some(text),
        _ => None,
    };
    let table = |value: Value| match value {
        Value::Dict(table) => Some(table),
        _ => None,
    };
    let number = |key: &str, value: Value| match value {
        Value::Int(n) => i64::try_from(n).map_err(|_| missing(key)),
        _ => Err(missing(key)),
    };
    let texts = |value: Value| match value {
        Value::List(items) => items.into_iter().map(or_none).collect::<Option<Vec<_>>>(),
        _ => None,
    };
    let widgets = match take("widgets") {
        Value::List(items) => items.into_iter().filter_map(table).collect(),
        _ => return Err(missing("widgets")),
    };
    let field = texts(take("background_field")).and_then(|field| {
        let mut field = field.into_iter();
        Some(LightField {
            look: field.next()?,
            moves: field.next()?,
            load: field.next()?,
            colours: field.next()?,
        })
    });
    let gradient = texts(take("background_gradient"));
    Ok(Theme {
        name: text("name", take("name"))?,
        width: number("width", take("width"))?,
        height: number("height", take("height"))?,
        widgets,
        author: text("author", take("author"))?,
        license: text("license", take("license"))?,
        description: text("description", take("description"))?,
        collection: text("collection", take("collection"))?,
        background_color: text("background_color", take("background_color"))?,
        background_image: or_none(take("background_image")),
        background_gradient: gradient.and_then(|colours| {
            let mut colours = colours.into_iter();
            colours.next().zip(colours.next())
        }),
        background_direction: text("background_direction", take("background_direction"))?,
        background_field: field,
        refresh_ms: take("refresh_ms"),
        model: text("model", take("model"))?,
        palette: table(take("palette")).ok_or_else(|| missing("palette"))?,
        font: text("font", take("font"))?,
        smoothing_ms: number("smoothing_ms", take("smoothing_ms"))?,
        shine: texts(take("shine")),
        screen: table(take("screen")),
        toast: table(take("toast")).ok_or_else(|| missing("toast"))?,
        grid: table(take("grid")),
        style: table(take("style")),
        look: table(take("look")).ok_or_else(|| missing("look"))?,
        switches: table(take("switches")).ok_or_else(|| missing("switches"))?,
        detached: table(take("detached")).ok_or_else(|| missing("detached"))?,
        root: Some(root),
        warnings: Vec::new(),
    })
}
