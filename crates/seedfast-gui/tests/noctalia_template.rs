#![allow(clippy::unwrap_used)]

use std::path::Path;

use egui::Color32;
use seedfast_gui::theme::{ThemeChoice, Themes};

const SAMPLE: Color32 = Color32::from_rgb(0x33, 0x66, 0x99);

/// What Noctalia does to a template, with one colour for every placeholder.
fn rendered(template: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let end = rest[start..].find("}}").unwrap();
        out.push_str(&rest[..start]);
        out.push_str("#336699");
        rest = &rest[start + end + 2..];
    }
    out.push_str(rest);
    out
}

fn load(name: &str) -> seedfast_gui::theme::Palette {
    let template = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contrib/noctalia/seedfast")
        .join(name);
    let text = std::fs::read_to_string(template).unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("noctalia.json"), rendered(&text)).unwrap();
    let themes = Themes::load(dir.path());
    assert_eq!(themes.errors(), &[] as &[String]);
    assert_eq!(themes.names(), ["noctalia.json"]);
    *themes.resolve(&ThemeChoice::Named("noctalia.json".to_owned()), true)
}

fn assert_every_colour_comes_from_the_template(
    palette: &seedfast_gui::theme::Palette,
    shadow_alpha: u8,
) {
    let opaque = [
        ("window", palette.window),
        ("panel", palette.panel),
        ("surface", palette.surface),
        ("surface_hover", palette.surface_hover),
        ("surface_active", palette.surface_active),
        ("outline", palette.outline),
        ("text", palette.text),
        ("secondary", palette.secondary),
        ("dim", palette.dim),
        ("accent", palette.accent),
        ("accent_hover", palette.accent_hover),
        ("on_accent", palette.on_accent),
        ("danger", palette.danger),
        ("warning", palette.warning),
        ("overlay", palette.overlay),
    ];
    for (name, colour) in opaque {
        assert_eq!(colour, SAMPLE, "{name}");
    }
    assert_eq!(
        palette.shadow,
        Color32::from_rgba_unmultiplied(0x33, 0x66, 0x99, shadow_alpha),
        "shadow"
    );
}

#[test]
fn the_dark_template_loads_as_a_dark_palette() {
    let palette = load("seedfast-dark.json");
    assert!(palette.dark);
    assert_every_colour_comes_from_the_template(&palette, 0x80);
}

#[test]
fn the_light_template_loads_as_a_light_palette() {
    let palette = load("seedfast-light.json");
    assert!(!palette.dark);
    assert_every_colour_comes_from_the_template(&palette, 0x33);
}
