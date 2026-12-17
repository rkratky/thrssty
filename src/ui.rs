use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, Borders, Clear, List, ListItem, ListState, Padding, Paragraph, Scrollbar,
        ScrollbarOrientation, ScrollbarState, Wrap,
    },
    Frame,
};

use crate::app::App;
use crate::feed::Article;
use crate::feeds_config::SidebarItem;
use crate::state::InputMode;

/// Draw the entire TUI for one frame.
///
/// Layout:
/// ```text
/// ┌──────────────┬────────────────────────────────┐
/// │              │  Article List                  │
/// │  Feed        ├────────────────────────────────┤
/// │  Sidebar     │                                │
/// │              │  Article View                  │
/// │              │                                │
/// ├──────────────┴────────────────────────────────┤
/// │  Input / Status line                          │
/// │  Key hints                                    │
/// └───────────────────────────────────────────────┘
/// ```
pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();

    // Outer: main content | input/status line | key-hints line.
    let outer = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(area);
    let main_area = outer[0];
    let input_area = outer[1];
    let hints_area = outer[2];

    // Main: feed sidebar | right content.
    let sidebar_pct = app.config.layout.sidebar_width;
    let main_chunks = Layout::horizontal([Constraint::Percentage(sidebar_pct), Constraint::Min(0)])
        .split(main_area);

    // Right content: article list | article view.
    let list_pct = app.config.layout.article_list_height;
    let content_chunks = Layout::vertical([Constraint::Percentage(list_pct), Constraint::Min(0)])
        .split(main_chunks[1]);

    // Expose the article view dimensions so the App can clamp scrolling and size renders.
    // Height: inner rows, minus the top and bottom borders.
    app.ui.article_view_height = content_chunks[1].height.saturating_sub(2);
    // Inner width: area minus 2 border cols minus 2 padding cols (Padding::horizontal(1)).
    app.ui.article_view_width = content_chunks[1].width.saturating_sub(4);

    draw_feed_sidebar(frame, app, main_chunks[0]);
    draw_article_list(frame, app, content_chunks[0]);
    draw_article_view(frame, app, content_chunks[1]);
    draw_input_line(frame, app, input_area);
    draw_hints_line(frame, app, hints_area);
    if app.ui.help_open {
        draw_help_popup(frame, app, area);
    }
}

// ── Feed sidebar ─────────────────────────────────────────────────────────────

