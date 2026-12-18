//! Integration tests for `Theme` loading — builtin defaults, user TOML files,
//! and Helix-compatible scope resolution.

use ratatui::style::{Color, Modifier, Style};
use tempfile::{NamedTempFile, TempDir};
use thrssty::theme::Theme;

// ── Builtin theme ─────────────────────────────────────────────────────────────

#[test]
fn builtin_theme_loads_without_panic() {
    let _ = Theme::load_builtin();
}

#[test]
fn builtin_theme_returns_non_default_style_for_known_scopes() {
    let theme = Theme::load_builtin();
    let bg = theme.style("ui.background");
    let text = theme.style("ui.text");
    // Both should be non-equal to the completely empty Style (each has at least one colour).
    assert!(bg != Style::default() && text != Style::default());
}

#[test]
fn unknown_scope_returns_default_style() {
    let theme = Theme::load_builtin();
    let s = theme.style("completely.unknown.scope.xyz");
    assert_eq!(s, Style::default());
}

// ── Load from file ────────────────────────────────────────────────────────────

#[test]
fn load_from_absent_path_falls_back_to_builtin() {
    let dir = TempDir::new().unwrap();
    let nonexistent = dir.path().join("no_such_theme_xyzzy.toml");
    let s = Theme::load(nonexistent.to_str().unwrap(), None);
    // Just verify it returns something usable (can call .style() without panic).
    let _ = s.style("ui.background");
}

#[test]
fn load_custom_theme_overrides_ui_text_colour() {
    let f = NamedTempFile::new().unwrap();
    // Scope definitions MUST come before [palette] in TOML — once [palette]
    // is opened, subsequent key-value pairs belong inside that table.
    std::fs::write(
        f.path(),
        r##"
"ui.text" = { fg = "myfg" }

[palette]
myfg = "#ff0000"
"##,
    )
    .unwrap();

    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let text_style = theme.style("ui.text");
    assert_eq!(text_style.fg, Some(Color::Rgb(255, 0, 0)));
}

#[test]
fn load_theme_by_name_from_user_dir() {
    let dir = TempDir::new().unwrap();
    let theme_path = dir.path().join("mytheme.toml");
    std::fs::write(
        &theme_path,
        r##"
"ui.text" = { fg = "accent" }

[palette]
accent = "#00ff00"
"##,
    )
    .unwrap();

    let theme = Theme::load("mytheme", Some(dir.path()));
    let text_style = theme.style("ui.text");
    assert_eq!(text_style.fg, Some(Color::Rgb(0, 255, 0)));
}

#[test]
fn user_default_theme_files_override_builtins() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("default_dark.toml"),
        r##""ui.text" = { fg = "#ff0000" }"##,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("default_light.toml"),
        r##""ui.text" = { fg = "#00ff00" }"##,
    )
    .unwrap();

    let dark = Theme::load("default_dark", Some(dir.path()));
    let light = Theme::load("default_light", Some(dir.path()));

    assert_eq!(dark.style("ui.text").fg, Some(Color::Rgb(255, 0, 0)));
    assert_eq!(light.style("ui.text").fg, Some(Color::Rgb(0, 255, 0)));
}

#[test]
fn missing_user_default_theme_falls_back_to_builtin() {
    let dir = TempDir::new().unwrap();

    for (name, builtin) in [
        ("default_dark", Theme::load_builtin_dark()),
        ("default_light", Theme::load_builtin_light()),
    ] {
        let theme = Theme::load(name, Some(dir.path()));
        assert_eq!(
            theme.style("ui.background"),
            builtin.style("ui.background"),
            "missing user file for {name}"
        );

        let without_user_dir = Theme::load(name, None);
        assert_eq!(
            without_user_dir.style("ui.background"),
            builtin.style("ui.background"),
            "no user directory for {name}"
        );
    }
}

#[test]
fn malformed_user_default_theme_falls_back_to_builtin() {
    let dir = TempDir::new().unwrap();

    for (name, builtin) in [
        ("default_dark", Theme::load_builtin_dark()),
        ("default_light", Theme::load_builtin_light()),
    ] {
        std::fs::write(dir.path().join(format!("{name}.toml")), "not valid TOML").unwrap();
        let theme = Theme::load(name, Some(dir.path()));

        assert_eq!(
            theme.style("ui.background"),
            builtin.style("ui.background"),
            "malformed user file for {name}"
        );
    }
}

// ── Helix scope auto-mapping ──────────────────────────────────────────────────

#[test]
fn helix_ui_background_maps_to_thrssty_background() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(
        f.path(),
        r##"
"ui.background" = { bg = "mybg" }

[palette]
mybg = "#1e1e2e"
"##,
    )
    .unwrap();

    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let bg = theme.style("ui.background");
    assert_eq!(bg.bg, Some(Color::Rgb(0x1e, 0x1e, 0x2e)));
}

