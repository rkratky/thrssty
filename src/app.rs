use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use chrono::Utc;
use crossterm::event::Event as CrosstermEvent;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Line;
use tui_input::backend::crossterm::to_input_request;
use tui_input::Input as TuiInput;

use crate::config::{matches_key, Config};
use crate::error::Result;
use crate::feed::fetcher::{probe_feed, spawn_fetch, FetchMessage};
use crate::feed::{Article, Feed};
use crate::feeds_config::{
    add_feed_to_file, remove_feed_from_file, rename_feed_in_file, FeedConfig, SidebarItem,
    SidebarLayout,
};
use crate::html::{html_to_lines, ArticleStyles};
use crate::state::{Cache, FeedPosition, InputMode, UiPosition, UiState};
use crate::theme::Theme;

/// Central application state.
pub struct App {
    pub config: Config,
    pub theme: Theme,
    pub cache: Cache,
    pub ui: UiState,

    /// Flat feed list; ordering matches `sidebar.feed_order`.
    pub feeds: Vec<Feed>,

    /// Pre-computed sidebar display structure (category headers + feed rows).
    pub sidebar: SidebarLayout,

    /// Pre-rendered lines for the currently displayed article.
    pub article_lines: Vec<Line<'static>>,

    /// Pre-rendered lines for the summary/description of the current article.
    pub description_lines: Vec<Line<'static>>,

    /// Feed URLs whose most recent fetch resulted in an error.
    pub feed_errors: HashSet<String>,

    /// Receives results from the background fetch thread.
    fetch_rx: Option<mpsc::Receiver<FetchMessage>>,
    /// Receives the result of a single-URL validation probe (add-feed flow).
    /// Carries `Ok(feed_title)` on success or `Err(reason)` on failure.
    validate_rx: Option<mpsc::Receiver<Result<Option<String>>>>,

    /// Width (in columns) that was used for the last `render_current_article()` call.
    /// Compared against `ui.article_view_width` each frame to detect when a re-render
    /// is needed (e.g. after first frame or after terminal resize).
    rendered_at_width: u16,

    /// Destination for cache saves.
    cache_path: PathBuf,
    /// Destination for debounced UI-position saves.
    ui_state_path: PathBuf,
    /// True when navigation state has changed since the last save.
    ui_dirty: bool,
    /// Time of the most recent navigation state change.
    ui_last_change: Instant,
}

#[derive(Debug, Clone, Copy)]
enum ArticleMove {
    Next,
    Prev,
    First,
    Last,
}

/// Filesystem destinations used by `App` for cache and UI-position saves.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub cache_path: PathBuf,
    pub ui_state_path: PathBuf,
}

impl App {
    /// Build the application.
    ///
    /// `feed_configs` and `sidebar` come from `FeedsFile::into_layout()`.
    pub fn new(
        config: Config,
        theme: Theme,
        mut cache: Cache,
        feed_configs: Vec<FeedConfig>,
        sidebar: SidebarLayout,
        ui_position: UiPosition,
        paths: AppPaths,
    ) -> Self {
        let AppPaths {
            cache_path,
            ui_state_path,
        } = paths;
        // Purge old articles before building the feed list.
        cache.purge_old_articles(config.max_article_age_days);

        let feeds = build_feeds(feed_configs, &cache);

        let mut app = Self {
            config,
            theme,
            cache,
            ui: UiState::default(),
            feeds,
            sidebar,
            article_lines: Vec::new(),
            description_lines: Vec::new(),
            feed_errors: HashSet::new(),
            fetch_rx: None,
            validate_rx: None,
            rendered_at_width: 0,
            cache_path,
            ui_state_path,
            ui_dirty: false,
            ui_last_change: Instant::now(),
        };

        app.restore_ui_position(ui_position);
        app.render_current_article();

        if app.feeds.is_empty() {
            app.ui.status_message = Some(
                "No feeds configured — press 'a' to add a feed, or supply a feeds.toml file."
                    .into(),
            );
        }

        app
    }

    /// Resolve a feed URL to a currently configured feed URL, falling back to
    /// the first feed in display order.
    fn resolve_feed_url(&self, url: Option<&str>) -> Option<String> {
        url.and_then(|candidate| {
            self.feeds
                .iter()
                .find(|feed| feed.url == candidate)
                .map(|feed| feed.url.clone())
        })
        .or_else(|| {
            self.sidebar
                .feed_order
                .iter()
                .find_map(|&index| self.feeds.get(index).map(|feed| feed.url.clone()))
        })
        .or_else(|| self.feeds.first().map(|feed| feed.url.clone()))
    }

    /// Restore persisted navigation positions and apply stale-state fallbacks.
    fn restore_ui_position(&mut self, position: UiPosition) {
        let valid_urls: HashSet<String> = self.feeds.iter().map(|feed| feed.url.clone()).collect();
        self.ui.feed_positions = position
            .feeds
            .into_iter()
            .filter(|(url, _)| valid_urls.contains(url))
            .collect();
        self.ui.feed_cursor = self.resolve_feed_url(position.feed_cursor.as_deref());
        self.ui.open_feed = position.open_feed.and_then(|url| {
            self.feeds
                .iter()
                .find(|feed| feed.url == url)
                .map(|feed| feed.url.clone())
        });

        let had_open_feed = self.ui.open_feed.is_some();
        if had_open_feed {
            let open_changed = self.reconcile_open_feed();
            if open_changed {
                self.ui.article_scroll = 0;
            }
        }

        // Legacy mode: if no saved open feed survived, open the resolved feed
        // cursor and auto-open its cursor article. Saved open state is restored
        // exactly without auto-opening on startup.
        if self.config.auto_open && !had_open_feed {
            if let Some(url) = self.ui.feed_cursor.clone() {
                self.ui.open_feed = Some(url);
                self.ui.article_scroll = 0;
                self.ui.raw_author_col = usize::MAX;
                self.reconcile_open_feed();
                self.open_article_at_cursor();
            }
        }
    }

    /// Trigger a background refresh of all configured feeds.
    pub fn refresh_all_feeds(&mut self) {
        let urls: Vec<String> = self.feeds.iter().map(|f| f.url.clone()).collect();
        if urls.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.fetch_rx = Some(rx);
        spawn_fetch(urls, tx);
        self.ui.status_message = Some("Fetching all feeds…".into());
        self.ui.status_is_error = false;
    }

    /// Trigger a background refresh of the feed under the sidebar cursor.
    pub fn refresh_current_feed(&mut self) {
        let url = match self.feed_under_cursor() {
            Some(f) => f.url.clone(),
            None => return,
        };
        let (tx, rx) = mpsc::channel();
        self.fetch_rx = Some(rx);
        spawn_fetch(vec![url.clone()], tx);
        self.ui.status_message = Some(format!("Fetching {}…", url));
        self.ui.status_is_error = false;
    }

    /// Open the displayed article's URL in the system browser.
    pub fn open_browser(&mut self) {
        let url = self.open_article().and_then(|a| a.url.clone());
        if let Some(url) = url {
            let scheme_ok = url.starts_with("https://") || url.starts_with("http://");
            if !scheme_ok {
                self.ui.status_message = Some("URL scheme not allowed (only http/https)".into());
                self.ui.status_is_error = true;
                return;
            }
            let _ = open::that_detached(&url);
            self.ui.status_message = Some("Done.".into());
            self.ui.status_is_error = false;
        }
    }