fn draw_feed_sidebar(frame: &mut Frame, app: &mut App, area: Rect) {
    let t = &app.theme;
    let bg_style = t.style("ui.background");

    // Inner width available for text (subtract 2 border columns).
    let inner_width = area.width.saturating_sub(2) as usize;

    let cursor_url = app.ui.feed_cursor.as_deref();
    let open_url = app.ui.open_feed.as_deref();

    // Find which sidebar row the currently selected feed is on (for ListState scroll).
    let selected_row = app.sidebar.items.iter().position(|item| {
        matches!(
            item,
            SidebarItem::Feed { feed_index, .. }
                if app.feeds.get(*feed_index).map(|feed| Some(feed.url.as_str()) == cursor_url).unwrap_or(false)
        )
    });

    let items: Vec<ListItem> = app
        .sidebar
        .items
        .iter()
        .map(|item| match item {
            SidebarItem::Category {
                title,
                feed_indices,
            } => {
                // Aggregate total and unread counts across all feeds in this category.
                let (total, unread) = feed_indices.iter().fold((0usize, 0usize), |(t, u), &idx| {
                    if let Some(feed) = app.feeds.get(idx) {
                        let feed_unread = app.cache.unread_count(&feed.url, &feed.articles);
                        (t + feed.articles.len(), u + feed_unread)
                    } else {
                        (t, u)
                    }
                });

                let indicator = if unread > 0 { "● " } else { "  " };
                let counts = format!(" ({unread})/{total}");
                // 0-indent for category headers; "indicator" (2) + name + counts.
                let name_width = inner_width
                    .saturating_sub(2) // indicator
                    .saturating_sub(counts.len());
                let name = truncate(title, name_width);

                let style = if unread > 0 {
                    t.style("category.unread")
                } else {
                    t.style("category.read")
                };

                let text = format!("{indicator}{name:<name_width$}{counts}");
                ListItem::new(Span::styled(text, style))
            }

            SidebarItem::Feed {
                feed_index,
                indented,
            } => {
                let Some(feed) = app.feeds.get(*feed_index) else {
                    return ListItem::new(Line::raw(""));
                };
                let unread = app.cache.unread_count(&feed.url, &feed.articles);
                let total = feed.articles.len();
                let is_cursor = Some(feed.url.as_str()) == cursor_url;
                let is_open = Some(feed.url.as_str()) == open_url;

                let indent = if *indented { "  " } else { "" };
                let indicator = if unread > 0 { "● " } else { "  " };
                let open_prefix = if is_open { "▸ " } else { "  " };
                let prefix_len = 2 + indent.chars().count() + 2; // open marker + indent + indicator
                let counts = format!(" ({unread})/{total}");
                let name_width = inner_width
                    .saturating_sub(prefix_len)
                    .saturating_sub(counts.len());
                let name = truncate(&feed.name, name_width);

                let has_error = app.feed_errors.contains(&feed.url);
                let mut style = if has_error {
                    t.style("feed.error")
                } else if unread > 0 {
                    t.style("feed.unread")
                } else {
                    t.style("feed.read")
                };
                if is_open {
                    style = style.patch(t.style("feed.open"));
                }
                if is_cursor {
                    style = style.patch(t.style("feed.selected"));
                }

                let text = format!("{indent}{open_prefix}{indicator}{name:<name_width$}{counts}");
                ListItem::new(Span::styled(text, style))
            }
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(selected_row);

    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(
            " Feeds ",
            t.style("ui.text").add_modifier(Modifier::BOLD),
        ))
        .style(bg_style);

    // All item styling is applied explicitly above; highlight_style adds nothing extra.
    let list = List::new(items).block(block);

    frame.render_stateful_widget(list, area, &mut list_state);

    // Store scroll offset for accurate scrollbar display next frame.
    let offset = list_state.offset();
    app.ui.sidebar_list_offset = offset;

    let viewport_rows = area.height.saturating_sub(2) as usize;
    let total_rows = app.sidebar.items.len();
    draw_scrollbar(
        frame,
        area,
        total_rows,
        offset,
        viewport_rows,
        t.style("ui.text"),
    );
}

// ── Article list ──────────────────────────────────────────────────────────────

fn draw_article_list(frame: &mut Frame, app: &mut App, area: Rect) {
    let t = &app.theme;
    let bg_style = t.style("ui.background");

    let open_url = app.ui.open_feed.clone();
    let open_feed = open_url
        .as_deref()
        .and_then(|url| app.feeds.iter().find(|feed| feed.url == url));
    let (feed_name, feed_url, articles): (&str, &str, &[Article]) = match open_feed {
        Some(feed) => (
            feed.name.as_str(),
            feed.url.as_str(),
            feed.articles.as_slice(),
        ),
        None => ("", "", &[]),
    };
    let article_cursor = if open_feed.is_some() {
        app.ui
            .feed_positions
            .get(feed_url)
            .and_then(|position| position.article_cursor.as_deref())
            .and_then(|id| articles.iter().position(|article| article.id == id))
    } else {
        None
    };
    let article_open = if open_feed.is_some() {
        app.ui
            .feed_positions
            .get(feed_url)
            .and_then(|position| position.open_article.as_deref())
            .and_then(|id| articles.iter().position(|article| article.id == id))
    } else {
        None
    };

    // ── Column widths ─────────────────────────────────────────────────────────
    // Layout: [borders 2][open 2][indicator 2][title + space 1][author col][2 sep][date 10][slack 2]
    let date_width: usize = 10;
    let slack: usize = 2; // small right-margin buffer
    let inner_width = (area.width as usize).saturating_sub(2); // minus borders

    // Max author column is capped at a configurable percentage of inner width.
    let max_author_pct = app.config.layout.max_author_col_pct as usize;

    // Compute the widest author name across all articles in this feed, capped.
    // The raw max is cached in UiState (sentinel usize::MAX = not yet computed)
    // and only recomputed when the open feed changes or new articles arrive.
    if open_feed.is_some() && app.ui.raw_author_col == usize::MAX {
        app.ui.raw_author_col = articles
            .iter()
            .filter_map(|a| a.author.as_deref())
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0);
    }
    let author_col: usize = app
        .ui
        .raw_author_col
        .min(inner_width * max_author_pct / 100);

    // 2 separator spaces between author column and date (only when column is used).
    let author_section: usize = if author_col > 0 { author_col + 2 } else { 0 };

    let title_width =
        (area.width as usize).saturating_sub(2 + 4 + 1 + author_section + date_width + slack);

    let open_feed_label = pretty_key(&app.config.keys.open_feed);
    let refresh_label = pretty_key(&app.config.keys.refresh_feed);

    let items: Vec<ListItem> = articles
        .iter()
        .enumerate()
        .map(|(i, article)| {
            let is_cursor = article_cursor == Some(i);
            let is_open = article_open == Some(i);
            let is_read = app.cache.is_read(feed_url, &article.id);

            let indicator = if is_read { "  " } else { "● " };
            let open_prefix = if is_open { "▸ " } else { "  " };

            let date_str = article
                .published
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| " ".repeat(date_width));

            let title = truncate(&article.title, title_width);

            let indicator_style = if is_read {
                t.style("article.read")
            } else {
                t.style("article.unread")
            };
            let base_style = if is_read {
                t.style("article.read")
            } else {
                t.style("article.unread")
            };
            let mut title_style = if is_open {
                t.style("article.open").patch(base_style)
            } else {
                base_style
            };
            if is_cursor {
                title_style = title_style.patch(t.style("article.selected"));
            }

            let mut spans = vec![
                Span::styled(open_prefix.to_string(), title_style),
                Span::styled(indicator.to_string(), indicator_style),
                Span::styled(
                    format!("{:<title_width$} ", title, title_width = title_width),
                    title_style,
                ),
            ];

            if author_col > 0 {
                let raw_author = article.author.as_deref().unwrap_or("");
                // Truncate to the capped column width, then right-align with two sep spaces.
                let author_str = truncate(raw_author, author_col);
                spans.push(Span::styled(
                    format!("{:>author_col$}  ", author_str, author_col = author_col),
                    t.style("article.author"),
                ));
            }

            spans.push(Span::styled(date_str, t.style("article.date")));
            ListItem::new(Line::from(spans))
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(article_cursor);

    let title_text = if open_feed.is_some() {
        format!(" {} ({} articles) ", feed_name, articles.len())
    } else if app.feeds.is_empty() {
        " (no feeds) ".to_string()
    } else {
        " (no feed open) ".to_string()
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(
            title_text,
            t.style("ui.text").add_modifier(Modifier::BOLD),
        ))
        .style(bg_style);

    let list = if items.is_empty() {
        let placeholder = if app.feeds.is_empty() {
            " (no articles — press r to refresh)".to_string()
        } else if open_feed.is_none() {
            format!(" (press {open_feed_label} to open this feed)")
        } else {
            format!(" (no articles — press {refresh_label} to refresh)")
        };
        List::new([ListItem::new(Span::styled(
            placeholder,
            t.style("article.read"),
        ))])
        .block(block)
    } else {
        List::new(items)
            .block(block)
            .highlight_style(t.style("article.selected"))
    };

    frame.render_stateful_widget(list, area, &mut list_state);

    // Compute total while the `articles` borrow is still live.
    let total = articles.len();

    // Store scroll offset for accurate scrollbar display next frame.
    let offset = list_state.offset();
    app.ui.article_list_offset = offset;

    let viewport_rows = area.height.saturating_sub(2) as usize;
    draw_scrollbar(
        frame,
        area,
        total,
        offset,
        viewport_rows,
        t.style("ui.text"),
    );
}

// ── Article view ──────────────────────────────────────────────────────────────

fn draw_article_view(frame: &mut Frame, app: &mut App, area: Rect) {
    let t = &app.theme;
    let bg_style = t.style("ui.background");

    let article = app.open_article();

    let title_text = article
        .map(|a| format!(" {} ", a.title))
        .unwrap_or_else(|| " thrssty ".into());

    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(
            title_text,
            t.style("ui.text").add_modifier(Modifier::BOLD),
        ))
        .style(bg_style)
        .padding(Padding::horizontal(1));

    let inner = block.inner(area);

    // Build content: article metadata header + body lines.
    // Divider width accounts for the 1-space padding on each side.
    let mut lines: Vec<Line<'static>> = Vec::new();

    if let Some(article) = article {
        let divider = Line::from(Span::styled(
            "─".repeat(inner.width as usize),
            t.style("ui.border"),
        ));

        // Header: author, categories, date, URL.
        if let Some(author) = &article.author {
            lines.push(Line::from(Span::styled(
                format!("Author: {}", author),
                t.style("article.author"),
            )));
        }
        if !article.categories.is_empty() {
            lines.push(Line::from(Span::styled(
                format!("Categories: {}", article.categories.join(", ")),
                t.style("article.category"),
            )));
        }
        if let Some(pub_date) = article.published {
            lines.push(Line::from(Span::styled(
                pub_date
                    .format("Published: %A, %d %B %Y %H:%M UTC")
                    .to_string(),
                t.style("article.date"),
            )));
        }
        if let Some(url) = &article.url {
            lines.push(Line::from(Span::styled(
                format!("URL: {}", url),
                t.style("article.link"),
            )));
        }
        // Separator below header.
        lines.push(divider.clone());

        // Find the first summary line that has actual visible text.
        let first_summary_idx = app
            .description_lines
            .iter()
            .position(|l| l.spans.iter().any(|s| !s.content.trim().is_empty()));
        // Check whether the article body has visible content.
        let has_body = app
            .article_lines
            .iter()
            .any(|l| l.spans.iter().any(|s| !s.content.trim().is_empty()));

        if let Some(idx) = first_summary_idx {
            lines.push(Line::raw(""));
            if has_body {
                // Body follows — show description, then divider before main body.
                lines.extend(app.description_lines[idx..].iter().cloned());
                lines.push(Line::raw(""));
                lines.push(divider);
            } else {
                // No body — the summary IS the article; render without prefix.
                lines.extend(app.description_lines[idx..].iter().cloned());
            }
        }

        if has_body {
            lines.push(Line::raw(""));
            lines.extend(app.article_lines.clone());
        }
    } else {
        let placeholder = if app.feeds.is_empty() {
            "Add feeds to ~/.config/thrssty/feeds.toml to get started.".to_string()
        } else if app.open_feed().is_none() {
            format!(
                "No feed open. Press {} to open the selected feed.",
                pretty_key(&app.config.keys.open_feed)
            )
        } else if app.open_articles().is_empty() {
            format!(
                "No articles in this feed — press {} to refresh.",
                pretty_key(&app.config.keys.refresh_feed)
            )
        } else {
            format!(
                "No article open. Press {} to open the selected article.",
                pretty_key(&app.config.keys.open_article)
            )
        };
        lines.push(Line::from(Span::styled(
            placeholder,
            t.style("article.read"),
        )));
    }

    let paragraph = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false })
        .scroll((app.ui.article_scroll, 0));

    // line_count() accounts for soft-wrapping; call before moving paragraph.
    let display_rows = paragraph.line_count(inner.width);
    frame.render_widget(paragraph, area);

    // Store display row count so scroll_down/scroll_up clamp correctly.
    app.ui.article_content_height = display_rows;

    // Scroll indicator: use display row count vs viewport height.
    let vh = app.ui.article_view_height as usize;
    let scroll = app.ui.article_scroll as usize;
    draw_scrollbar(frame, area, display_rows, scroll, vh, t.style("ui.text"));
}