#[test]
fn helix_ui_selection_maps_to_article_selected() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(
        f.path(),
        r##"
"ui.text" = { fg = "fg" }
"ui.selection" = { bg = "sel" }

[palette]
fg = "#cdd6f4"
sel = "#313244"
"##,
    )
    .unwrap();

    let theme = Theme::load(f.path().to_str().unwrap(), None);
    // `article.selected` should pick up the selection colour via auto-mapping
    // and keep a readable foreground when the theme's selection has only bg.
    let sel = theme.style("article.selected");
    assert_eq!(sel.bg, Some(Color::Rgb(0x31, 0x32, 0x44)));
    assert_eq!(sel.fg, Some(Color::Rgb(0xcd, 0xd6, 0xf4)));
}

// ── Palette hex colour parsing ────────────────────────────────────────────────

#[test]
fn palette_six_digit_hex_colour_parsed() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(
        f.path(),
        r##"
"ui.text" = { fg = "col" }

[palette]
col = "#aabbcc"
"##,
    )
    .unwrap();

    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let s = theme.style("ui.text");
    assert_eq!(s.fg, Some(Color::Rgb(0xaa, 0xbb, 0xcc)));
}

#[test]
fn palette_named_colour_parsed() {
    let f = NamedTempFile::new().unwrap();
    // No palette needed; use a terminal colour name directly.
    std::fs::write(f.path(), r#""ui.text" = { fg = "red" }"#).unwrap();

    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let s = theme.style("ui.text");
    assert_eq!(s.fg, Some(Color::Red));
}

#[test]
fn inline_hex_colour_without_palette_parsed() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r##""ui.text" = { fg = "#ff00ff" }"##).unwrap();

    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let s = theme.style("ui.text");
    assert_eq!(s.fg, Some(Color::Rgb(255, 0, 255)));
}

// ── Color name edge cases ──────────────────────────────────────────────────────

#[test]
fn named_color_grey_spelling_works() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r#""ui.text" = { fg = "grey" }"#).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    assert_eq!(theme.style("ui.text").fg, Some(Color::Gray));
}

#[test]
fn named_color_light_gray_maps_to_white() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r#""ui.text" = { fg = "light-gray" }"#).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    // light-gray → Color::White (brighter than Color::Gray)
    assert_eq!(theme.style("ui.text").fg, Some(Color::White));
}

#[test]
fn named_color_light_grey_maps_to_white() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r#""ui.text" = { fg = "light-grey" }"#).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    assert_eq!(theme.style("ui.text").fg, Some(Color::White));
}

#[test]
fn unknown_color_name_returns_reset() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r#""ui.text" = { fg = "notacolor" }"#).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    // Unknown color → Color::Reset (terminal default)
    assert_eq!(theme.style("ui.text").fg, Some(Color::Reset));
}

#[test]
fn hex_uppercase_is_parsed() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r##""ui.text" = { fg = "#AABBCC" }"##).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    assert_eq!(
        theme.style("ui.text").fg,
        Some(Color::Rgb(0xaa, 0xbb, 0xcc))
    );
}

#[test]
fn hex_mixed_case_is_parsed() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r##""ui.text" = { fg = "#AaBbCc" }"##).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    assert_eq!(
        theme.style("ui.text").fg,
        Some(Color::Rgb(0xaa, 0xbb, 0xcc))
    );
}

// ── Modifier parsing ──────────────────────────────────────────────────────────

#[test]
fn modifier_bold_applied() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r#""ui.text" = { modifiers = ["bold"] }"#).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    assert!(theme.style("ui.text").add_modifier == Modifier::BOLD);
}

#[test]
fn modifier_italic_applied() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(f.path(), r#""ui.text" = { modifiers = ["italic"] }"#).unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    assert!(theme.style("ui.text").add_modifier == Modifier::ITALIC);
}

#[test]
fn modifier_underline_both_spellings() {
    // Both "underlined" and "underline" are accepted.
    for spelling in &["underlined", "underline"] {
        let f = NamedTempFile::new().unwrap();
        std::fs::write(
            f.path(),
            format!(r#""ui.text" = {{ modifiers = ["{}"] }}"#, spelling),
        )
        .unwrap();
        let theme = Theme::load(f.path().to_str().unwrap(), None);
        assert!(
            theme
                .style("ui.text")
                .add_modifier
                .contains(Modifier::UNDERLINED),
            "spelling '{spelling}' should produce UNDERLINED modifier"
        );
    }
}

#[test]
fn multiple_modifiers_stacked() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(
        f.path(),
        r#""ui.text" = { modifiers = ["bold", "italic"] }"#,
    )
    .unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let m = theme.style("ui.text").add_modifier;
    assert!(m.contains(Modifier::BOLD), "bold should be set");
    assert!(m.contains(Modifier::ITALIC), "italic should be set");
}