    /// Poll the fetch channel for new messages; returns when the channel is empty.
    pub fn tick(&mut self) {
        // ── Drain the single-URL validation channel (add-feed flow) ──────────
        if let Some(rx) = &self.validate_rx {
            if let Ok(result) = rx.try_recv() {
                self.validate_rx = None;
                // Only act if we're still waiting (user may have pressed Esc).
                if let InputMode::ValidatingFeedUrl { url } = self.ui.input_mode.clone() {
                    match result {
                        Ok(feed_title) => {
                            let category = self.current_feed_category();
                            self.ui.input = TuiInput::new(category);
                            self.ui.input_mode = InputMode::AddFeedCategory {
                                pending_url: url,
                                feed_title,
                            };
                            self.ui.status_message = None;
                            self.ui.status_is_error = false;
                        }
                        Err(e) => {
                            self.ui.input_mode = InputMode::Idle;
                            self.ui.input = TuiInput::default();
                            self.ui.status_message = Some(format!("Invalid feed: {e}"));
                            self.ui.status_is_error = true;
                        }
                    }
                }
            }
        }

        // ── Drain the background fetch channel ───────────────────────────────
        let messages: Vec<FetchMessage> = self
            .fetch_rx
            .as_ref()
            .map(|rx| rx.try_iter().collect())
            .unwrap_or_default();

        for msg in messages {
            match msg {
                FetchMessage::Started { url } => {
                    self.ui.fetching = Some(url.clone());
                    self.ui.status_message = Some(format!("Fetching {}…", url));
                    self.ui.status_is_error = false;
                }
                FetchMessage::Complete {
                    url,
                    feed_title,
                    articles,
                } => {
                    // Clear any previous error for this feed on success.
                    self.feed_errors.remove(&url);
                    self.apply_fetch_result(&url, feed_title, articles);
                }
                FetchMessage::Error { url, reason } => {
                    self.feed_errors.insert(url.clone());
                    self.ui.status_message = Some(format!("Error fetching {}: {}", url, reason));
                    self.ui.status_is_error = true;
                }
                FetchMessage::Done => {
                    self.ui.fetching = None;
                    if !self.ui.status_is_error {
                        self.ui.status_message = Some("Done.".into());
                    }
                    self.fetch_rx = None;
                    // Persist updated articles to disk.
                    self.sync_cache_feeds();
                    let _ = self.cache.save_to(&self.cache_path);
                }
            }
        }

        if self.ui_dirty && self.ui_last_change.elapsed() >= Duration::from_secs(1) {
            let _ = self.save_ui_position_now();
        }
    }

    /// Handle a key press. Returns `false` when the application should quit.
    pub fn handle_key(&mut self, event: KeyEvent) -> bool {
        // When collecting input, all keys are consumed by the input handler.
        if self.ui.input_mode != InputMode::Idle {
            return self.handle_input_key(event);
        }

        // The help popup is modal: it intercepts every key before normal
        // bindings, including quit.
        if self.ui.help_open {
            self.handle_help_key(event);
            return true;
        }

        // Clone key binding strings so we can also call `&mut self` methods.
        let keys = self.config.keys.clone();
        let unmodified_h =
            event.code == KeyCode::Char('h') && event.modifiers == KeyModifiers::NONE;
        let unmodified_w =
            event.code == KeyCode::Char('w') && event.modifiers == KeyModifiers::NONE;

        if matches_key(&event, &keys.quit) {
            return false;
        }

        if matches_key(&event, &keys.feed_down) {
            self.next_feed();
        } else if matches_key(&event, &keys.feed_up) {
            self.prev_feed();
        } else if matches_key(&event, &keys.open_feed) {
            self.open_feed_at_cursor();
        } else if matches_key(&event, &keys.article_down) {
            self.move_article_cursor(ArticleMove::Next);
        } else if matches_key(&event, &keys.article_up) {
            self.move_article_cursor(ArticleMove::Prev);
        } else if matches_key(&event, &keys.article_home) {
            self.move_article_cursor(ArticleMove::First);
        } else if matches_key(&event, &keys.article_end) {
            self.move_article_cursor(ArticleMove::Last);
        } else if matches_key(&event, &keys.open_article) {
            self.open_article_at_cursor();
        } else if matches_key(&event, &keys.scroll_down) {
            self.scroll_down();
        } else if matches_key(&event, &keys.scroll_up) {
            self.scroll_up();
        } else if matches_key(&event, &keys.scroll_line_down) {
            self.scroll_line_down();
        } else if matches_key(&event, &keys.scroll_line_up) {
            self.scroll_line_up();
        } else if matches_key(&event, &keys.refresh_feed) {
            self.refresh_current_feed();
        } else if matches_key(&event, &keys.refresh_all) {
            self.refresh_all_feeds();
        } else if matches_key(&event, &keys.reload_config) {
            self.reload_config();
        } else if matches_key(&event, &keys.add_feed) {
            self.start_add_feed();
        } else if matches_key(&event, &keys.delete_feed) {
            self.start_delete_feed();
        } else if matches_key(&event, &keys.edit_feed) {
            self.start_edit_feed();
        } else if matches_key(&event, &keys.help) {
            self.open_help();
        } else if matches_key(&event, &keys.open_browser) || unmodified_w {
            self.open_browser();
        } else if unmodified_h {
            self.open_help();
        }

        true
    }

    /// Open the modal help popup and reset its scroll position.
    fn open_help(&mut self) {
        self.ui.help_open = true;
        self.ui.help_scroll = 0;
    }

    /// Handle a key press while the modal help popup is open.
    fn handle_help_key(&mut self, event: KeyEvent) {
        let keys = self.config.keys.clone();
        let h_alias = event.code == KeyCode::Char('h') && event.modifiers == KeyModifiers::NONE;
        if event.code == KeyCode::Esc || matches_key(&event, &keys.help) || h_alias {
            self.ui.help_open = false;
            self.ui.help_scroll = 0;
            return;
        }

        let page = self.ui.help_viewport_height.max(1);
        let max_scroll = self
            .ui
            .help_content_height
            .saturating_sub(self.ui.help_viewport_height as usize)
            .min(u16::MAX as usize) as u16;
        let next = match event.code {
            KeyCode::Up => self.ui.help_scroll.saturating_sub(1),
            KeyCode::Down => self.ui.help_scroll.saturating_add(1),
            KeyCode::PageUp => self.ui.help_scroll.saturating_sub(page),
            KeyCode::PageDown => self.ui.help_scroll.saturating_add(page),
            _ => self.ui.help_scroll,
        };
        self.ui.help_scroll = next.min(max_scroll);
    }

    /// Handle a terminal paste event (requires bracketed paste mode).
    ///
    /// When an input prompt is active, the pasted text is appended to the
    /// input buffer with control characters stripped.  Paste events outside
    /// of an input prompt are silently ignored.
    pub fn handle_paste(&mut self, text: &str) {
        if self.ui.input_mode == InputMode::Idle {
            return;
        }
        for c in text.chars().filter(|c| !c.is_control()) {
            self.ui.input.handle(tui_input::InputRequest::InsertChar(c));
        }
    }