// ── Input / status line ───────────────────────────────────────────────────────

/// Draw the interactive input / status line (second-to-last row).
///
/// In input modes this shows a prompt and the current input buffer with a
/// cursor character.  In idle mode it shows the operation status message.
fn draw_input_line(frame: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let bar_style = t.style("ui.statusline");
    let err_style = t.style("ui.statusline.error");
    let input_style = t.style("ui.statusline.info");

    let line = match &app.ui.input_mode {
        InputMode::AddFeedUrl => {
            let text = format!(" New feed URL: {}", app.ui.input.value());
            Line::from(Span::styled(text, input_style))
        }
        InputMode::ValidatingFeedUrl { url } => {
            let text = format!(" Loading '{url}'…");
            Line::from(Span::styled(text, input_style))
        }
        InputMode::AddFeedCategory { .. } => {
            let prompt = "Category (empty = uncategorized): ";
            let text = format!(" {}{}", prompt, app.ui.input.value());
            Line::from(Span::styled(text, input_style))
        }
        InputMode::DeleteConfirm { feed_name, .. } => {
            let text = format!(" Delete '{feed_name}'? [Enter: confirm • Esc: cancel]");
            Line::from(Span::styled(text, input_style))
        }
        InputMode::EditFeedName { .. } => {
            let text = format!(" Feed name: {}", app.ui.input.value());
            Line::from(Span::styled(text, input_style))
        }
        InputMode::Idle => {
            // Show operation status (fetch progress, errors, "Done.", …).
            let (text, style) = if let Some(fetching) = &app.ui.fetching {
                (format!(" ⟳ Fetching {}…", fetching), bar_style)
            } else if let Some(msg) = &app.ui.status_message {
                let s = if app.ui.status_is_error {
                    err_style
                } else {
                    bar_style
                };
                (format!(" {msg}"), s)
            } else {
                (String::new(), bar_style)
            };
            Line::from(Span::styled(text, style))
        }
    };

    frame.render_widget(Paragraph::new(line).style(bar_style), area);

    // Show the real terminal cursor at the input position when collecting input.
    let cursor_col = match &app.ui.input_mode {
        InputMode::AddFeedUrl => {
            let prompt_chars = " New feed URL: ".chars().count();
            Some(prompt_chars + app.ui.input.cursor())
        }
        InputMode::AddFeedCategory { .. } => {
            let prompt_chars = " Category (empty = uncategorized): ".chars().count();
            Some(prompt_chars + app.ui.input.cursor())
        }
        InputMode::EditFeedName { .. } => {
            let prompt_chars = " Feed name: ".chars().count();
            Some(prompt_chars + app.ui.input.cursor())
        }
        _ => None,
    };
    if let Some(col) = cursor_col {
        let x = (area.x + col as u16).min(area.x + area.width.saturating_sub(1));
        frame.set_cursor_position((x, area.y));
    }
}

// ── Key hints line ────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum KeyPart {
    Key(String),
    Sep(&'static str),
}

fn pretty_pair(left: &str, right: &str) -> Vec<KeyPart> {
    vec![
        KeyPart::Key(pretty_key(left).to_owned()),
        KeyPart::Sep("/"),
        KeyPart::Key(pretty_key(right).to_owned()),
    ]
}

fn pretty_refresh(keys: &crate::config::KeysConfig) -> Vec<KeyPart> {
    vec![
        KeyPart::Key(pretty_key(&keys.refresh_feed).to_owned()),
        KeyPart::Sep("("),
        KeyPart::Key(pretty_key(&keys.refresh_all).to_owned()),
        KeyPart::Sep(")"),
    ]
}

fn h_alias_available(keys: &crate::config::KeysConfig) -> bool {
    let bindings = [
        &keys.quit,
        &keys.refresh_feed,
        &keys.refresh_all,
        &keys.open_browser,
        &keys.feed_down,
        &keys.feed_up,
        &keys.open_feed,
        &keys.article_down,
        &keys.article_up,
        &keys.article_home,
        &keys.article_end,
        &keys.open_article,
        &keys.scroll_down,
        &keys.scroll_up,
        &keys.scroll_line_down,
        &keys.scroll_line_up,
        &keys.reload_config,
        &keys.add_feed,
        &keys.delete_feed,
        &keys.edit_feed,
    ];
    !bindings.iter().any(|binding| binding.as_str() == "h")
}