#[test]
fn unknown_modifier_silently_ignored() {
    let f = NamedTempFile::new().unwrap();
    // "fakefmt" is not a recognized modifier; should not panic or affect the style.
    std::fs::write(
        f.path(),
        r#""ui.text" = { fg = "red", modifiers = ["fakefmt"] }"#,
    )
    .unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let s = theme.style("ui.text");
    assert_eq!(s.fg, Some(Color::Red));
    assert_eq!(
        s.add_modifier,
        Modifier::empty(),
        "unknown modifier should add nothing"
    );
}

// ── Palette lookup takes precedence ───────────────────────────────────────────

#[test]
fn palette_name_resolved_before_direct_color() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(
        f.path(),
        r##"
"ui.text" = { fg = "myalias" }

[palette]
myalias = "#003366"
"##,
    )
    .unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    assert_eq!(
        theme.style("ui.text").fg,
        Some(Color::Rgb(0x00, 0x33, 0x66))
    );
}

// ── Shipped example themes ────────────────────────────────────────────────────

#[test]
fn builtin_themes_define_open_scopes() {
    for theme in [Theme::load_builtin_dark(), Theme::load_builtin_light()] {
        let feed_open = theme.style("feed.open");
        let article_open = theme.style("article.open");
        assert_ne!(feed_open, Style::default());
        assert_ne!(article_open, Style::default());
        assert!(!feed_open.add_modifier.contains(Modifier::UNDERLINED));
        assert!(!article_open.add_modifier.contains(Modifier::UNDERLINED));
    }
}

#[test]
fn helix_fallback_derives_distinct_open_scopes() {
    let f = NamedTempFile::new().unwrap();
    std::fs::write(
        f.path(),
        r##"
"ui.text" = { fg = "#cccccc" }
"keyword" = { fg = "#ff0000" }

[palette]
"##,
    )
    .unwrap();
    let theme = Theme::load(f.path().to_str().unwrap(), None);
    let feed_open = theme.style("feed.open");
    let article_open = theme.style("article.open");
    assert_eq!(feed_open.fg, Some(Color::Rgb(255, 0, 0)));
    assert_eq!(article_open.fg, Some(Color::Rgb(255, 0, 0)));
    assert!(feed_open.add_modifier.contains(Modifier::BOLD));
    assert!(article_open.add_modifier.contains(Modifier::BOLD));
    assert!(!feed_open.add_modifier.contains(Modifier::UNDERLINED));
    assert!(!article_open.add_modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn default_theme_files_are_bundled_in_themes_directory() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("themes");
    let dark = Theme::load_from_file(&root.join("default_dark.toml"))
        .expect("default dark theme should load");
    let light = Theme::load_from_file(&root.join("default_light.toml"))
        .expect("default light theme should load");
    assert_ne!(dark.style("ui.background"), Style::default());
    assert_ne!(light.style("ui.background"), Style::default());
}

#[test]
fn shipped_example_themes_define_open_scopes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("themes");
    for name in [
        "default_dark.toml",
        "default_light.toml",
        "purple.toml",
        "matrix.toml",
        "base16-dark.toml",
    ] {
        let theme = Theme::load_from_file(&root.join(name)).expect("example theme should load");
        let feed_open = theme.style("feed.open");
        let article_open = theme.style("article.open");
        assert_ne!(
            feed_open,
            Style::default(),
            "{name} should define feed.open"
        );
        assert_ne!(
            article_open,
            Style::default(),
            "{name} should define article.open"
        );
        assert!(!feed_open.add_modifier.contains(Modifier::UNDERLINED));
        assert!(!article_open.add_modifier.contains(Modifier::UNDERLINED));
    }
}

#[test]
fn matrix_example_theme_loads_with_expected_colours() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("themes/matrix.toml");
    let theme = Theme::load_from_file(&path).expect("matrix example theme should load");

    assert_eq!(
        theme.style("ui.background").bg,
        Some(Color::Rgb(0x0a, 0x0e, 0x0a))
    );
    assert_eq!(
        theme.style("ui.text").fg,
        Some(Color::Rgb(0x62, 0xff, 0x94))
    );

    let link = theme.style("article.link");
    assert_eq!(link.fg, Some(Color::Rgb(0x30, 0xb3, 0xff)));
    assert!(link.add_modifier.contains(Modifier::UNDERLINED));

    // The selected row must stand out: dark ink on a solid green bar.
    let selected = theme.style("article.selected");
    assert_eq!(selected.fg, Some(Color::Rgb(0x0a, 0x0e, 0x0a)));
    assert_eq!(selected.bg, Some(Color::Rgb(0x2e, 0xff, 0x6a)));

    // Key chips use the same cyan as category headers.
    assert_eq!(
        theme.style("ui.statusline.key").fg,
        Some(Color::Rgb(0x00, 0xef, 0xff))
    );
}