    /// Handle a key press while an input prompt is active.
    fn handle_input_key(&mut self, event: crossterm::event::KeyEvent) -> bool {
        match event.code {
            KeyCode::Esc => {
                self.ui.input_mode = InputMode::Idle;
                self.ui.input = TuiInput::default();
                self.ui.status_message = None;
                self.ui.status_is_error = false;
            }
            KeyCode::Enter => {
                self.submit_input();
            }
            _ => {
                if let Some(req) = to_input_request(&CrosstermEvent::Key(event)) {
                    self.ui.input.handle(req);
                }
            }
        }
        true
    }

    /// Begin the add-feed flow: prompt the user for a feed URL.
    fn start_add_feed(&mut self) {
        self.ui.input = TuiInput::default();
        self.ui.input_mode = InputMode::AddFeedUrl;
        self.ui.status_message = None;
        self.ui.status_is_error = false;
    }

    /// Begin the delete-feed flow: prompt the user for confirmation.
    fn start_delete_feed(&mut self) {
        if let Some(feed) = self.feed_under_cursor() {
            let feed_url = feed.url.clone();
            let feed_name = feed.name.clone();
            self.ui.input = TuiInput::default();
            self.ui.input_mode = InputMode::DeleteConfirm {
                feed_url,
                feed_name,
            };
            self.ui.status_message = None;
            self.ui.status_is_error = false;
        }
    }

    /// Begin the edit-feed-name flow: pre-fill the input buffer with the
    /// current display name so the user can edit it in place.
    fn start_edit_feed(&mut self) {
        let Some(feed) = self.feed_under_cursor() else {
            return;
        };
        let url = feed.url.clone();
        let current_name = feed.name.clone();
        self.ui.input = TuiInput::new(current_name);
        self.ui.input_mode = InputMode::EditFeedName { feed_url: url };
        self.ui.status_message = Some("Edit feed name (Enter to confirm, Esc to cancel)".into());
        self.ui.status_is_error = false;
    }

    /// Process an Enter keypress in the active input mode.
    fn submit_input(&mut self) {
        // Clone so we can borrow `self` mutably below.
        let mode = self.ui.input_mode.clone();

        match mode {
            InputMode::Idle => {}

            InputMode::AddFeedUrl => {
                let url = self.ui.input.value().trim().to_owned();
                if url.is_empty() {
                    self.ui.input_mode = InputMode::Idle;
                    return;
                }
                // Spawn a background thread to probe the URL so the UI can
                // show "Loading…" without blocking the draw loop.
                let (tx, rx) = mpsc::channel();
                let probe_url = url.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(probe_feed(&probe_url));
                });
                self.validate_rx = Some(rx);
                self.ui.input_mode = InputMode::ValidatingFeedUrl { url };
                self.ui.input = TuiInput::default();
            }

            InputMode::ValidatingFeedUrl { .. } => {
                // Validation is in progress; ignore spurious Enter presses.
            }

            InputMode::AddFeedCategory {
                pending_url,
                feed_title,
            } => {
                let category = self.ui.input.value().trim().to_owned();
                self.ui.input_mode = InputMode::Idle;
                self.ui.input = TuiInput::default();

                match self.config.feeds_file_path() {
                    Ok(path) => {
                        let title_ref = feed_title.as_deref();
                        match add_feed_to_file(&path, &pending_url, title_ref, &category) {
                            Ok(()) => {
                                self.reload_config();
                                self.ui.status_message = Some(format!("Feed added: {pending_url}"));
                                self.ui.status_is_error = false;
                            }
                            Err(e) => {
                                self.ui.status_message = Some(format!("Failed to save feed: {e}"));
                                self.ui.status_is_error = true;
                            }
                        }
                    }
                    Err(e) => {
                        self.ui.status_message = Some(format!("Config error: {e}"));
                        self.ui.status_is_error = true;
                    }
                }
            }

            InputMode::DeleteConfirm { feed_url, .. } => {
                self.ui.input_mode = InputMode::Idle;
                self.ui.input = TuiInput::default();

                match self.config.feeds_file_path() {
                    Ok(path) => match remove_feed_from_file(&path, &feed_url) {
                        Ok(()) => {
                            self.reload_config();
                            self.ui.status_message = Some("Feed deleted.".into());
                            self.ui.status_is_error = false;
                        }
                        Err(e) => {
                            self.ui.status_message = Some(format!("Failed to delete feed: {e}"));
                            self.ui.status_is_error = true;
                        }
                    },
                    Err(e) => {
                        self.ui.status_message = Some(format!("Config error: {e}"));
                        self.ui.status_is_error = true;
                    }
                }
            }