fn w_alias_available(keys: &crate::config::KeysConfig) -> bool {
    let bindings = [
        &keys.quit,
        &keys.refresh_feed,
        &keys.refresh_all,
        &keys.feed_down,
        &keys.feed_up,
        &keys.open_feed,
        &keys.article_down,
        &keys.article_up,
        &keys.article_home,
        &keys.article_end,
        &keys.open_article,
        &keys.scroll_down,
        &keys.scroll_up,
        &keys.scroll_line_down,
        &keys.scroll_line_up,
        &keys.reload_config,
        &keys.add_feed,
        &keys.delete_feed,
        &keys.edit_feed,
        &keys.help,
    ];
    !bindings.iter().any(|binding| binding.as_str() == "w")
}

fn parts_spans(parts: &[KeyPart], key_style: Style, sep_style: Style) -> Vec<Span<'static>> {
    parts
        .iter()
        .map(|part| match part {
            KeyPart::Key(text) => Span::styled(text.clone(), key_style),
            KeyPart::Sep(text) => Span::styled((*text).to_owned(), sep_style),
        })
        .collect()
}

/// Draw the permanent key-hints line (bottom row).
fn draw_hints_line(frame: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let bar_style = t.style("ui.statusline");
    let key_style = t.style("ui.statusline.key");
    let keys = &app.config.keys;

    let help_parts = if h_alias_available(keys) {
        vec![KeyPart::Key("h".to_string())]
    } else {
        vec![KeyPart::Key(pretty_key(&keys.help).to_owned())]
    };

    let mut sections: Vec<Vec<(Vec<KeyPart>, String)>> = Vec::new();
    sections.push(vec![
        (help_parts, "help".to_string()),
        (
            vec![KeyPart::Key(pretty_key(&keys.quit).to_owned())],
            "quit".into(),
        ),
        (pretty_refresh(keys), "refresh(all)".into()),
        (
            vec![KeyPart::Key(pretty_key(&keys.reload_config).to_owned())],
            "reload config".into(),
        ),
    ]);

    let mut feed_section = vec![(
        pretty_pair(&keys.feed_down, &keys.feed_up),
        "feeds".to_owned(),
    )];
    if !app.config.auto_open {
        feed_section.push((
            vec![KeyPart::Key(pretty_key(&keys.open_feed).to_owned())],
            "open".into(),
        ));
    }
    feed_section.extend([
        (
            vec![KeyPart::Key(pretty_key(&keys.add_feed).to_owned())],
            "add".into(),
        ),
        (
            vec![KeyPart::Key(pretty_key(&keys.delete_feed).to_owned())],
            "delete".into(),
        ),
        (
            vec![KeyPart::Key(pretty_key(&keys.edit_feed).to_owned())],
            "edit name".into(),
        ),
    ]);
    sections.push(feed_section);

    let mut article_section = vec![(
        pretty_pair(&keys.article_up, &keys.article_down),
        "articles".to_owned(),
    )];
    if !app.config.auto_open {
        article_section.push((
            vec![KeyPart::Key(pretty_key(&keys.open_article).to_owned())],
            "open".into(),
        ));
    }
    article_section.extend([
        (
            vec![KeyPart::Key(pretty_key(&keys.open_browser).to_owned())],
            "web".into(),
        ),
        (
            pretty_pair(&keys.scroll_line_up, &keys.scroll_line_down),
            "line up/down".into(),
        ),
        (
            pretty_pair(&keys.scroll_up, &keys.scroll_down),
            "page up/down".into(),
        ),
    ]);
    sections.push(article_section);

    let build_spans = |sections: &[Vec<(Vec<KeyPart>, String)>]| -> Vec<Span<'static>> {
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut first_section = true;
        for section in sections.iter().filter(|section| !section.is_empty()) {
            if !first_section {
                spans.push(Span::styled(" ● ".to_owned(), bar_style));
            }
            first_section = false;
            for (index, (parts, desc)) in section.iter().enumerate() {
                if index > 0 {
                    spans.push(Span::styled("  ".to_owned(), bar_style));
                }
                spans.extend(parts_spans(parts, key_style, bar_style));
                spans.push(Span::styled(": ".to_owned(), bar_style));
                spans.push(Span::styled(desc.clone(), bar_style));
            }
        }
        spans
    };
    let spans_width = |spans: &[Span<'static>]| -> usize {
        spans.iter().map(|span| span.content.chars().count()).sum()
    };

    let available_width = (area.width as usize).saturating_sub(2);
    let mut spans = build_spans(&sections);
    let mut item_count: usize = sections.iter().map(Vec::len).sum();
    while spans_width(&spans) > available_width && item_count > 1 {
        let Some(section) = sections
            .iter_mut()
            .rev()
            .find(|section| !section.is_empty())
        else {
            break;
        };
        section.pop();
        item_count -= 1;
        spans = build_spans(&sections);
    }
    let mut padded = vec![Span::styled(" ".to_owned(), bar_style)];
    padded.extend(spans);
    padded.push(Span::styled(" ".to_owned(), bar_style));

    frame.render_widget(Paragraph::new(Line::from(padded)).style(bar_style), area);
}

// ── Help popup ────────────────────────────────────────────────────────────────

