# thrssty

[![CI](https://github.com/rkratky/thrssty/workflows/CI/badge.svg)](https://github.com/rkratky/thrssty/actions)

thrssty is a terminal RSS/Atom newsreader written in Rust and styled after the
[Mutt](http://www.mutt.org/) email client. It has a feed sidebar, an article list, and an
article view. Feed and article cursors are controlled separately from the open feed and
open article, so moving around never replaces what you are reading by accident.


## Features

- Three-panel terminal layout with a feed sidebar, article list, and article view
- RSS and Atom parsing through [feed-rs](https://crates.io/crates/feed-rs)
- HTML-to-text rendering with headings, emphasis, links, lists, code, and blockquotes
- Background feed fetching that keeps the interface responsive
- Persistent read state, cached articles, cursor positions, and open items across sessions
- Explicit feed and article opening, with the older auto-open behavior available as an option
- Modal help popup with the active key bindings and short descriptions
- Helix-compatible color themes, including direct use of Helix theme files
- Configurable key bindings, panel proportions, and colors through TOML files


## Layout

```
┌──────────────┬─────────────────────────────────┐
│              │  Article List         date      │
│  Feed        │  ● Unread title       2026-03-01│
│  Sidebar     │    Read title         2026-02-28│
│              ├─────────────────────────────────┤
│  ● Feed 1    │  Article title                  │
│ ▸● Feed 2    │  Published: Sunday, 01 March    │
│              │                                 │
│              │  Article body text here with    │
│              │  bold and italic support.       │
├──────────────┴─────────────────────────────────┤
│  q:quit  r(R):refresh(all)  Space:open  ...    │
│  Left/Right:articles  Enter:open  o:web  ...   │
└────────────────────────────────────────────────┘
```

The `▸` marker identifies the open feed or article. The cursor highlight identifies the
row that keyboard movement will act on. A row can be selected, open, both, or neither.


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


## Use

The article list and article view always show the **open feed**, not the feed under the
sidebar cursor. Moving the feed cursor leaves the article list and article view alone.
Press `Space` to open the feed under the cursor. The article list then shows that feed's
articles, and the article cursor moves to its saved position or, for a feed without saved
position, to the first unread article, falling back to the latest article.

Move the article cursor with `Left`/`Right` or `Home`/`End`. Press `Enter` to open the
article under the cursor. Moving the article cursor does not open or mark an article read.
The open article is marked read when it is opened.

`Space` on the already-open feed and `Enter` on the already-open article do nothing, so
pressing either key again does not reset the article scroll position. Pressing `o` (or the
silent `w` alias) opens the displayed article in the system browser.

Set `auto_open = true` in the configuration file to restore the older behavior: `j`/`k`
opens the feed under the cursor and auto-opens its cursor article, while `Left`/`Right`,
`Home`, and `End` open the article under the cursor immediately.


### Help popup

Press `?` or `h` to open the modal help popup. It shows the active configured key
bindings, grouped into General, Feeds, and Articles sections. Use `Up`, `Down`, `PageUp`,
and `PageDown` to scroll when the content does not fit. The popup uses the same scrollbar
style as the main panels. Press `Esc` (or the help key again) to close it.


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

The bottom hints line starts with `h: help`, shows `Space: open` and `Enter: open` in the
default mode, and omits them when `auto_open = true`. It shows `o: web` for the browser
action and drops trailing entries when the terminal is too narrow. The `w` and `h` aliases
work silently when they are not bound to another configured action.


## Configuration

The configuration file is at `~/.config/thrssty/config.toml`. Run `thrssty --init`
to generate a commented copy, or copy [`src/default_config.toml`](src/default_config.toml)
manually. All settings are optional.

Configuration values cascade from lowest to highest priority:

1. Built-in defaults
2. `./config.toml` in the current directory
3. `~/.config/thrssty/config.toml`
4. `--config <path>` on the command line


### Top-level options

| Option | Default | Description |
|--------|---------|-------------|
| `theme` | `"auto"` | Theme name or path; `"auto"` chooses dark or light automatically |
| `refresh_on_start` | `true` | Fetch all feeds when the application starts |
| `auto_open` | `false` | Use legacy movement that opens feeds and articles automatically |
| `feeds_file` | `"feeds.toml"` | Path to the feeds definition file |
| `uncategorized_label` | `"No category"` | Label for feeds without a category |
| `max_article_age_days` | `100` | Purge cached articles older than this many days; `0` disables purging |


### Layout options

| Option | Default | Description |
|--------|---------|-------------|
| `[layout] sidebar_width` | `20` | Feed sidebar width as a percentage of the terminal |
| `[layout] article_list_height` | `40` | Article list height as a percentage of the right panel |
| `[layout] max_author_col_pct` | `25` | Maximum author column width as a percentage of the list panel |


### Key binding options

Each key binding accepts a single character or a named key such as `Up`, `Down`, `Left`,
`Right`, `Home`, `End`, `PageUp`, `PageDown`, `Enter`, `Esc`, `Tab`, `BackTab`,
`Backspace`, `Delete`, `Insert`, `Space`, or `F1` through `F12`.

| Field | Default | Action |
|-------|---------|--------|
| `quit` | `"q"` | Quit |
| `refresh_feed` | `"r"` | Refresh feed under cursor |
| `refresh_all` | `"R"` | Refresh all feeds |
| `reload_config` | `"F5"` | Reload config and feeds |
| `add_feed` | `"a"` | Add feed |
| `delete_feed` | `"d"` | Delete feed under cursor |
| `edit_feed` | `"e"` | Edit feed name |
| `open_browser` | `"o"` | Open displayed article in browser |
| `help` | `"?"` | Open help popup |
| `feed_down` | `"j"` | Move feed cursor down |
| `feed_up` | `"k"` | Move feed cursor up |
| `open_feed` | `"Space"` | Open feed under cursor |
| `article_down` | `"Right"` | Move article cursor down |
| `article_up` | `"Left"` | Move article cursor up |
| `article_home` | `"Home"` | First article |
| `article_end` | `"End"` | Last article |
| `open_article` | `"Enter"` | Open article under cursor |
| `scroll_down` | `"PageDown"` | Scroll article view down one page |
| `scroll_up` | `"PageUp"` | Scroll article view up one page |
| `scroll_line_down` | `"Down"` | Scroll article view down one line |
| `scroll_line_up` | `"Up"` | Scroll article view up one line |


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

See [`src/example_feeds.toml`](src/example_feeds.toml) for a complete example. Category
headers show aggregate unread and total counts. `j`/`k` skip category rows.


## Theming

thrssty supports Helix-compatible TOML themes. The `theme` setting accepts `"auto"` to
detect the terminal background, a built-in theme name, a theme name under
`~/.config/thrssty/themes/`, or a path to a theme file. Stock Helix themes can be used
directly, including `inherits` chains.

See [`themes/README.md`](themes/README.md) for the theme format, available scopes, an
example theme, and the bundled themes. The default dark and light themes are in
[`themes/default_dark.toml`](themes/default_dark.toml) and
[`themes/default_light.toml`](themes/default_light.toml); the bundled examples are
`purple`, `matrix`, and `base16-dark`.


## Cache and data

Fetched articles and read state are saved in
`~/.local/share/thrssty/cache.json`. Cursor positions and open feed/article references are
saved separately in `~/.local/share/thrssty/ui_state.json`. The cursor position is saved
after a navigation idle delay and on clean exit; the cache is saved on clean exit and
after a successful feed fetch.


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