            InputMode::EditFeedName { feed_url } => {
                let url = feed_url.clone();
                let new_name = self.ui.input.value().trim().to_owned();
                // Update in memory.
                if let Some(feed) = self.feeds.iter_mut().find(|f| f.url == url) {
                    feed.name = if new_name.is_empty() {
                        // Reset to feed URL as a temporary placeholder until next refresh.
                        url.clone()
                    } else {
                        new_name.clone()
                    };
                }
                // Persist to feeds.toml.
                let name_opt: Option<&str> = if new_name.is_empty() {
                    None
                } else {
                    Some(&new_name)
                };
                match self.config.feeds_file_path() {
                    Ok(path) => {
                        if let Err(e) = rename_feed_in_file(&path, &url, name_opt) {
                            self.ui.status_message = Some(format!("Failed to save: {e}"));
                            self.ui.status_is_error = true;
                        } else {
                            self.ui.status_message = None;
                        }
                    }
                    Err(e) => {
                        self.ui.status_message = Some(format!("Config error: {e}"));
                        self.ui.status_is_error = true;
                    }
                }
                self.ui.input_mode = InputMode::Idle;
                self.ui.input = TuiInput::default();
                // Invalidate column cache since the name width may have changed.
                self.ui.raw_author_col = usize::MAX;
            }
        }
    }

    /// Return the category title of the feed under the sidebar cursor, or an
    /// empty string when the feed is uncategorized or no categories exist.
    fn current_feed_category(&self) -> String {
        let Some(cursor_url) = self.ui.feed_cursor.as_deref() else {
            return String::new();
        };
        let mut last_category = String::new();
        for item in &self.sidebar.items {
            match item {
                SidebarItem::Category { title, .. } => {
                    last_category = title.clone();
                }
                SidebarItem::Feed { feed_index, .. } => {
                    if self.feeds.get(*feed_index).map(|feed| feed.url.as_str()) == Some(cursor_url)
                    {
                        return last_category;
                    }
                }
            }
        }
        String::new()
    }

    /// Reload `config.toml` and `feeds.toml` without restarting.
    ///
    /// - Re-reads both files from disk (falling back to defaults on error).
    /// - Rebuilds the sidebar/feed list, preserving cached articles and read status.
    /// - Keeps the current feed cursor/open feed URLs if still present; otherwise
    ///   falls back to the first feed / no open feed.
    pub fn reload_config(&mut self) {
        // Re-load config.
        let new_config = match Config::load() {
            Ok(c) => c,
            Err(e) => {
                self.ui.status_message = Some(format!("Config reload failed: {e}"));
                self.ui.status_is_error = true;
                return;
            }
        };

        // Re-load feeds file.
        let feeds_path = match new_config.feeds_file_path() {
            Ok(p) => p,
            Err(e) => {
                self.ui.status_message = Some(format!("Config reload failed: {e}"));
                self.ui.status_is_error = true;
                return;
            }
        };
        let feeds_file = match crate::feeds_config::FeedsFile::load(&feeds_path) {
            Ok(f) => f,
            Err(e) => {
                self.ui.status_message = Some(format!("Feeds reload failed: {e}"));
                self.ui.status_is_error = true;
                return;
            }
        };

        self.apply_reload(new_config, feeds_file);
    }

    /// Rebuild the feed/sidebar/theme state from an already-loaded config and
    /// feeds file. Extracted from `reload_config` so tests can exercise reload
    /// reconciliation without touching the user's config files.
    fn apply_reload(&mut self, new_config: Config, feeds_file: crate::feeds_config::FeedsFile) {
        // Rebuild sidebar and feed list.
        let (feed_configs, new_sidebar) = feeds_file.into_layout(&new_config.uncategorized_label);
        let old_cursor_url = self.ui.feed_cursor.clone();
        let old_open_url = self.ui.open_feed.clone();

        // Rebuild feed list (merges new config with existing cached articles).
        let new_feeds = build_feeds(feed_configs, &self.cache);

        // Re-load theme if it changed.
        let themes_dir = Config::themes_dir().ok();
        let new_theme = crate::theme::Theme::load(&new_config.theme, themes_dir.as_deref());

        self.config = new_config;
        self.theme = new_theme;
        self.sidebar = new_sidebar;
        self.feeds = new_feeds;

        let valid_urls: HashSet<String> = self.feeds.iter().map(|feed| feed.url.clone()).collect();
        self.ui
            .feed_positions
            .retain(|url, _| valid_urls.contains(url));

        self.ui.feed_cursor = self.resolve_feed_url(old_cursor_url.as_deref());
        self.ui.open_feed = old_open_url.filter(|url| valid_urls.contains(url));
        self.ui.raw_author_col = usize::MAX;

        let open_changed = if self.ui.open_feed.is_some() {
            self.reconcile_open_feed()
        } else {
            true
        };
        if open_changed {
            self.ui.article_scroll = 0;
        }
        self.mark_ui_dirty();
        self.render_current_article();
        self.ui.status_message = Some("Config reloaded.".into());
        self.ui.status_is_error = false;
    }

    /// Save the cache and navigation state on clean exit.
    pub fn on_exit(&mut self) -> Result<()> {
        self.sync_cache_feeds();
        let cache_res = self.cache.save_to(&self.cache_path);
        let ui_res = self.save_ui_position_now();
        cache_res.and(ui_res)
    }

    // ── Navigation helpers ───────────────────────────────────────────────────

    fn mark_ui_dirty(&mut self) {
        self.ui_dirty = true;
        self.ui_last_change = Instant::now();
    }

    fn snapshot_ui_position(&self) -> UiPosition {
        UiPosition {
            feed_cursor: self.ui.feed_cursor.clone(),
            open_feed: self.ui.open_feed.clone(),
            feeds: self.ui.feed_positions.clone(),
        }
    }

    fn save_ui_position_now(&mut self) -> Result<()> {
        let position = self.snapshot_ui_position();
        let result = position.save_to(&self.ui_state_path);
        self.ui_dirty = false;
        result
    }

    fn feed_cursor_position(&self) -> Option<usize> {
        let cursor_url = self.ui.feed_cursor.as_deref()?;
        self.sidebar.feed_order.iter().position(|&index| {
            self.feeds
                .get(index)
                .map(|feed| feed.url.as_str() == cursor_url)
                .unwrap_or(false)
        })
    }

    fn next_feed(&mut self) {
        let order = self.sidebar.feed_order.clone();
        if order.is_empty() {
            return;
        }
        let pos = self.feed_cursor_position().unwrap_or(0);
        if pos + 1 < order.len() {
            let new_index = order[pos + 1];
            self.ui.feed_cursor = self.feeds.get(new_index).map(|feed| feed.url.clone());
            self.mark_ui_dirty();
            if self.config.auto_open {
                self.open_feed_at_cursor();
            }
        }
    }

    fn prev_feed(&mut self) {
        let order = self.sidebar.feed_order.clone();
        if order.is_empty() {
            return;
        }
        let pos = self.feed_cursor_position().unwrap_or(0);
        if pos > 0 {
            let new_index = order[pos - 1];
            self.ui.feed_cursor = self.feeds.get(new_index).map(|feed| feed.url.clone());
            self.mark_ui_dirty();
            if self.config.auto_open {
                self.open_feed_at_cursor();
            }
        }
    }

    fn open_feed_at_cursor(&mut self) {
        let Some(feed_url) = self.ui.feed_cursor.clone() else {
            return;
        };
        if !self.feeds.iter().any(|feed| feed.url == feed_url) {
            return;
        }

        let already_open = self.ui.open_feed.as_deref() == Some(feed_url.as_str());
        if already_open && !self.config.auto_open {
            return;
        }

        if !already_open {
            self.ui.open_feed = Some(feed_url.clone());
            self.ui.article_scroll = 0;
            self.ui.raw_author_col = usize::MAX;
            self.mark_ui_dirty();
        }

        let open_changed = self.reconcile_open_feed();
        if open_changed {
            self.ui.article_scroll = 0;
        }

        if self.config.auto_open {
            self.open_article_at_cursor();
        } else if !already_open {
            self.render_current_article();
        }
    }

    fn open_article_at_cursor(&mut self) {
        let Some(feed_url) = self.ui.open_feed.clone() else {
            return;
        };
        let Some(feed) = self.feeds.iter().find(|feed| feed.url == feed_url) else {
            return;
        };
        let Some(cursor_id) = self
            .ui
            .feed_positions
            .get(&feed_url)
            .and_then(|position| position.article_cursor.clone())
        else {
            return;
        };
        if !feed.articles.iter().any(|article| article.id == cursor_id) {
            return;
        }
        let already_open = self
            .ui
            .feed_positions
            .get(&feed_url)
            .and_then(|position| position.open_article.as_deref())
            == Some(cursor_id.as_str());
        if already_open {
            return;
        }

        if let Some(position) = self.ui.feed_positions.get_mut(&feed_url) {
            position.open_article = Some(cursor_id.clone());
        } else {
            self.ui.feed_positions.insert(
                feed_url.clone(),
                FeedPosition {
                    article_cursor: Some(cursor_id.clone()),
                    open_article: Some(cursor_id.clone()),
                },
            );
        }
        self.cache.mark_read(&feed_url, &cursor_id);
        self.ui.article_scroll = 0;
        self.mark_ui_dirty();
        self.render_current_article();
    }

    fn move_article_cursor(&mut self, direction: ArticleMove) {
        let Some(feed_url) = self.ui.open_feed.clone() else {
            return;
        };
        let Some(feed) = self.feeds.iter().find(|feed| feed.url == feed_url) else {
            return;
        };
        if feed.articles.is_empty() {
            return;
        }
        let current = self.article_cursor_position(feed);
        let new_index = match (current, direction) {
            (None, _) => 0,
            (Some(current), ArticleMove::Next) => (current + 1).min(feed.articles.len() - 1),
            (Some(current), ArticleMove::Prev) => current.saturating_sub(1),
            (Some(_), ArticleMove::First) => 0,
            (Some(_), ArticleMove::Last) => feed.articles.len() - 1,
        };
        let new_id = feed.articles[new_index].id.clone();
        let old_id = self
            .ui
            .feed_positions
            .get(&feed_url)
            .and_then(|position| position.article_cursor.clone());
        if old_id.as_deref() == Some(new_id.as_str()) {
            if self.config.auto_open {
                self.open_article_at_cursor();
            }
            return;
        }
        self.ui
            .feed_positions
            .entry(feed_url)
            .or_default()
            .article_cursor = Some(new_id);
        self.mark_ui_dirty();
        if self.config.auto_open {
            self.open_article_at_cursor();
        }
    }

    fn first_unread_or_first(feed: &Feed, cache: &Cache) -> Option<String> {
        feed.articles
            .iter()
            .find(|article| !cache.is_read(&feed.url, &article.id))
            .or_else(|| feed.articles.first())
            .map(|article| article.id.clone())
    }

    /// Reconcile the open feed's cursor/open-article IDs against its current
    /// article list. Returns `true` when the open article was cleared.
    fn reconcile_open_feed(&mut self) -> bool {
        let Some(feed_url) = self.ui.open_feed.clone() else {
            return false;
        };
        let Some(feed) = self.feeds.iter().find(|feed| feed.url == feed_url) else {
            return false;
        };
        let article_ids: HashSet<String> = feed
            .articles
            .iter()
            .map(|article| article.id.clone())
            .collect();
        let fallback = Self::first_unread_or_first(feed, &self.cache);

        let mut changed = false;
        let mut open_cleared = false;
        let position = self.ui.feed_positions.entry(feed_url).or_default();
        let cursor_valid = position
            .article_cursor
            .as_deref()
            .map(|id| article_ids.contains(id))
            .unwrap_or(false);
        if !cursor_valid && position.article_cursor != fallback {
            position.article_cursor = fallback;
            changed = true;
        }
        if let Some(open_id) = position.open_article.as_deref() {
            if !article_ids.contains(open_id) {
                position.open_article = None;
                open_cleared = true;
                changed = true;
            }
        }
        if changed {
            self.mark_ui_dirty();
        }
        open_cleared
    }

    fn scroll_down(&mut self) {
        let page = self.ui.article_view_height.max(1);
        let max_scroll = (self.ui.article_content_height)
            .saturating_sub(self.ui.article_view_height as usize)
            .min(u16::MAX as usize) as u16;
        self.ui.article_scroll = self.ui.article_scroll.saturating_add(page).min(max_scroll);
    }

    fn scroll_up(&mut self) {
        let page = self.ui.article_view_height.max(1);
        self.ui.article_scroll = self.ui.article_scroll.saturating_sub(page);
    }

    fn scroll_line_down(&mut self) {
        let max_scroll = (self.ui.article_content_height)
            .saturating_sub(self.ui.article_view_height as usize)
            .min(u16::MAX as usize) as u16;
        self.ui.article_scroll = self.ui.article_scroll.saturating_add(1).min(max_scroll);
    }

    fn scroll_line_up(&mut self) {
        self.ui.article_scroll = self.ui.article_scroll.saturating_sub(1);
    }

    // ── State helpers ────────────────────────────────────────────────────────

    /// Return the feed under the sidebar cursor, if any.
    pub fn feed_under_cursor(&self) -> Option<&Feed> {
        let url = self.ui.feed_cursor.as_deref()?;
        self.feeds.iter().find(|feed| feed.url == url)
    }

    /// Return the open feed whose articles are displayed, if any.
    pub fn open_feed(&self) -> Option<&Feed> {
        let url = self.ui.open_feed.as_deref()?;
        self.feeds.iter().find(|feed| feed.url == url)
    }

    /// Return the articles of the open feed.
    pub fn open_articles(&self) -> &[Article] {
        self.open_feed()
            .map(|feed| feed.articles.as_slice())
            .unwrap_or_default()
    }

    /// Return the currently displayed (open) article, if any.
    pub fn open_article(&self) -> Option<&Article> {
        let feed = self.open_feed()?;
        let open_id = self
            .ui
            .feed_positions
            .get(&feed.url)?
            .open_article
            .as_deref()?;
        feed.articles.iter().find(|article| article.id == open_id)
    }

    pub fn article_cursor_position(&self, feed: &Feed) -> Option<usize> {
        let cursor_id = self
            .ui
            .feed_positions
            .get(&feed.url)?
            .article_cursor
            .as_deref()?;
        feed.articles
            .iter()
            .position(|article| article.id == cursor_id)
    }

    pub fn open_article_position(&self, feed: &Feed) -> Option<usize> {
        let open_id = self
            .ui
            .feed_positions
            .get(&feed.url)?
            .open_article
            .as_deref()?;
        feed.articles
            .iter()
            .position(|article| article.id == open_id)
    }

    /// Re-render the article body for the open article into `self.article_lines`.
    fn render_current_article(&mut self) {
        // Build styles before borrowing self.feeds so the self.theme borrow is
        // fully released before we take references into self.feeds.
        let styles = {
            let t = &self.theme;
            ArticleStyles {
                h1: t.style("article.h1"),
                h2: t.style("article.h2"),
                h3: t.style("article.h3"),
                code: t.style("article.code"),
                link: t.style("article.link"),
                quote: t.style("article.quote"),
            }
        };
        let width = self.ui.article_view_width;

        let open_url = self.ui.open_feed.as_deref();
        let open_id = open_url
            .and_then(|url| self.ui.feed_positions.get(url))
            .and_then(|position| position.open_article.as_deref());
        let (content, description): (&str, &str) = self
            .feeds
            .iter()
            .find(|feed| Some(feed.url.as_str()) == open_url)
            .and_then(|feed| {
                open_id.and_then(|id| feed.articles.iter().find(|article| article.id == id))
            })
            .map(|article| {
                (
                    article.content.as_str(),
                    article.description.as_deref().unwrap_or(""),
                )
            })
            .unwrap_or(("", ""));

        self.article_lines = html_to_lines(content, styles, width);
        self.description_lines = html_to_lines(description, styles, width);
        self.rendered_at_width = width;
    }

    /// Re-render the article if the panel width changed since the last render.
    /// Called from the event loop after each frame so the first frame's width
    /// is used immediately (without waiting for a keypress).
    pub fn rerender_if_width_changed(&mut self) {
        if self.ui.article_view_width != 0 && self.ui.article_view_width != self.rendered_at_width {
            self.render_current_article();
        }
    }

    /// Merge freshly fetched articles into the correct feed slot.
    fn apply_fetch_result(
        &mut self,
        url: &str,
        feed_title: Option<String>,
        articles: Vec<Article>,
    ) {
        if let Some(feed) = self.feeds.iter_mut().find(|f| f.url == url) {
            feed.articles = articles;
            feed.last_fetched = Some(Utc::now());
            // When no name was configured in feeds.toml the feed starts with its
            // URL as a placeholder name.  Update it with the title from the feed
            // itself as soon as we have one.
            if feed.name == url {
                if let Some(title) = feed_title {
                    feed.name = title;
                }
            }
        }

        // If the fetch was for the currently displayed feed, reconcile its
        // saved article IDs without auto-opening anything.
        if self.ui.open_feed.as_deref() == Some(url) {
            self.ui.raw_author_col = usize::MAX; // new articles may have different author widths
            let open_changed = self.reconcile_open_feed();
            if open_changed {
                self.ui.article_scroll = 0;
            }
            self.render_current_article();
        }
    }

    /// Copy current in-memory feeds back into `cache.feeds` before saving.
    fn sync_cache_feeds(&mut self) {
        self.cache.feeds = self.feeds.clone();
    }
}