type HelpRow = (Vec<KeyPart>, &'static str);
type HelpSection = (&'static str, Vec<HelpRow>);

fn help_content(app: &App) -> Vec<Line<'static>> {
    let keys = &app.config.keys;
    let mut heading_style = app.theme.style("ui.statusline.key");
    heading_style.bg = None;
    heading_style = heading_style.add_modifier(Modifier::BOLD);
    let mut key_style = app.theme.style("ui.statusline.key");
    key_style.bg = None;
    let body_style = app.theme.style("ui.text");

    let key = |value: &str| KeyPart::Key(pretty_key(value).to_owned());
    let help_parts = if pretty_key(&keys.help) == "h" {
        vec![KeyPart::Key("h".to_string())]
    } else if h_alias_available(keys) {
        vec![
            key(&keys.help),
            KeyPart::Sep("/"),
            KeyPart::Key("h".to_string()),
        ]
    } else {
        vec![key(&keys.help)]
    };
    let browser_parts = if w_alias_available(keys) && pretty_key(&keys.open_browser) != "w" {
        vec![
            key(&keys.open_browser),
            KeyPart::Sep("/"),
            KeyPart::Key("w".to_string()),
        ]
    } else if w_alias_available(keys) {
        vec![KeyPart::Key("w".to_string())]
    } else {
        vec![key(&keys.open_browser)]
    };
    let sections: Vec<HelpSection> = vec![
        (
            "General",
            vec![
                (vec![key(&keys.quit)], "quit"),
                (vec![key(&keys.refresh_feed)], "refresh feed"),
                (vec![key(&keys.refresh_all)], "refresh all"),
                (vec![key(&keys.reload_config)], "reload config"),
                (help_parts, "help"),
                (vec![KeyPart::Key("Esc".to_string())], "close help"),
            ],
        ),
        (
            "Feeds",
            vec![
                (pretty_pair(&keys.feed_down, &keys.feed_up), "select feed"),
                (vec![key(&keys.open_feed)], "open feed"),
                (vec![key(&keys.add_feed)], "add feed"),
                (vec![key(&keys.delete_feed)], "delete feed"),
                (vec![key(&keys.edit_feed)], "edit feed name"),
            ],
        ),
        (
            "Articles",
            vec![
                (
                    pretty_pair(&keys.article_up, &keys.article_down),
                    "select article",
                ),
                (
                    pretty_pair(&keys.article_home, &keys.article_end),
                    "first / last article",
                ),
                (vec![key(&keys.open_article)], "open article"),
                (browser_parts, "open in browser"),
                (
                    pretty_pair(&keys.scroll_line_up, &keys.scroll_line_down),
                    "scroll line",
                ),
                (
                    pretty_pair(&keys.scroll_up, &keys.scroll_down),
                    "scroll page",
                ),
            ],
        ),
    ];

    let parts_width = |parts: &[KeyPart]| -> usize {
        parts
            .iter()
            .map(|part| match part {
                KeyPart::Key(text) => text.chars().count(),
                KeyPart::Sep(text) => text.chars().count(),
            })
            .sum()
    };
    let key_width = sections
        .iter()
        .flat_map(|(_, rows)| rows.iter().map(|(parts, _)| parts_width(parts)))
        .max()
        .unwrap_or(0)
        + 2;

    let mut lines = Vec::new();
    for (section_index, (title, rows)) in sections.iter().enumerate() {
        if section_index > 0 {
            lines.push(Line::raw(""));
        }
        lines.push(Line::from(Span::styled(
            (*title).to_string(),
            heading_style,
        )));
        for (parts, description) in rows {
            let key_len = parts_width(parts);
            let mut spans = vec![Span::styled("  ".to_string(), body_style)];
            spans.extend(parts_spans(parts, key_style, body_style));
            let padding = " ".repeat(key_width.saturating_sub(key_len));
            spans.push(Span::styled(format!("{padding}{description}"), body_style));
            lines.push(Line::from(spans));
        }
    }
    lines
}

fn draw_help_popup(frame: &mut Frame, app: &mut App, area: Rect) {
    let bg_style = app.theme.style("ui.background");
    let text_style = app.theme.style("ui.text");
    let scroll_style = app.theme.style("ui.text");

    let help_lines = help_content(app);
    let content_width = help_lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.chars().count())
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    let max_popup_width = area.width.saturating_sub(4) as usize;
    if max_popup_width < 5 {
        return;
    }
    let popup_height = area.height.saturating_sub(4).min(25);
    if popup_height < 4 {
        return;
    }
    let footer_width = if help_lines.len() > popup_height.saturating_sub(3) as usize {
        "↑/↓ PgUp/PgDn: scroll".chars().count() + "Esc: close".chars().count() + 1
    } else {
        "Esc: close".chars().count()
    };
    let desired_inner_width = content_width.max(footer_width);
    let popup_width = (desired_inner_width + 4).min(max_popup_width).max(5) as u16;
    if popup_width < 5 {
        return;
    }
    let popup = area.centered(
        Constraint::Length(popup_width),
        Constraint::Length(popup_height),
    );
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .padding(Padding::horizontal(1))
        .title(Span::styled(
            " Help ",
            text_style.add_modifier(Modifier::BOLD),
        ))
        .style(bg_style);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let footer_height = 1u16;
    let content_height = inner.height.saturating_sub(footer_height);
    let content_area = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: content_height,
    };
    let footer_area = Rect {
        x: inner.x,
        y: inner.y + content_height,
        width: inner.width,
        height: footer_height,
    };

    let paragraph = Paragraph::new(help_lines)
        .wrap(Wrap { trim: false })
        .style(bg_style);
    let wrapped_lines = paragraph.line_count(content_area.width);
    let viewport = content_area.height as usize;
    let max_scroll = wrapped_lines.saturating_sub(viewport);
    if app.ui.help_scroll as usize > max_scroll {
        app.ui.help_scroll = max_scroll.min(u16::MAX as usize) as u16;
    }
    app.ui.help_content_height = wrapped_lines;
    app.ui.help_viewport_height = content_area.height;
    let scroll = app.ui.help_scroll;
    let paragraph = paragraph.scroll((scroll, 0));
    frame.render_widget(paragraph, content_area);

    let close_hint = "Esc: close";
    let footer_line = if wrapped_lines > viewport {
        let scroll_hint = "↑/↓ PgUp/PgDn: scroll";
        let width = content_area.width as usize;
        let gap = width.saturating_sub(scroll_hint.chars().count() + close_hint.chars().count());
        if gap > 0 {
            Line::from(vec![
                Span::styled(scroll_hint.to_string(), text_style),
                Span::styled(" ".repeat(gap), text_style),
                Span::styled(close_hint.to_string(), text_style),
            ])
        } else {
            Line::from(Span::styled(close_hint.to_string(), text_style)).right_aligned()
        }
    } else {
        Line::from(Span::styled(close_hint.to_string(), text_style)).right_aligned()
    };
    frame.render_widget(Paragraph::new(footer_line).style(bg_style), footer_area);

    draw_scrollbar(
        frame,
        popup,
        wrapped_lines,
        scroll as usize,
        viewport,
        scroll_style,
    );
}

// ── Utilities ─────────────────────────────────────────────────────────────────

/// Map a config key name to a compact display symbol where one exists.
fn pretty_key(key: &str) -> &str {
    match key {
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        "PageUp" => "PgUp",
        "PageDown" => "PgDn",
        "Home" => "Home",
        "End" => "End",
        "Enter" => "Enter",
        "Space" | " " => "Space",
        "Esc" => "Esc",
        "Tab" => "Tab",
        other => other,
    }
}

