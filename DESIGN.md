# thrssty design

This document describes the internal design of thrssty for maintainers and contributors.
For use instructions, see [`README.md`](README.md). Theme reference material is in
[`themes/README.md`](themes/README.md).


## Module map

```
main.rs
├── cli::parse                  command-line options and early exits
├── Config                      TOML configuration cascade
├── Theme                       Helix-compatible theme resolution
├── Cache                       cached feeds and read IDs
├── UiPosition                  persisted cursor and open references
├── FeedsFile                   feeds.toml parser and sidebar layout
└── App                         navigation state, fetch messages, rendering data
    ├── feed::Feed              feed and article data types
    ├── feed::fetcher           background HTTP and feed parser
    ├── state::UiState          runtime UI state
    ├── html::html_to_lines     HTML to styled lines
    └── ui::draw                ratatui rendering

lib.rs                          library module declarations
```

Data flows downward from the binary entry point into the application and rendering
modules. `App` owns the live feed list, the cache, the active theme, and runtime UI state.
`ui` renders from `App` and updates viewport dimensions.


## Configuration and startup

`Config::load_cascade` merges built-in defaults with `./config.toml`,
`~/.config/thrssty/config.toml`, and an optional `--config` path, in that order of
increasing priority. Missing or malformed files are skipped during loading. Defaults live
in serde default functions and `Default` implementations.

`main` loads `Cache` from `~/.local/share/thrssty/cache.json` and `UiPosition` from
`~/.local/share/thrssty/ui_state.json`. It builds the feed list from `feeds.toml` and
passes the loaded position and UI-state path into `App::new`.

`App::new` purges old cached articles, merges configured feeds with cached articles, and
restores the saved UI position. Position resolution uses feed URLs and article IDs, never
list indices. A missing or stale feed cursor falls back to the first feed in sidebar
order. A missing open feed leaves nothing open. In legacy mode (`auto_open = true`), a
startup without a valid open feed opens the resolved cursor feed and auto-opens its cursor
article. A valid saved open feed is restored exactly without auto-opening an article on
startup.


## Cursor and open state

Each feed and article has two independent bits:

| Cursor on item | Open | State |
|---|---|---|
| no | no | unselected |
| yes | no | selected only |
| no | yes | open only |
| yes | yes | open and selected |

Canonical runtime state is stored in `UiState`:

- `feed_cursor: Option<String>` is the feed URL under the sidebar cursor.
- `open_feed: Option<String>` is the feed URL whose articles are shown.
- `feed_positions: HashMap<String, FeedPosition>` maps feed URLs to `FeedPosition`.
- `FeedPosition.article_cursor` and `FeedPosition.open_article` store article IDs.

The article list and article view follow `open_feed` only. The feed cursor does not expose
a preview of another feed's articles. Article cursor movement changes only the stored
cursor ID; it does not change the open article or read state. Opening an article sets the
open article ID, marks that article read, and resets the article scroll offset. Opening an
item that is already open is idempotent.

Default navigation:

1. `j` and `k` move `feed_cursor` in `sidebar.feed_order`.
2. `Space` opens the cursor feed, restores its saved article position, and leaves the
   article slot unopened in manual mode.
3. `Left`, `Right`, `Home`, and `End` move the article cursor in the open feed.
4. `Enter` opens the article under the cursor.

When opening a feed without a saved article position, the cursor falls back to the first
unread article, then to article index 0. Empty feeds have no article cursor. A saved open
article ID that no longer exists clears the open article slot. A saved article cursor ID
that no longer exists uses the same first-unread/index-0 fallback.

With `auto_open = true`, feed and article movement also invokes the open action. The open
action restores saved positions first and then auto-opens the cursor article. A saved
open article that differs from the cursor article is replaced during that movement.

Action targets are split:

- `feed_under_cursor()` is used by refresh, delete, edit, and the default category for
  adding feeds.
- `open_article()` drives the article view, browser action, and article scrolling.


## Persistence


### Cache

`Cache` stores cached feeds and `read_ids: HashMap<feed_url, HashSet<article_id>>`. It is
saved to `~/.local/share/thrssty/cache.json` after a successful fetch and on clean exit.
A schema mismatch discards the stale cache and starts fresh; fields use serde defaults
where backward compatibility is required.


### UI position

`UiPosition` is written atomically to `~/.local/share/thrssty/ui_state.json`:

```json
{
  "feed_cursor": "https://example.com/feed.xml",
  "open_feed": "https://example.com/other.xml",
  "feeds": {
    "https://example.com/other.xml": {
      "article_cursor": "article-id-1",
      "open_article": "article-id-2"
    }
  }
}
```

Missing or unreadable files, including malformed JSON, yield empty state without
discarding the article cache. `save_to` creates parent directories, writes a temporary
sibling file, and renames it over the destination.

Navigation changes call `mark_ui_dirty`. The 100 ms event-loop tick checks for a dirty
state and at least one second since the last navigation change, then attempts one save and
clears the dirty flag after the attempt. Save errors are best effort and do not trigger a
per-tick retry loop. `App::on_exit` attempts both the cache save and the UI-position save;
a failure in one does not skip the other.


### Reconciliation

`apply_fetch_result` updates a feed's articles. If the updated feed is open, it
reconciles the saved article cursor and open article IDs, invalidates the cached author
column width, resets scroll when the open article disappears, and re-renders. Refreshes
never auto-open articles.

