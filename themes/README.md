# thrssty themes

thrssty uses the [Helix editor theme format](https://docs.helix-editor.com/master/themes.html)
and ships built-in dark and light themes. Themes are TOML files with a `[palette]` table
and style scopes.


## Theme selection

Set the `theme` option in `~/.config/thrssty/config.toml` or pass `--theme` on the
command line. The value can be:

| Value | Effect |
|-------|--------|
| `"auto"` | Detect the terminal background and load the matching user-written default or built-in fallback (default) |
| `"default_dark"` | User-written dark default, with built-in fallback (Ao-inspired) |
| `"default_light"` | User-written light default, with built-in fallback |
| `"name"` | Load `~/.config/thrssty/themes/name.toml` |
| `"/path/to/theme.toml"` | Load a theme file directly |

Theme resolution uses this priority order:

1. `--theme <path|name>` on the command line
2. `theme` in the effective configuration
3. The user-written default theme, then the built-in fallback

For `default_dark`, `default_light`, and the variant selected by `auto` or `default`,
thrssty first loads the matching file from `~/.config/thrssty/themes/`. If that file is
missing or invalid, it falls back to the embedded built-in theme.

Terminal background detection checks `$TERM_BACKGROUND` (Kitty), `$COLORFGBG`
(rxvt/xterm), and then an OSC 11 escape sequence query with a 200 ms timeout. If all
three fail, the dark theme is used. Set `theme = "default_dark"` or
`theme = "default_light"` to bypass detection.


## Helix compatibility

Stock Helix themes work directly. Standard Helix scopes (`ui.*`, `markup.*`, and others)
are mapped to thrssty scopes when the corresponding thrssty scope is absent. `inherits`
chains are resolved from the same directory as the theme file, matching Helix behavior,
with a maximum inheritance depth of eight levels.

For example:

```toml
theme = "/usr/lib/helix/runtime/themes/ayu_evolve.toml"
```


## Available scopes

| Scope | Purpose |
|-------|---------|
| `ui.background` | Terminal background |
| `ui.text` | Default foreground text |
| `ui.border` | Panel borders |
| `ui.statusline` | Status and hints bar |
| `ui.statusline.key` | Key chips in the hints bar and help popup |
| `ui.statusline.error` | Error messages in the status bar |
| `ui.selection` | Generic highlight background |
| `category.unread` | Category header with unread articles |
| `category.read` | Category header with no unread articles |
| `feed.unread` | Feed with unread articles |
| `feed.read` | Feed with no unread articles |
| `feed.selected` | Feed row under the cursor |
| `feed.open` | Feed that is currently open |
| `feed.error` | Feed whose last fetch produced an error |
| `article.unread` | Unread article title |
| `article.read` | Read article title |
| `article.selected` | Article row under the cursor |
| `article.open` | Article that is currently open |
| `article.date` | Publication date |
| `article.author` | Author name in the article header and list |
| `article.category` | Category or tag line in the article header |
| `article.description` | Summary or description text |
| `article.bold` | Bold text in the article body |
| `article.italic` | Italic text in the article body |
| `article.link` | Hyperlinks and naked URLs |
| `article.h1` / `article.h2` / `article.h3` | Heading levels |
| `article.code` | Inline and block code |
| `article.quote` | Blockquotes |

`feed.open` and `article.open` are optional for custom themes. When they are absent,
thrssty derives an open-row style using an accent foreground and bold modifier. Themes can
also provide these scopes explicitly. A `feed.open` style is applied before the
`feed.selected` cursor style, so cursor contrast takes precedence.


## Example theme

```toml
# ~/.config/thrssty/themes/nord.toml

"ui.background"     = { bg = "bg" }
"ui.text"           = { fg = "fg" }
"ui.border"         = { fg = "dim" }
"ui.statusline"     = { fg = "fg", bg = "surface" }
"ui.statusline.key" = { fg = "blue", bg = "surface", modifiers = ["bold"] }

"category.unread" = { fg = "blue", modifiers = ["bold"] }
"category.read"   = { fg = "dim" }

"feed.unread"   = { fg = "blue", modifiers = ["bold"] }
"feed.read"     = { fg = "dim" }
"feed.selected" = { fg = "fg", bg = "surface" }
"feed.open"     = { fg = "blue", modifiers = ["bold"] }

"article.unread"   = { fg = "fg", modifiers = ["bold"] }
"article.read"     = { fg = "dim" }
"article.selected" = { fg = "fg", bg = "surface" }
"article.open"     = { fg = "fg", modifiers = ["bold"] }
"article.date"     = { fg = "green" }
"article.author"   = { fg = "blue" }
"article.bold"     = { modifiers = ["bold"] }
"article.italic"   = { modifiers = ["italic"] }
"article.link"     = { fg = "blue", modifiers = ["underlined"] }

[palette]
bg      = "#2e3440"
fg      = "#d8dee9"
surface = "#3b4252"
blue    = "#81a1c1"
green   = "#a3be8c"
dim     = "#4c566a"
```

Scope definitions must appear before the `[palette]` table in the file. Once `[palette]`
is opened, subsequent key-value pairs belong to that table.


## Bundled themes

The `themes/` directory contains the default themes and example themes that can be copied
into `~/.config/thrssty/themes/` and enabled by name:

- `default_dark.toml`: default dark theme (Ao-inspired; user override supported)
- `default_light.toml`: default light theme (user override supported)
- `purple.toml`: Catppuccin Mocha-inspired theme (`theme = "purple"`)
- `matrix.toml`: green-on-black Matrix-inspired theme (`theme = "matrix"`)
- `base16-dark.toml`: base16 dark palette (`theme = "base16-dark"`)

`thrssty --init` writes the default dark and light themes into
`~/.config/thrssty/themes/`. Copy an example theme and set its name in
`~/.config/thrssty/config.toml`:

```bash
mkdir -p ~/.config/thrssty/themes
cp themes/matrix.toml ~/.config/thrssty/themes/
```

```toml
theme = "matrix"
```