/// Render a ratatui `Scrollbar` on the right border of `area`.
///
/// The thumb travels from `position = 0` to `position = max_scroll`
/// (`content_len - viewport`). The track is hidden so the single border
/// character shows through; only the thumb and ▲/▼ arrows are drawn.
/// Arrows are placed one row inside the corners so they don't overwrite them.
fn draw_scrollbar(
    frame: &mut Frame,
    area: Rect,
    content_len: usize,
    position: usize,
    viewport: usize,
    style: Style,
) {
    let max_scroll = content_len.saturating_sub(viewport);
    if max_scroll == 0 || area.height < 4 {
        return;
    }

    // content_length = max_scroll + 1 so that position == max_scroll puts
    // the thumb exactly at the bottom of the track.
    let mut state = ScrollbarState::new(max_scroll + 1).position(position.min(max_scroll));

    // Inset the scrollbar area by one row top and bottom so the ▲/▼ arrows
    // appear just inside the panel corners rather than on them.
    let scrollbar_area = Rect {
        y: area.y + 1,
        height: area.height.saturating_sub(2),
        ..area
    };

    // track_symbol(None): don't draw track characters so the border line
    // shows through, avoiding a double-line appearance.
    let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(Some("▲"))
        .end_symbol(Some("▼"))
        .track_symbol(None)
        .thumb_symbol("░")
        .thumb_style(style);

    frame.render_stateful_widget(scrollbar, scrollbar_area, &mut state);
}

