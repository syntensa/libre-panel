//! A theme on a phone or tablet: laid out on the whole screen as it is held,
//! where a panel of that shape would show it in the middle; and which theme one shows when
//! config.toml names none.

use std::path::{Path, PathBuf};

use lp_devices::phone::model_of;
use lp_theme::adapt::laid_out;
use lp_theme::versions::{find_theme, theme_for, Places};
use lp_theme::{load_theme, Env, Theme};

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

fn places() -> Places {
    Places {
        user: PathBuf::from("/none"),
        plugins: Vec::new(),
        builtin: data().join("themes"),
    }
}

/// `name` as the loop lays it out for frames of `size` on `model`, and the version it is of.
fn shown(name: &str, size: (i64, i64), model: &str) -> (Theme, String) {
    let env = Env {
        fonts_dir: data().join("fonts"),
    };
    let way = if size.1 > size.0 {
        "portrait"
    } else {
        "landscape"
    };
    let version = theme_for(name, way, Some(size), &places());
    let folder = find_theme(&version, &places()).unwrap();
    let theme = load_theme(&folder, &env).unwrap();
    let theme = laid_out(&theme, Some(size), model, &places().builtin, &env).unwrap();
    let of = theme.root.as_deref().and_then(Path::file_name).unwrap();
    let of = of.to_string_lossy().into_owned();
    (theme, of)
}

#[test]
fn a_theme_fills_a_phone_however_it_is_held() {
    // (CSS pixels upright: a phone of today, an old one, one behind the browser's bars, a
    // folded-out one, two tablets)
    let screens = [
        (390.0, 844.0),
        (375.0, 667.0),
        (390.0, 664.0),
        (653.0, 841.0),
        (820.0, 1180.0),
        (768.0, 1024.0),
    ];
    for name in [
        "lumen", "lumen-v2", "arena", "encore", "almanac", "nimbus", "studio", "terra",
    ] {
        for (w, h) in screens {
            let (model, _) = model_of(w, h, 2.0).unwrap();
            let standing = model.size("portrait");
            let (theme, of) = shown(name, standing, model.id);
            assert_eq!(
                (theme.width, theme.height),
                standing,
                "{name} on {}",
                model.id
            );
            assert_eq!(of, format!("{name}-vertical"), "on {}", model.id);
            let lying = model.size("landscape");
            let (theme, of) = shown(name, lying, model.id);
            assert_eq!((theme.width, theme.height), lying, "{name} on {}", model.id);
            // (made for a panel that lies, and for none that is round)
            assert!(
                !of.ends_with("-vertical") && !of.ends_with("480x480"),
                "{of}"
            );
        }
    }
    // Libre Default (480x320) has no version that stands: it goes across the middle of a phone
    // that does, as wide as that
    let (model, _) = model_of(390.0, 844.0, 2.0).unwrap();
    let (width, height) = model.size("portrait");
    let (theme, _) = shown("libre-default", (width, height), model.id);
    assert_eq!(theme.width, width);
    assert!(
        (theme.width * 320 - theme.height * 480).abs() <= 480,
        "{}",
        theme.height
    );
}

#[test]
fn a_panel_of_such_a_shape_shows_what_it_did_and_a_preview_what_the_phone_does() {
    // (a size no other test's phone has)
    let size = (640, 1480);
    let (theme, _) = shown("lumen", size, "custom");
    assert_eq!(
        (theme.width, theme.height),
        (480, 1920),
        "no phone was here"
    );
    let (model, upright) = model_of(320.0, 740.0, 2.0).unwrap();
    assert!(upright && model.size("portrait") == size, "{}", model.id);
    let (theme, _) = shown("lumen", size, "custom");
    assert_eq!(
        (theme.width, theme.height),
        size,
        "a preview of the phone's screen"
    );
}

#[test]
fn a_phone_shows_lumen_where_no_theme_is_chosen() {
    let theme = |model| lp_theme::defaults::default_theme(model, &places());
    let (phone, _) = model_of(390.0, 844.0, 3.0).unwrap();
    let (tablet, _) = model_of(1180.0, 820.0, 2.0).unwrap();
    assert_eq!(
        (theme(Some(phone)), theme(Some(tablet))),
        ("lumen", "lumen")
    );
    assert_eq!(theme(None), "libre-default");
    assert_eq!(
        theme(lp_devices::models::find_model("turing-5")),
        "libre-default"
    );
}
