# thrssty

[![CI](https://github.com/rkratky/thrssty/workflows/CI/badge.svg)](https://github.com/rkratky/thrssty/actions)

thrssty is a terminal RSS/Atom newsreader written in Rust and styled after the
[Mutt](http://www.mutt.org/) email client. It has a feed sidebar, an article list, and an
article view.

thrssty has been developed almost entirely by AI models. The motivation was two-fold:

1. Missing TUI RSS reader that would offer the three-panel UI and UX.
1. To learn Rust programming; see the [tutorials/](tutorials/README.md) directory.


## Features

- Three-panel terminal layout with a feed sidebar, article list, and article view
- RSS and Atom parsing through [feed-rs](https://crates.io/crates/feed-rs)
- HTML-to-text rendering with headings, emphasis, links, lists, code, and blockquotes
- Background feed fetching that keeps the interface responsive
- Helix-compatible color themes, including direct use of Helix theme files
- Configurable key bindings

[![thrssty screenshot](img/thrssty.png)](img/thrssty.png)


## Quick start

```bash
# Requires Rust 1.96.1 or newer (https://rustup.rs)
cargo install --path .

# Write default config files and example feeds to ~/.config/thrssty/
thrssty --init

# Edit the feeds file to add your own feeds
$EDITOR ~/.config/thrssty/feeds.toml

# Launch
thrssty
```

The repository includes a manual page at `man/thrssty.1`. Install it with:

```bash
mkdir -p ~/.local/share/man/man1
cp man/thrssty.1 ~/.local/share/man/man1/
export MANPATH="$HOME/.local/share/man:$MANPATH"
man thrssty
```


## Command line

```
thrssty [OPTIONS]
```

| Option | Description |
|--------|-------------|
| `-h`, `--help` | Show help and exit |
| `-v`, `--version` | Show the version and exit |
| `-r`, `--refresh` | Refresh all feeds on startup |
| `-c`, `--config <path>` | Use the specified config file |
| `-t`, `--theme <path\|name>` | Override the theme from the config |
| `-i`, `--init` | Write default config, theme, and example feed files and exit |


## Key bindings

| Key | Action |
|-----|--------|
| `j` / `k` | Move the feed cursor down / up |
| `Space` | Open the feed under the feed cursor |
| `Left` / `Right` | Move the article cursor up / down |
| `Home` / `End` | Jump to the first / last article |
| `Enter` | Open the article under the article cursor |
| `Up` / `Down` | Scroll the article view one line |
| `PageUp` / `PageDown` | Scroll the article view one page |
| `r` | Refresh the feed under the cursor |
| `R` | Refresh all feeds |
| `a` | Add a feed |
| `d` | Delete the feed under the cursor |
| `e` | Edit the display name of the feed under the cursor |
| `o` (or `w`) | Open the displayed article in the system browser |
| `F5` | Reload config and feeds files |
| `?` (or `h`) | Open the help popup |
| `Esc` | Close the help popup or cancel an input prompt |
| `q` | Quit |


## Configuration

The configuration file is at `~/.config/thrssty/config.toml`. Run `thrssty --init`
to generate a commented copy, or copy [`src/default_config.toml`](src/default_config.toml)
manually. All settings are optional.

Configuration values cascade from lowest to highest priority:

1. Built-in defaults
2. `./config.toml` in the current directory
3. `~/.config/thrssty/config.toml`
4. `--config <path>` on the command line


## Feeds configuration

Feeds are defined in `~/.config/thrssty/feeds.toml` by default. The file is optional; the
application starts with an empty sidebar when it is absent. Press `a` in the interface to
add a feed, which writes it to the feeds file.

Text prompts for adding a feed, editing a feed name, and entering a category support
readline-style editing:

| Key | Action |
|-----|--------|
| `Ctrl+A`/`Ctrl+E` | move to the start or end |
| `Ctrl+W` | delete the previous word |
| `Ctrl+U` | clear the line |
| `Ctrl+K` | delete to the end of the line |

Feeds can be listed without categories:

```toml
[[feed]]
url = "https://this-week-in-rust.org/rss.xml"
name = "This Week in Rust"

[[feed]]
url = "https://blog.rust-lang.org/feed.xml"
```

Or grouped under numbered categories:

```toml
[category.1]
title = "Rust"

[[category.1.feed]]
url = "https://blog.rust-lang.org/feed.xml"
name = "Rust Blog"

[category.2]
title = "Linux"

[[category.2.feed]]
url = "https://www.kernel.org/feeds/kdiff.xml"
```

See [`src/example_feeds.toml`](src/example_feeds.toml) for a complete example.


## Theming

thrssty supports Helix-compatible TOML themes. The `theme` setting accepts `"auto"` to
detect the terminal background, a default or custom theme name, or a path to a theme file.
Stock Helix themes can be used directly, including `inherits` chains.

The files written by `--init` are editable overrides. For `default_dark`, `default_light`,
and the variant selected by `"auto"` or `"default"`, thrssty loads the matching file from
`~/.config/thrssty/themes/` first. If that file is missing or invalid, the embedded
built-in theme is used instead.

See [`themes/README.md`](themes/README.md) for the theme format, available scopes, an
example theme, and the bundled themes. The default dark and light themes are in
[`themes/default_dark.toml`](themes/default_dark.toml) and
[`themes/default_light.toml`](themes/default_light.toml); the bundled examples are
`purple`, `matrix`, and `base16-dark`.


## Cache and data

Fetched articles and read state are saved in
`~/.local/share/thrssty/cache.json`. Cursor positions and open feed/article references are
saved separately in `~/.local/share/thrssty/ui_state.json`.


## Troubleshooting

- **No feeds appear**: check `feeds.toml` for valid URLs and entries, or press `a` to add
  one. Run `thrssty --refresh` to fetch all feeds at startup.
- **A feed shows an error**: press `r` to retry the feed under the cursor, or `R` to retry
  every feed. The status line shows the failure reason.
- **Configuration changes did not apply**: press `F5` to reload `config.toml` and
  `feeds.toml`, or restart the application if the file contains a parse error.


## Development

```bash
cargo test --all-features --workspace
cargo fmt --all --check
cargo clippy --all-targets --all-features --workspace -- -D warnings
cargo doc --no-deps --document-private-items --all-features --workspace
```

The tutorials in [`tutorials/`](tutorials/README.md) build the application up from the
basics. [`DESIGN.md`](DESIGN.md) covers the architecture, navigation state machine,
persistence format, and theme resolution rules.


## License

This project is licensed under the GNU General Public License v3.0 only. See
[LICENSE](LICENSE) for the full license text. Third-party theme palettes and crate
dependency notices are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).


## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you shall be licensed under the GNU General Public License
v3.0 only, without any additional terms or conditions.

See [CONTRIBUTING.md](CONTRIBUTING.md).