`reload_config` preserves the feed cursor and open feed URLs when they still exist, drops
stale positions, initializes a missing cursor, clears stale open state, resets article
view state, and reconciles without marking articles read. Deleting a feed flows through
the same reload path; a deleted feed cursor falls back to the first remaining feed, and a
deleted open feed clears the article view.


## Rendering

The feed sidebar renders category rows and feed rows. Feed and article rows use a
two-column open marker plus the unread indicator:

- feed prefix: optional category indent, open marker (`▸ ` or two spaces), then the unread
  indicator (`● ` or two spaces) before the feed name;
- article prefix: open marker (`▸ ` or two spaces), unread indicator (`● ` or two spaces).

Display-width arithmetic accounts for the multi-byte marker and spaces. Feed rows apply
error/unread/read base styling, then `feed.open`, then `feed.selected` for the cursor.
Article rows start from read/unread styling. `article.open` contributes its style before
the read/unread foreground is preserved, so an open article that is not under the cursor
shows its read state immediately; the cursor highlight is applied last for the row under
the cursor so its title colour stays readable. The open arrow uses the same style as the
title. The marker remains visible when the cursor moves elsewhere.

The article list panel title and placeholders depend on the open state. When no feed is
open, the title shows `(no feed open)` and the placeholder names the configured open-feed
key. An open feed with no articles shows a no-articles placeholder naming the configured
refresh key. An open feed with articles but no open article shows a placeholder naming the
configured open-article key. With no feeds configured, the existing add-feed message is
preserved.

The bottom hints line is generated from the active key configuration, has one column of
padding at the left and right edges, and starts with `h: help`. In manual mode the feeds
section includes the configured open-feed key labeled `open`, and the articles section
includes the configured open-article key labeled `open`. Legacy mode omits both entries.
The browser action is labeled `web`. When the terminal is too narrow for the full line,
entries are removed from the end until the visible sequence fits without losing the
leading help entry.


## Help popup

The help popup is a modal overlay drawn after the normal frame and hints line. It uses
ratatui `Clear` to erase the covered cells, a centered `Rect`, and a bordered `Block`
titled ` Help ` with horizontal inner padding and the same default border style as the
main panels. Its width follows the content width with one column of right padding, and
its height leaves terminal margins and caps at roughly 25 rows, shrinking safely on small
terminals.

Content is generated from `Config::keys` each frame and grouped into General, Feeds, and
Articles sections. Section titles are not indented; key lines are indented two columns.
The help row shows the configured help key and the `h` alias joined as `?/h`, with slash
separators rendered in the default text style and no surrounding spaces. The browser row
shows the configured `open_browser` key and the `w` alias as `o/w`. Key and heading styles
derive from `ui.statusline.key` with the statusbar background cleared so spans blend with
the popup background.

Scrolling accepts the literal keys `Up`, `Down`, `PageUp`, and `PageDown`. The rendered
wrapped line count is measured with `Paragraph::line_count`, stored in `UiState`, and
used to clamp `help_scroll`. A fixed footer row shows `↑/↓ PgUp/PgDn: scroll` when needed
and a right-aligned `Esc: close` at the bottom-right corner. When the content overflows,
the existing `draw_scrollbar` helper renders arrows and a thumb on the popup border;
content that fits shows no scrollbar. `Esc` or the help key closes the popup, and normal
bindings do not run while it is open.


## Theme resolution

Themes are TOML files with a `[palette]` table and style scopes. The default dark and
light themes are in `themes/default_dark.toml` and `themes/default_light.toml` and are
embedded at compile time; `--init` writes copies of both into
`~/.config/thrssty/themes/`. For `default_dark`, `default_light`, and the variant selected
by `auto` or `default`, `Theme::load` first loads the matching user-written file and falls
back to the embedded theme when that file is missing or invalid. `Theme::load` also handles
ordinary user theme names under `~/.config/thrssty/themes/` and direct file paths.
`inherits` chains resolve relative to the theme file directory up to a depth limit. Unknown
scopes are ignored.

Helix scopes are mapped to thrssty scopes by `apply_helix_fallbacks`. Missing
`feed.open` and `article.open` scopes are derived with a distinct bold modifier and accent
foreground so stock Helix themes still distinguish open rows. Custom themes can define
the open scopes explicitly. See [`themes/README.md`](themes/README.md) for the scope
table and examples.


## Key matching and aliases

`matches_key` compares key codes and accepts single characters plus named keys such as
`Up`, `Down`, `Enter`, `Esc`, and `Space`. It does not interpret modifier combinations.
The `h` help alias and `w` browser alias are checked only after all explicit configured
bindings, so an explicit binding for either character takes precedence in normal mode. Inside the
help popup, the popup's modal handler takes precedence.


## Background fetching

`spawn_fetch` runs feed requests on a regular OS thread and sends `FetchMessage` values
through an `mpsc` channel. `App::tick` drains fetch results, validation results, and fetch
completion messages without blocking. Feed fetches parse RSS and Atom through feed-rs,
normalize dates to UTC, deduplicate entries by ID and by title/date, and sort newest
first. Feed updates are applied only to matching feed URLs.


## Testing strategy

Unit tests cover application navigation transitions, persistence round trips, stale-state
handling, read marking, legacy mode, help scrolling, configured-key formatting, and help
popup rendering through a ratatui test backend. Integration tests cover configuration
defaults and overrides, feed configuration parsing, HTML rendering, cache persistence,
fetch encoding, and theme resolution including built-in open scopes and Helix fallback
styles.

Required checks:

```bash
cargo fmt --all --check
cargo test --all-features --workspace
cargo clippy --all-targets --all-features --workspace -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --document-private-items --all-features --workspace
```