// ── Free functions ────────────────────────────────────────────────────────────

/// Build the live feed list by merging `feed_configs` entries with cached article data.
fn build_feeds(feed_configs: Vec<FeedConfig>, cache: &Cache) -> Vec<Feed> {
    let cache_map: std::collections::HashMap<&str, &Feed> =
        cache.feeds.iter().map(|f| (f.url.as_str(), f)).collect();

    feed_configs
        .into_iter()
        .map(|fc| {
            if let Some(cached) = cache_map.get(fc.url.as_str()) {
                let mut feed = (*cached).clone();
                // Config name takes precedence over any cached name.
                if let Some(name) = &fc.name {
                    feed.name = name.clone();
                }
                // Defensive dedup: drop any articles whose ID has already
                // been seen.  Normally articles are dedup'd in fetch_feed(),
                // but old caches written before that fix may still contain
                // duplicates.
                let mut seen = std::collections::HashSet::new();
                feed.articles.retain(|a| seen.insert(a.id.clone()));
                feed
            } else {
                Feed::new(&fc.url, fc.name.clone().unwrap_or_else(|| fc.url.clone()))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feeds_config::{FeedConfig, FeedsFile, SidebarItem, SidebarLayout};
    use crate::state::{FeedPosition, UiPosition};
    use crossterm::event::{KeyEvent, KeyModifiers};
    use std::collections::HashMap;

    fn article(id: &str) -> Article {
        Article {
            id: id.to_owned(),
            title: format!("Article {id}"),
            url: None,
            author: None,
            published: None,
            description: None,
            categories: vec![],
            content: String::new(),
        }
    }

    fn feed(url: &str, article_ids: &[&str]) -> Feed {
        Feed {
            url: url.to_owned(),
            name: url.to_owned(),
            articles: article_ids.iter().map(|id| article(id)).collect(),
            last_fetched: None,
        }
    }

    fn make_app(
        feeds: Vec<Feed>,
        auto_open: bool,
        mut ui_position: UiPosition,
        ui_state_path: std::path::PathBuf,
    ) -> App {
        let cache = Cache {
            feeds: feeds.clone(),
            ..Default::default()
        };
        let mut items = Vec::new();
        let mut feed_order = Vec::new();
        for (i, _feed) in feeds.iter().enumerate() {
            items.push(SidebarItem::Feed {
                feed_index: i,
                indented: false,
            });
            feed_order.push(i);
        }
        let sidebar = SidebarLayout {
            items,
            has_categories: false,
            feed_order,
        };
        let feed_configs = feeds
            .iter()
            .map(|f| FeedConfig {
                url: f.url.clone(),
                name: Some(f.name.clone()),
            })
            .collect();
        if ui_position.feeds.is_empty() {
            ui_position.feeds = HashMap::new();
        }
        let cache_path = ui_state_path.with_file_name("cache.json");
        App::new(
            Config {
                auto_open,
                ..Config::default()
            },
            Theme::load_builtin_dark(),
            cache,
            feed_configs,
            sidebar,
            ui_position,
            AppPaths {
                cache_path,
                ui_state_path,
            },
        )
    }

    fn tmp_path() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("ui_state.json");
        (dir, path)
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn press(app: &mut App, code: KeyCode) {
        assert!(app.handle_key(key(code)));
    }

    #[test]
    fn manual_start_selects_first_feed_but_opens_nothing() {
        let (_dir, path) = tmp_path();
        let app = make_app(
            vec![feed("f1", &["a1", "a2"]), feed("f2", &["b1"])],
            false,
            UiPosition::default(),
            path,
        );
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f1"));
        assert_eq!(app.ui.open_feed, None);
        assert!(app.open_feed().is_none());
        assert!(app.open_article().is_none());
        assert!(!app.cache.is_read("f1", "a1"));
    }

    #[test]
    fn feed_cursor_move_keeps_open_feed_and_article() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1", "a2"]), feed("f2", &["b1"])],
            false,
            UiPosition::default(),
            path,
        );
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.ui.open_feed.as_deref(), Some("f1"));
        assert_eq!(app.open_article().unwrap().id, "a1");

        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f2"));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f1"));
        assert_eq!(app.open_article().unwrap().id, "a1");
        assert_eq!(app.feed_under_cursor().unwrap().url, "f2");
        assert_eq!(app.open_feed().unwrap().url, "f1");
    }

    #[test]
    fn space_opens_feed_restores_positions_without_opening_article() {
        let (_dir, path) = tmp_path();
        let mut feeds_positions = HashMap::new();
        feeds_positions.insert(
            "f2".to_owned(),
            FeedPosition {
                article_cursor: Some("b2".to_owned()),
                open_article: Some("b1".to_owned()),
            },
        );
        let position = UiPosition {
            feed_cursor: Some("f2".to_owned()),
            open_feed: None,
            feeds: feeds_positions,
        };
        let mut app = make_app(
            vec![feed("f1", &["a1"]), feed("f2", &["b1", "b2"])],
            false,
            position,
            path,
        );
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f2"));
        assert_eq!(app.ui.open_feed, None);

        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f2"));
        let pos = app.ui.feed_positions.get("f2").unwrap();
        assert_eq!(pos.article_cursor.as_deref(), Some("b2"));
        assert_eq!(pos.open_article.as_deref(), Some("b1"));
        assert_eq!(app.open_article().unwrap().id, "b1");
        assert!(!app.cache.is_read("f2", "b1"));
    }

    #[test]
    fn new_feed_falls_back_to_first_unread_or_first_article() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![
                feed("f1", &["a1", "a2"]),
                feed("f2", &[]),
                feed("f3", &["c1", "c2"]),
            ],
            false,
            UiPosition::default(),
            path,
        );
        app.cache.mark_read("f3", "c1");
        app.cache.mark_read("f3", "c2");

        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a1")
        );
        press(&mut app, KeyCode::Char('k')); // clamp at first? no-op
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a1")
        );

        // Move to empty feed and open it.
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f2"));
        assert_eq!(app.ui.feed_positions["f2"].article_cursor, None);

        // Move to all-read feed and open it: falls back to article index 0.
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f3"));
        assert_eq!(
            app.ui.feed_positions["f3"].article_cursor.as_deref(),
            Some("c1")
        );
    }

    #[test]
    fn article_cursor_moves_without_opening_or_reading() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1", "a2"])],
            false,
            UiPosition::default(),
            path,
        );
        press(&mut app, KeyCode::Char(' '));
        assert!(app.open_article().is_none());

        press(&mut app, KeyCode::Right);
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a2")
        );
        assert!(app.open_article().is_none());
        assert!(!app.cache.is_read("f1", "a2"));

        press(&mut app, KeyCode::Enter);
        assert_eq!(app.open_article().unwrap().id, "a2");
        assert!(app.cache.is_read("f1", "a2"));
        app.ui.article_scroll = 5;

        // Cursor movement leaves the open article and scroll position alone.
        press(&mut app, KeyCode::Left);
        assert_eq!(app.open_article().unwrap().id, "a2");
        assert_eq!(app.ui.article_scroll, 5);
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a1")
        );

        press(&mut app, KeyCode::End);
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a2")
        );
        press(&mut app, KeyCode::Home);
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a1")
        );
    }

    #[test]
    fn enter_opens_article_marks_read_and_is_idempotent() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1", "a2"])],
            false,
            UiPosition::default(),
            path,
        );
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.open_article().unwrap().id, "a2");
        assert!(app.cache.is_read("f1", "a2"));
        app.ui.article_scroll = 7;

        press(&mut app, KeyCode::Enter);
        assert_eq!(app.open_article().unwrap().id, "a2");
        assert_eq!(app.ui.article_scroll, 7);

        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.open_article().unwrap().id, "a1");
        assert!(app.cache.is_read("f1", "a1"));
        assert_eq!(app.ui.article_scroll, 0);
    }

    #[test]
    fn legacy_auto_open_fresh_start_and_movement() {
        let (_dir, path) = tmp_path();
        let mut position = UiPosition::default();
        position.feeds.insert(
            "f1".to_owned(),
            FeedPosition {
                article_cursor: None,
                open_article: None,
            },
        );
        let mut app = make_app(
            vec![feed("f1", &["a1", "a2"]), feed("f2", &["b1", "b2"])],
            true,
            position,
            path,
        );
        // Fresh startup opens first feed and first unread (a1).
        assert_eq!(app.ui.open_feed.as_deref(), Some("f1"));
        assert_eq!(app.open_article().unwrap().id, "a1");
        assert!(app.cache.is_read("f1", "a1"));

        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f2"));
        assert_eq!(app.open_article().unwrap().id, "b1");
        assert!(app.cache.is_read("f2", "b1"));

        press(&mut app, KeyCode::Right);
        assert_eq!(app.open_article().unwrap().id, "b2");
        assert!(app.cache.is_read("f2", "b2"));
    }

    #[test]
    fn legacy_auto_open_restores_saved_state_without_auto_opening_on_startup() {
        let (_dir, path) = tmp_path();
        let mut positions = HashMap::new();
        positions.insert(
            "f1".to_owned(),
            FeedPosition {
                article_cursor: Some("a2".to_owned()),
                open_article: Some("a1".to_owned()),
            },
        );
        let position = UiPosition {
            feed_cursor: Some("f1".to_owned()),
            open_feed: Some("f1".to_owned()),
            feeds: positions,
        };
        let mut app = make_app(
            vec![feed("f1", &["a1", "a2"]), feed("f2", &["b1"])],
            true,
            position,
            path,
        );
        assert_eq!(app.open_article().unwrap().id, "a1");
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a2")
        );
        assert!(!app.cache.is_read("f1", "a1"));

        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(app.open_article().unwrap().id, "a2");
        assert!(app.cache.is_read("f1", "a2"));
    }

    #[test]
    fn stale_persisted_refs_are_dropped_without_reading() {
        let (_dir, path) = tmp_path();
        let mut positions = HashMap::new();
        positions.insert(
            "f1".to_owned(),
            FeedPosition {
                article_cursor: Some("gone".to_owned()),
                open_article: Some("gone-too".to_owned()),
            },
        );
        let position = UiPosition {
            feed_cursor: Some("missing-feed".to_owned()),
            open_feed: Some("f1".to_owned()),
            feeds: positions,
        };
        let app = make_app(
            vec![feed("f1", &["a1", "a2"]), feed("f2", &["b1"])],
            false,
            position,
            path,
        );
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f1"));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f1"));
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a1")
        );
        assert_eq!(app.ui.feed_positions["f1"].open_article, None);
        assert!(!app.cache.is_read("f1", "a1"));
    }

    #[test]
    fn refresh_reconciles_open_feed_and_initializes_missing_cursor() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(vec![feed("f1", &[])], false, UiPosition::default(), path);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f1"));
        assert_eq!(app.ui.feed_positions["f1"].article_cursor, None);

        app.apply_fetch_result("f1", None, vec![article("a1"), article("a2")]);
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a1")
        );
        assert!(app.open_article().is_none());

        press(&mut app, KeyCode::Enter);
        assert_eq!(app.open_article().unwrap().id, "a1");
        app.apply_fetch_result("f1", None, vec![article("a2")]);
        assert_eq!(
            app.ui.feed_positions["f1"].article_cursor.as_deref(),
            Some("a2")
        );
        assert!(app.open_article().is_none());
        assert_eq!(app.ui.article_scroll, 0);
    }

    #[test]
    fn help_key_and_h_alias_open_close_popup_modally() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1"]), feed("f2", &["b1"])],
            false,
            UiPosition::default(),
            path,
        );
        press(&mut app, KeyCode::Char('?'));
        assert!(app.ui.help_open);
        assert_eq!(app.ui.help_scroll, 0);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f1"));
        press(&mut app, KeyCode::Esc);
        assert!(!app.ui.help_open);

        press(&mut app, KeyCode::Char('h'));
        assert!(app.ui.help_open);
        press(&mut app, KeyCode::Char('h'));
        assert!(!app.ui.help_open);

        app.config.keys.help = "F1".to_string();
        press(&mut app, KeyCode::F(1));
        assert!(app.ui.help_open);
        press(&mut app, KeyCode::Esc);
        assert!(!app.ui.help_open);
    }

    #[test]
    fn help_scroll_keys_clamp_to_viewport() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1"])],
            false,
            UiPosition::default(),
            path,
        );
        press(&mut app, KeyCode::Char('?'));
        app.ui.help_content_height = 100;
        app.ui.help_viewport_height = 10;
        press(&mut app, KeyCode::PageDown);
        assert_eq!(app.ui.help_scroll, 10);
        for _ in 0..10 {
            press(&mut app, KeyCode::PageDown);
        }
        assert_eq!(app.ui.help_scroll, 90);
        press(&mut app, KeyCode::Down);
        assert_eq!(app.ui.help_scroll, 90);
        press(&mut app, KeyCode::Up);
        assert_eq!(app.ui.help_scroll, 89);
        press(&mut app, KeyCode::PageUp);
        assert_eq!(app.ui.help_scroll, 79);
    }

    #[test]
    fn h_alias_does_not_override_explicit_binding() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1"]), feed("f2", &["b1"])],
            false,
            UiPosition::default(),
            path,
        );
        app.config.keys.feed_down = "h".to_string();
        press(&mut app, KeyCode::Char('h'));
        assert!(!app.ui.help_open);
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f2"));
    }

    #[test]
    fn w_alias_opens_browser_only_when_unbound() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1"])],
            false,
            UiPosition::default(),
            path,
        );
        app.feeds[0].articles[0].url = Some("ftp://example.com/article".to_string());
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('w'));
        assert!(app.ui.status_is_error);
        assert!(app
            .ui
            .status_message
            .as_deref()
            .unwrap_or("")
            .contains("URL scheme not allowed"));

        let (_dir2, path2) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1"]), feed("f2", &["b1"])],
            false,
            UiPosition::default(),
            path2,
        );
        app.config.keys.feed_down = "w".to_string();
        press(&mut app, KeyCode::Char('w'));
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f2"));
        assert!(app.ui.status_message.is_none());
    }

    #[test]
    fn legacy_auto_open_boundary_article_move_opens_cursor_article() {
        let (_dir, path) = tmp_path();
        let mut positions = HashMap::new();
        positions.insert(
            "f1".to_owned(),
            FeedPosition {
                article_cursor: Some("a2".to_owned()),
                open_article: Some("a1".to_owned()),
            },
        );
        let position = UiPosition {
            feed_cursor: Some("f1".to_owned()),
            open_feed: Some("f1".to_owned()),
            feeds: positions,
        };
        let mut app = make_app(vec![feed("f1", &["a1", "a2"])], true, position, path);
        assert_eq!(app.open_article().unwrap().id, "a1");

        press(&mut app, KeyCode::Right);
        assert_eq!(app.open_article().unwrap().id, "a2");
        assert!(app.cache.is_read("f1", "a2"));

        // Moving at the last article is still an article-cursor action and
        // opens the cursor article in legacy mode.
        press(&mut app, KeyCode::Home);
        assert_eq!(app.open_article().unwrap().id, "a1");
        press(&mut app, KeyCode::Left);
        assert_eq!(app.open_article().unwrap().id, "a1");
    }

    #[test]
    fn persistence_roundtrip_via_app_on_exit() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1", "a2"]), feed("f2", &["b1", "b2"])],
            false,
            UiPosition::default(),
            path.clone(),
        );
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('j'));
        app.on_exit().unwrap();
        assert!(path.with_file_name("cache.json").exists());
        let saved = UiPosition::load_from(&path);
        assert_eq!(saved.feed_cursor.as_deref(), Some("f2"));
        assert_eq!(saved.open_feed.as_deref(), Some("f1"));
        let pos = saved.feeds.get("f1").unwrap();
        assert_eq!(pos.article_cursor.as_deref(), Some("a2"));
        assert_eq!(pos.open_article.as_deref(), Some("a2"));
    }

    #[test]
    fn tick_debounce_saves_dirty_ui_state_and_clears_dirty_after_failure() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1"])],
            false,
            UiPosition::default(),
            path.clone(),
        );
        press(&mut app, KeyCode::Char(' '));
        app.ui_dirty = true;
        app.ui_last_change = Instant::now() - Duration::from_secs(2);
        app.tick();
        assert!(!app.ui_dirty);
        let saved = UiPosition::load_from(&path);
        assert_eq!(saved.open_feed.as_deref(), Some("f1"));

        let dir = tempfile::TempDir::new().unwrap();
        let blocked = dir.path().join("blocked");
        std::fs::create_dir_all(&blocked).unwrap();
        app.ui_state_path = blocked;
        app.ui_dirty = true;
        app.ui_last_change = Instant::now() - Duration::from_secs(2);
        app.tick();
        assert!(!app.ui_dirty);
    }

    #[test]
    fn stale_open_feed_url_is_cleared() {
        let (_dir, path) = tmp_path();
        let position = UiPosition {
            feed_cursor: Some("f2".to_owned()),
            open_feed: Some("missing-feed".to_owned()),
            feeds: HashMap::new(),
        };
        let app = make_app(
            vec![feed("f1", &["a1"]), feed("f2", &["b1"])],
            false,
            position,
            path,
        );
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f2"));
        assert_eq!(app.ui.open_feed, None);
        assert!(app.open_article().is_none());
    }

    #[test]
    fn legacy_auto_open_stale_open_feed_opens_valid_feed_cursor() {
        let (_dir, path) = tmp_path();
        let position = UiPosition {
            feed_cursor: Some("f2".to_owned()),
            open_feed: Some("missing-feed".to_owned()),
            feeds: HashMap::new(),
        };
        let app = make_app(
            vec![feed("f1", &["a1"]), feed("f2", &["b1", "b2"])],
            true,
            position,
            path,
        );
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f2"));
        assert_eq!(app.ui.open_feed.as_deref(), Some("f2"));
        assert_eq!(app.open_article().unwrap().id, "b1");
        assert!(app.cache.is_read("f2", "b1"));
        assert!(!app.cache.is_read("f1", "a1"));
    }

    #[test]
    fn cursor_actions_target_feed_under_cursor() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1"]), feed("f2", &["b1"])],
            false,
            UiPosition::default(),
            path,
        );
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.open_feed().unwrap().url, "f1");
        assert_eq!(app.feed_under_cursor().unwrap().url, "f2");

        app.start_delete_feed();
        match &app.ui.input_mode {
            InputMode::DeleteConfirm { feed_url, .. } => assert_eq!(feed_url, "f2"),
            other => panic!("unexpected input mode: {other:?}"),
        }
        app.ui.input_mode = InputMode::Idle;
        app.start_edit_feed();
        assert_eq!(app.ui.input.value(), "f2");
    }

    #[test]
    fn apply_reload_reconciles_deleted_and_surviving_feeds() {
        let (_dir, path) = tmp_path();
        let mut app = make_app(
            vec![feed("f1", &["a1", "a2"]), feed("f2", &["b1"])],
            false,
            UiPosition::default(),
            path,
        );
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Enter);
        app.ui.article_scroll = 4;

        // Reload with both feeds: surviving open feed preserves scroll.
        let both = FeedsFile {
            categories: vec![],
            uncategorized: vec![
                FeedConfig {
                    url: "f1".to_owned(),
                    name: Some("f1".to_owned()),
                },
                FeedConfig {
                    url: "f2".to_owned(),
                    name: Some("f2".to_owned()),
                },
            ],
        };
        app.apply_reload(Config::default(), both);
        assert_eq!(app.ui.open_feed.as_deref(), Some("f1"));
        assert_eq!(app.ui.article_scroll, 4);

        // Reload without the open feed: clear open state and fall back cursor.
        let only_f2 = FeedsFile {
            categories: vec![],
            uncategorized: vec![FeedConfig {
                url: "f2".to_owned(),
                name: Some("f2".to_owned()),
            }],
        };
        app.apply_reload(Config::default(), only_f2);
        assert_eq!(app.ui.feed_cursor.as_deref(), Some("f2"));
        assert_eq!(app.ui.open_feed, None);
        assert_eq!(app.ui.article_scroll, 0);
        assert!(!app.ui.feed_positions.contains_key("f1"));
        assert!(app.open_article().is_none());
    }
}
