use std::process::Command;

#[test]
fn help_lists_user_default_theme_before_fallback() {
    let output = Command::new(env!("CARGO_BIN_EXE_thrssty"))
        .arg("--help")
        .output()
        .expect("thrssty --help should run");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("help output should be UTF-8");
    assert!(
        stdout.contains("3. User-written default theme, then built-in fallback"),
        "help output did not describe user default precedence:\n{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn init_creates_expected_files_and_skips_existing_on_rerun() {
    use ratatui::style::Style;
    use tempfile::TempDir;
    use thrssty::theme::Theme;

    let temp = TempDir::new().expect("temp dir should be created");
    let home = temp.path().join("home");
    let xdg_config = temp.path().join("xdg_config");
    std::fs::create_dir_all(&home).expect("temp home should be created");

    // Match dirs::config_dir() resolution across Unix targets:
    // macOS/iOS read $HOME/Library/Application Support; Linux/BSDs read $XDG_CONFIG_HOME.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    let app_config_dir = home.join("Library/Application Support/thrssty");
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    let app_config_dir = xdg_config.join("thrssty");

    let first = Command::new(env!("CARGO_BIN_EXE_thrssty"))
        .arg("--init")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &xdg_config)
        .output()
        .expect("first thrssty --init should run");
    assert!(
        first.status.success(),
        "first --init failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let first_stdout = String::from_utf8(first.stdout).expect("stdout should be UTF-8");

    let config_path = app_config_dir.join("config.toml");
    let feeds_path = app_config_dir.join("feeds.toml");
    let dark_path = app_config_dir.join("themes/default_dark.toml");
    let light_path = app_config_dir.join("themes/default_light.toml");

    for path in [&config_path, &feeds_path, &dark_path, &light_path] {
        assert!(path.is_file(), "expected {} to be created", path.display());
        assert!(
            first_stdout.contains(&format!("write {}", path.display())),
            "expected first --init stdout to log write for {}:\n{first_stdout}",
            path.display()
        );
    }
    assert!(
        !app_config_dir.join("themes/default.toml").exists(),
        "themes/default.toml must not be created"
    );

    let dark = Theme::load_from_file(&dark_path).expect("default_dark.toml should parse cleanly");
    let light =
        Theme::load_from_file(&light_path).expect("default_light.toml should parse cleanly");
    assert_ne!(dark.style("ui.background"), Style::default());
    assert_ne!(dark.style("ui.text"), Style::default());
    assert_ne!(light.style("ui.background"), Style::default());
    assert_ne!(light.style("ui.text"), Style::default());

    let sentinels = [
        (&config_path, "# custom config\n"),
        (&feeds_path, "# custom feeds\n"),
        (&dark_path, "# custom dark\n"),
        (&light_path, "# custom light\n"),
    ];
    for (path, sentinel) in sentinels {
        std::fs::write(path, sentinel).expect("sentinel file write should succeed");
    }

    let second = Command::new(env!("CARGO_BIN_EXE_thrssty"))
        .arg("--init")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &xdg_config)
        .output()
        .expect("second thrssty --init should run");
    assert!(
        second.status.success(),
        "second --init failed: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    let second_stdout = String::from_utf8(second.stdout).expect("stdout should be UTF-8");

    for (path, sentinel) in sentinels {
        assert!(
            second_stdout.contains(&format!("skip  {}", path.display())),
            "expected second --init stdout to log skip for {}:\n{second_stdout}",
            path.display()
        );
        let contents = std::fs::read_to_string(path).expect("existing file should remain readable");
        assert_eq!(
            contents,
            sentinel,
            "second --init should not overwrite {}",
            path.display()
        );
    }
    assert!(
        !app_config_dir.join("themes/default.toml").exists(),
        "themes/default.toml must still not exist after rerun"
    );
}