/// Truncate a string to at most `max_chars` characters, appending `…` if truncated.
fn truncate(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        // There were more characters — truncate and add ellipsis.
        let mut truncated: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        truncated.push('…');
        truncated
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::feed::{Article, Feed};
    use crate::feeds_config::{FeedConfig, SidebarItem, SidebarLayout};
    use crate::state::{Cache, FeedPosition, UiPosition};
    use crate::theme::Theme;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn test_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("ui_state.json");
        let cache_path = path.with_file_name("cache.json");
        let app = App::new(
            Config::default(),
            Theme::load_builtin_dark(),
            Cache::default(),
            vec![],
            SidebarLayout::default(),
            UiPosition::default(),
            crate::app::AppPaths {
                cache_path,
                ui_state_path: path,
            },
        );
        (dir, app)
    }

    fn test_article(id: &str) -> Article {
        Article {
            id: id.to_owned(),
            title: format!("Article {id}"),
            url: None,
            author: None,
            published: None,
            description: None,
            categories: vec![],
            content: format!("Body for {id}"),
        }
    }

    fn test_feed(url: &str, article_ids: &[&str]) -> Feed {
        Feed {
            url: url.to_owned(),
            name: url.to_owned(),
            articles: article_ids.iter().map(|id| test_article(id)).collect(),
            last_fetched: None,
        }
    }

    fn test_app_with_position(
        feeds: Vec<Feed>,
        position: UiPosition,
        auto_open: bool,
    ) -> (tempfile::TempDir, App) {
        test_app_with_layout(feeds, position, auto_open, false)
    }

    fn test_app_with_layout(
        feeds: Vec<Feed>,
        position: UiPosition,
        auto_open: bool,
        categorized: bool,
    ) -> (tempfile::TempDir, App) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("ui_state.json");
        let cache_path = path.with_file_name("cache.json");
        let cache = Cache {
            feeds: feeds.clone(),
            ..Default::default()
        };
        let mut items = Vec::new();
        if categorized {
            items.push(SidebarItem::Category {
                title: "Cat".to_string(),
                feed_indices: (0..feeds.len()).collect(),
            });
        }
        items.extend(feeds.iter().enumerate().map(|(i, _)| SidebarItem::Feed {
            feed_index: i,
            indented: categorized,
        }));
        let sidebar = SidebarLayout {
            items,
            has_categories: categorized,
            feed_order: (0..feeds.len()).collect(),
        };
        let feed_configs = feeds
            .iter()
            .map(|feed| FeedConfig {
                url: feed.url.clone(),
                name: Some(feed.name.clone()),
            })
            .collect();
        let app = App::new(
            Config {
                auto_open,
                ..Config::default()
            },
            Theme::load_builtin_dark(),
            cache,
            feed_configs,
            sidebar,
            position,
            crate::app::AppPaths {
                cache_path,
                ui_state_path: path,
            },
        );
        (dir, app)
    }

    fn render_text(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    fn render_rows(app: &mut App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .chunks(width as usize)
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect()
    }

    fn lines_text(lines: &[Line<'static>]) -> String {
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn pretty_key_formats_space_and_enter_exactly() {
        assert_eq!(pretty_key("Enter"), "Enter");
        assert_eq!(pretty_key("Space"), "Space");
        assert_eq!(pretty_key(" "), "Space");
        assert_eq!(pretty_key("Right"), "→");
        assert_eq!(pretty_key("PageDown"), "PgDn");
    }

    #[test]
    fn help_content_uses_configured_keys_and_sections() {
        let (_dir, mut app) = test_app();
        app.config.keys.open_feed = "F".to_string();
        app.config.keys.open_article = "A".to_string();
        app.config.keys.open_browser = "B".to_string();
        app.config.keys.help = "F1".to_string();

        let text = lines_text(&help_content(&app));
        assert!(text.contains("General"));
        assert!(text.contains("Feeds"));
        assert!(text.contains("Articles"));
        assert!(text.contains("F1/h"));
        assert!(!text.contains("F1 / h"));
        assert!(text.contains("Home/End"));
        assert!(!text.contains("Home / End"));
        assert!(text.contains("open feed"));
        assert!(text.contains("open article"));
        assert!(text.contains("open in browser"));
        assert!(text.contains("select feed"));
        assert!(text.contains("select article"));
        for line in text.lines() {
            if line.ends_with("open feed") {
                assert!(line.trim_start().starts_with('F'), "line was: {line:?}");
            }
            if line.ends_with("open article") {
                assert!(line.trim_start().starts_with('A'), "line was: {line:?}");
            }
            if line.ends_with("open in browser") {
                assert!(line.trim_start().starts_with('B'), "line was: {line:?}");
            }
        }
    }

    #[test]
    fn help_content_slash_separator_uses_body_style() {
        let (_dir, app) = test_app();
        let lines = help_content(&app);
        let help_line = lines
            .iter()
            .find(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
                    .contains("?/h")
            })
            .expect("help row should contain ?/h");
        let slash = help_line
            .spans
            .iter()
            .find(|span| span.content == "/")
            .expect("help row should have a separate slash span");
        assert_eq!(slash.style, app.theme.style("ui.text"));
    }

    #[test]
    fn help_popup_renders_centered_box_with_content() {
        let (_dir, mut app) = test_app();
        app.ui.help_open = true;
        let rows = render_rows(&mut app, 80, 30);
        let content = rows.join("\n");
        assert!(content.contains("Help"));
        assert!(content.contains("open feed"));
        assert!(content.contains("open article"));
        assert!(content.contains("open in browser"));
        assert!(content.contains("o/w"));
        assert!(content.contains("Esc: close"));
        assert!(!content.contains("Esc close"));
        let general_row = rows
            .iter()
            .find(|row| row.contains("General"))
            .expect("help content should include General");
        assert!(
            general_row.contains("│ General"),
            "popup inner padding missing: {general_row:?}"
        );
        let key_row = rows
            .iter()
            .find(|row| row.contains("select feed"))
            .expect("help content should include feed select row");
        assert!(
            key_row.contains("│   j/k"),
            "key lines should be indented two columns: {key_row:?}"
        );
        let footer_row = rows
            .iter()
            .find(|row| row.contains("Esc: close"))
            .expect("footer should include Esc: close");
        assert!(
            footer_row.contains("Esc: close │"),
            "footer should be right aligned with padding: {footer_row:?}"
        );
        assert!(
            footer_row.find("Esc: close").unwrap() > 40,
            "footer should sit near the bottom-right corner: {footer_row:?}"
        );
        let longest_row = rows
            .iter()
            .find(|row| row.contains("first / last article"))
            .expect("longest help row should render");
        assert!(
            longest_row.contains("first / last article │"),
            "help popup should be content-width with one-column right padding: {longest_row:?}"
        );
    }

    #[test]
    fn help_content_formats_named_configured_keys() {
        let (_dir, mut app) = test_app();
        app.config.keys.quit = "PageUp".to_string();
        app.config.keys.refresh_feed = "Down".to_string();
        app.config.keys.add_feed = " ".to_string();
        app.config.keys.open_browser = " ".to_string();

        let text = lines_text(&help_content(&app));
        assert!(text.contains("PgUp"));
        assert!(text.contains("↓"));
        assert!(text.contains("Space"));
        assert!(!text.contains("PageUp"));
    }

    #[test]
    fn hints_line_formats_keys_and_omits_open_entries_in_legacy_mode() {
        let (_dir, mut app) = test_app();
        app.config.keys.open_browser = " ".to_string();
        app.config.keys.feed_down = "Down".to_string();
        app.config.keys.feed_up = "Up".to_string();

        let rows = render_rows(&mut app, 240, 8);
        let hints = rows.last().unwrap();
        assert!(hints.starts_with(" h: help"), "hints were: {hints:?}");
        assert!(
            hints.ends_with(' '),
            "hints should have right padding: {hints:?}"
        );
        assert!(hints.contains("Space: web"));
        assert!(hints.contains("↓/↑: feeds"));
        assert!(hints.contains("Space: open"));
        assert!(hints.contains("Enter: open"));
        assert!(hints.contains("page up/down"));

        app.config.auto_open = true;
        let rows = render_rows(&mut app, 240, 8);
        let hints = rows.last().unwrap();
        assert!(hints.contains("Space: web"));
        assert!(!hints.contains("Space: open"));
        assert!(!hints.contains("Enter: open"));
    }

    #[test]
    fn hints_line_drops_items_dynamically_on_narrow_terminals() {
        let (_dir, mut app) = test_app();

        let wide_rows = render_rows(&mut app, 200, 8);
        let wide = wide_rows.last().unwrap();
        assert!(wide.starts_with(" h: help"));
        assert!(wide.contains("page up/down"));

        let narrow_rows = render_rows(&mut app, 48, 8);
        let narrow = narrow_rows.last().unwrap();
        assert!(narrow.starts_with(" h: help"), "hints were: {narrow:?}");
        assert!(!narrow.contains("page up/down"));
        assert!(!narrow.contains("line up/down"));

        let very_narrow_rows = render_rows(&mut app, 24, 8);
        let very_narrow = very_narrow_rows.last().unwrap();
        assert!(
            very_narrow.starts_with(" h: help"),
            "hints were: {very_narrow:?}"
        );
        assert!(!very_narrow.contains("web"));
    }

    #[test]
    fn hints_and_help_respect_shadowed_aliases_and_literal_separator_keys() {
        let (_dir, mut app) = test_app();
        app.config.keys.feed_down = "h".to_string();
        app.config.keys.add_feed = "w".to_string();
        app.config.keys.help = "/".to_string();

        let rows = render_rows(&mut app, 240, 8);
        let hints = rows.last().unwrap();
        assert!(hints.starts_with(" /: help"), "hints were: {hints:?}");
        assert!(!hints.contains("h: help"));

        let lines = help_content(&app);
        let text = lines_text(&lines);
        assert!(text.contains("select feed"));
        assert!(text.contains("open in browser"));
        assert!(!text.contains("//h"));

        let help_line = lines
            .iter()
            .find(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
                    .contains("help")
            })
            .unwrap();
        let slash_span = help_line
            .spans
            .iter()
            .find(|span| span.content == "/")
            .unwrap();
        assert_eq!(slash_span.style.fg, app.theme.style("ui.statusline.key").fg);
    }

    #[test]
    fn help_footer_scroll_hint_keeps_width_with_short_bindings() {
        let (_dir, mut app) = test_app();
        app.config.keys.open_feed = "l".to_string();
        app.config.keys.open_article = "l".to_string();
        app.config.keys.article_home = "g".to_string();
        app.config.keys.article_end = "G".to_string();
        app.config.keys.scroll_up = "u".to_string();
        app.config.keys.scroll_down = "d".to_string();
        app.config.keys.scroll_line_up = "k".to_string();
        app.config.keys.scroll_line_down = "j".to_string();
        app.ui.help_open = true;

        let text = render_text(&mut app, 120, 16);
        assert!(text.contains("PgUp/PgDn: scroll"));
        assert!(text.contains("Esc: close"));
    }

    #[test]
    fn help_popup_skips_rendering_before_too_narrow_border_geometry() {
        let (_dir, mut app) = test_app();
        app.ui.help_open = true;
        let text = render_text(&mut app, 8, 12);
        assert!(!text.contains("Help"));
    }

    #[test]
    fn help_popup_clamps_scroll_and_survives_small_terminals() {
        let (_dir, mut app) = test_app();
        app.ui.help_open = true;
        app.ui.help_scroll = 999;

        let _ = render_text(&mut app, 80, 12);
        assert!(app.ui.help_scroll < 999);

        let small = render_text(&mut app, 80, 9);
        assert!(small.contains("Help"));

        // Below the minimum popup geometry the overlay is skipped safely.
        let tiny = render_text(&mut app, 20, 5);
        assert!(!tiny.is_empty());
    }

    #[test]
    fn help_popup_fits_on_tall_terminal_and_overflows_on_short_terminal() {
        let (_dir, mut app) = test_app();
        app.ui.help_open = true;

        let tall = render_text(&mut app, 100, 30);
        assert_eq!(
            app.ui.help_content_height,
            app.ui.help_viewport_height as usize
        );
        assert!(tall.contains("Esc: close"));
        assert!(!tall.contains("PgUp/PgDn: scroll"));

        let short = render_text(&mut app, 100, 16);
        assert!(app.ui.help_content_height > app.ui.help_viewport_height as usize);
        assert!(short.contains("PgUp/PgDn: scroll"));
        assert!(short.contains("Esc: close"));
    }

    #[test]
    fn placeholders_render_for_no_open_feed_no_article_and_empty_feed() {
        let no_open = UiPosition {
            feed_cursor: Some("f1".to_string()),
            open_feed: None,
            feeds: std::collections::HashMap::new(),
        };
        let (_dir, mut app) =
            test_app_with_position(vec![test_feed("f1", &["a1"])], no_open, false);
        let text = render_text(&mut app, 100, 24);
        assert!(text.contains("(no feed open)"));
        assert!(text.contains("press Space to open this feed"));
        assert!(text.contains("No feed open. Press Space"));

        let open_no_article = UiPosition {
            feed_cursor: Some("f1".to_string()),
            open_feed: Some("f1".to_string()),
            feeds: std::collections::HashMap::new(),
        };
        let (_dir2, mut app) =
            test_app_with_position(vec![test_feed("f1", &["a1"])], open_no_article, false);
        let text = render_text(&mut app, 100, 24);
        assert!(text.contains("No article open. Press Enter"));

        let open_empty_feed = UiPosition {
            feed_cursor: Some("f1".to_string()),
            open_feed: Some("f1".to_string()),
            feeds: std::collections::HashMap::new(),
        };
        let (_dir, mut app) =
            test_app_with_position(vec![test_feed("f1", &[])], open_empty_feed, false);
        let text = render_text(&mut app, 100, 24);
        assert!(text.contains("No articles in this feed"));
    }

    #[test]
    fn open_markers_render_for_feed_and_article() {
        let mut positions = std::collections::HashMap::new();
        positions.insert(
            "f1".to_string(),
            FeedPosition {
                article_cursor: Some("a1".to_string()),
                open_article: Some("a1".to_string()),
            },
        );
        let position = UiPosition {
            feed_cursor: Some("f1".to_string()),
            open_feed: Some("f1".to_string()),
            feeds: positions,
        };
        let (_dir, mut app) =
            test_app_with_position(vec![test_feed("f1", &["a1"])], position, false);
        let rows = render_rows(&mut app, 100, 30);
        let feed_row = rows
            .iter()
            .map(|row| row.chars().take(20).collect::<String>())
            .find(|row| row.contains("f1"))
            .expect("feed row should render");
        assert!(
            feed_row.contains("▸ ● f1"),
            "open arrow should sit left of the unread dot: {feed_row:?}"
        );
        assert!(!feed_row.contains("● ▸"));
        let text = rows.join("\n");
        assert!(text.matches('▸').count() >= 2, "text was: {text}");
        assert!(text.contains("Article a1"));

        let (_dir2, mut categorized) = test_app_with_layout(
            vec![test_feed("f1", &["a1"])],
            UiPosition {
                feed_cursor: Some("f1".to_string()),
                open_feed: Some("f1".to_string()),
                feeds: std::collections::HashMap::new(),
            },
            false,
            true,
        );
        let rows = render_rows(&mut categorized, 100, 30);
        let categorized_row = rows
            .iter()
            .map(|row| row.chars().take(22).collect::<String>())
            .find(|row| row.contains("f1"))
            .expect("categorized feed row should render");
        assert!(
            categorized_row.contains("  ▸ ● f1"),
            "categorized open arrow should follow the feed indent: {categorized_row:?}"
        );
    }

    #[test]
    fn cursor_uses_selected_color_and_open_article_uses_read_color() {
        let mut positions = std::collections::HashMap::new();
        positions.insert(
            "f1".to_string(),
            FeedPosition {
                article_cursor: Some("a1".to_string()),
                open_article: None,
            },
        );
        let position = UiPosition {
            feed_cursor: Some("f1".to_string()),
            open_feed: Some("f1".to_string()),
            feeds: positions,
        };
        let (_dir, mut app) =
            test_app_with_position(vec![test_feed("f1", &["a1", "a2"])], position, false);
        assert!(app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));

        let article_title_fg = |app: &mut App, title: &str| -> ratatui::style::Color {
            let rows = render_rows(app, 100, 30);
            let row_index = rows
                .iter()
                .position(|row| row.chars().skip(20).collect::<String>().contains(title))
                .expect("article row should render");
            let tail: String = rows[row_index].chars().skip(20).collect();
            let byte_offset = tail.find(title).unwrap();
            let col = 20 + tail[..byte_offset].chars().count();

            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|frame| draw(frame, app)).unwrap();
            terminal
                .backend()
                .buffer()
                .cell((col as u16, row_index as u16))
                .unwrap()
                .fg
        };

        // While the cursor remains on the freshly opened article, the cursor
        // highlight must control the title colour so the row stays readable.
        assert_eq!(
            Some(article_title_fg(&mut app, "Article a1")),
            app.theme.style("article.selected").fg
        );

        // Once the cursor moves away, the still-open article uses read styling
        // rather than its pre-open unread/open styling.
        assert!(app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE)));
        assert_eq!(
            Some(article_title_fg(&mut app, "Article a1")),
            app.theme.style("article.read").fg
        );
        assert_ne!(
            Some(article_title_fg(&mut app, "Article a1")),
            app.theme.style("article.unread").fg
        );
    }

    #[test]
    fn article_open_arrow_matches_line_color() {
        let mut positions = std::collections::HashMap::new();
        positions.insert(
            "f1".to_string(),
            FeedPosition {
                article_cursor: Some("a1".to_string()),
                open_article: Some("a1".to_string()),
            },
        );
        let position = UiPosition {
            feed_cursor: Some("f1".to_string()),
            open_feed: Some("f1".to_string()),
            feeds: positions,
        };
        let (_dir, mut app) =
            test_app_with_position(vec![test_feed("f1", &["a1"])], position, false);
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let arrow = (20..100).find_map(|x| {
            (0..30).find_map(|y| {
                let cell = buffer.cell((x, y))?;
                (cell.symbol() == "▸").then_some((x, y, cell))
            })
        });
        let (ax, ay, arrow_cell) = arrow.expect("article open arrow should render");
        let title_cell = (ax + 1..100)
            .find_map(|x| {
                let cell = buffer.cell((x, ay))?;
                (cell.symbol() == "A").then_some(cell)
            })
            .expect("article title should render");
        assert_eq!(arrow_cell.fg, title_cell.fg);
        assert_eq!(arrow_cell.bg, title_cell.bg);
        assert_eq!(arrow_cell.modifier, title_cell.modifier);
    }
}
