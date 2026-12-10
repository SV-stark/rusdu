use crate::tree::EntryFlags;
use crate::ui::theme::resolve_theme;
use crate::ui::{AppState, Dialog, GraphMode, SharedColumnMode, get_node_path};
use ratatui::prelude::*;
use ratatui::widgets::*;

/// Screen dimensions of the scrollable file list, excluding the header row.
/// Row 0 of the list body is the first visible child, matching the offsets used
/// by `draw`. Mouse hit-testing uses this so clicks outside the list (footer,
/// preview pane) don't move the cursor.
pub fn list_body_dimensions(state: &AppState) -> (usize, usize) {
    let width = state.terminal_cols;
    let height = state.terminal_rows;
    let body = usize::from(height.saturating_sub(2));
    let cols = if state.show_preview {
        usize::from(width).saturating_mul(60) / 100
    } else {
        usize::from(width)
    };
    (body, cols)
}

pub fn draw(f: &mut Frame, state: &mut AppState) {
    let theme = resolve_theme(&state.args.color, state.args.theme_config.as_ref());

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Header
            Constraint::Min(3),    // Browser body
            Constraint::Length(1), // Footer
        ])
        .split(f.area());

    // 1. Draw Header
    let current_path = get_node_path(&state.arena, state.current_dir);
    let mut header_text = format!(
        " rusdu {} ~ {}",
        env!("CARGO_PKG_VERSION"),
        current_path.to_string_lossy()
    );
    if let Some(ref q) = state.filter_query {
        header_text.push_str(&format!(" [Filter: {}]", q));
    }
    if state.fs_modified {
        header_text.push_str(" [Disk Changed - Press 'r' to refresh]");
    }
    header_text.push_str(" [Use arrows to navigate, ? for help]");

    f.render_widget(Paragraph::new(header_text).style(theme.header), chunks[0]);

    // 2. Split Browser Body horizontally if preview is enabled
    let (list_area, preview_area) = if state.show_preview {
        let split = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(chunks[1]);
        (split[0], Some(split[1]))
    } else {
        (chunks[1], None)
    };

    // Draw Browser Body (File List)
    let visible_children = &state.visible_children;
    let mut list_items = Vec::new();

    // Find the largest size to scale the graph column
    let max_size = visible_children
        .iter()
        .map(|&id| {
            let child = state.arena.get(id);
            let stats = child.get_stats();
            if child.is_dir() {
                if state.apparent_size {
                    stats.total_asize
                } else {
                    stats.total_dsize
                }
            } else {
                if state.apparent_size {
                    child.asize
                } else {
                    child.dsize
                }
            }
        })
        .max()
        .unwrap_or(0);

    // Get parent cumulative size to compute percentage
    let parent_cumulative_size = {
        let parent = state.arena.get(state.current_dir);
        let stats = parent.get_stats();
        if state.apparent_size {
            stats.total_asize
        } else {
            stats.total_dsize
        }
    }
    .max(1);

    let height = list_area.height as usize;
    if height > 0 {
        if state.selected_idx < state.scroll_offset {
            state.scroll_offset = state.selected_idx;
        } else if state.selected_idx >= state.scroll_offset + height {
            state.scroll_offset = state.selected_idx - height + 1;
        }
    }

    if visible_children.len() <= height {
        state.scroll_offset = 0;
    } else {
        state.scroll_offset = state.scroll_offset.min(visible_children.len() - height);
    }

    let end_idx = (state.scroll_offset + height).min(visible_children.len());

    for (i, &child_id) in visible_children[state.scroll_offset..end_idx]
        .iter()
        .enumerate()
    {
        let idx = state.scroll_offset + i;
        let child = state.arena.get(child_id);

        // Build prefix flag
        let flag = if child.flags.contains(EntryFlags::READ_ERROR) {
            "!"
        } else if child.flags.contains(EntryFlags::SUB_ERROR) {
            "."
        } else if child.flags.contains(EntryFlags::KERNFS) {
            "^"
        } else if child.flags.contains(EntryFlags::OTHER_FS) {
            ">"
        } else if child.flags.contains(EntryFlags::EXCLUDED) {
            "<"
        } else if child.flags.contains(EntryFlags::NOT_REG) {
            "@"
        } else if child.flags.contains(EntryFlags::HARD_LINK_DUPLICATE) {
            "H"
        } else if child.flags.contains(EntryFlags::EMPTY_DIR) {
            "e"
        } else {
            " "
        };

        // Format apparent/disk size
        let stats = child.get_stats();
        let size_val = if child.is_dir() {
            if state.apparent_size {
                stats.total_asize
            } else {
                stats.total_dsize
            }
        } else {
            if state.apparent_size {
                child.asize
            } else {
                child.dsize
            }
        };
        let size_str = crate::format::format_size(size_val, state.si);

        // Optional Column: Shared / Unique column
        let mut shared_str = String::new();
        if state.shared_column_mode != SharedColumnMode::Off {
            let shared_val = if state.shared_column_mode == SharedColumnMode::Shared {
                stats.shared_size
            } else {
                (stats.total_dsize - stats.shared_size).max(0)
            };
            let formatted = crate::format::format_size(shared_val, state.si);
            shared_str = format!(" {:>9}", formatted);
        }

        // Optional Column: Item count
        let mut itemcount_str = String::new();
        if state.show_itemcount {
            let items = if child.is_dir() { stats.item_count } else { 1 };
            itemcount_str = format!(" {:>5}", items);
        }

        // Optional Column: mtime
        let mut mtime_str = String::new();
        if state.show_mtime {
            // For directories show the newest mtime in the subtree (what ncdu
            // displays, and what the `mtime` sort key uses); the node's own
            // mtime is almost always stale.
            let mtime_val = if child.is_dir() {
                stats.latest_mtime
            } else {
                child.extended.as_ref().map(|e| e.mtime).unwrap_or(0)
            };
            if mtime_val > 0 {
                let formatted =
                    if let Ok(odt) = time::OffsetDateTime::from_unix_timestamp(mtime_val) {
                        let format = time::macros::format_description!(
                            "[year]-[month]-[day] [hour]:[minute]:[second]"
                        );
                        odt.format(&format)
                            .unwrap_or_else(|_| "Unknown".to_string())
                    } else {
                        "Unknown".to_string()
                    };
                mtime_str = format!(" {}", formatted);
            } else {
                mtime_str = " ".repeat(20);
            }
        }

        // Percentage & Graph calculations
        // `parent_cumulative_size` skips EXCLUDED children, but excluded entries are
        // listed once `show_hidden` is on, so the ratio could exceed 100%.
        let pct = ((size_val as f64 / parent_cumulative_size as f64) * 100.0).clamp(0.0, 999.9);
        let pct_str = format!(" {:>5.1}%", pct);

        let mut graph_str = String::new();
        if state.graph_mode == GraphMode::Both || state.graph_mode == GraphMode::Graph {
            let max_graph_width = 10;
            let bar_len = if max_size > 0 {
                ((size_val as f64 / max_size as f64) * max_graph_width as f64).round() as usize
            } else {
                0
            };

            let char_style = match state.args.graph_style.as_str() {
                "half-block" => "▌",
                "eighth-block" => "█", // Simple representation
                _ => "#",
            };

            graph_str = format!(" [{:<10}]", char_style.repeat(bar_len));
        }

        // Format name
        let name_suffix = if child.is_dir() { "/" } else { "" };
        let display_name = if state.show_icons {
            let icon = if child.is_dir() {
                " "
            } else if child.flags.contains(EntryFlags::READ_ERROR) {
                " "
            } else if child.flags.contains(EntryFlags::NOT_REG) {
                "󱘖 "
            } else {
                " "
            };
            format!("{}{}{}", icon, child.name, name_suffix)
        } else {
            format!("{}{}", child.name, name_suffix)
        };

        // Combine fields
        let is_selected = idx == state.selected_idx;
        let row_style = if is_selected {
            theme.selected
        } else if child.is_dir() {
            theme.dir
        } else {
            theme.file
        };

        let pct_str =
            if state.graph_mode == GraphMode::Both || state.graph_mode == GraphMode::Percent {
                pct_str
            } else {
                String::new()
            };

        let list_item = if is_selected {
            let line = format!(
                "{:2}{:>10}{}{}{}{}{} {}",
                flag,
                size_str,
                shared_str,
                itemcount_str,
                mtime_str,
                pct_str,
                graph_str,
                display_name
            );
            ListItem::new(line).style(row_style)
        } else {
            let flag_style = if theme.flag != Style::default() {
                theme.flag
            } else {
                row_style
            };
            let size_style = theme.size_style(size_val, row_style);
            let pct_style = if theme.percent != Style::default() {
                theme.percent
            } else {
                row_style
            };
            let graph_style = if theme.graph != Style::default() {
                theme.graph
            } else {
                row_style
            };

            let mut spans = vec![
                Span::styled(format!("{:2}", flag), flag_style),
                Span::styled(format!("{:>10}", size_str), size_style),
            ];
            if !shared_str.is_empty() {
                spans.push(Span::styled(shared_str, row_style));
            }
            if !itemcount_str.is_empty() {
                spans.push(Span::styled(itemcount_str, row_style));
            }
            if !mtime_str.is_empty() {
                spans.push(Span::styled(mtime_str, row_style));
            }
            if !pct_str.is_empty() {
                spans.push(Span::styled(pct_str, pct_style));
            }
            if !graph_str.is_empty() {
                spans.push(Span::styled(graph_str, graph_style));
            }
            spans.push(Span::styled(format!(" {}", display_name), row_style));
            ListItem::new(Line::from(spans))
        };

        list_items.push(list_item);
    }

    let list = List::new(list_items).block(Block::default().borders(Borders::NONE));
    f.render_widget(list, list_area);

    // Render Preview Pane if enabled
    if let Some(area) = preview_area {
        if !visible_children.is_empty() && state.selected_idx < visible_children.len() {
            let selected_id = visible_children[state.selected_idx];
            super::preview::draw_sidebar_preview(f, state, selected_id, area, &theme);
        } else {
            let block = Block::default()
                .title(" Preview ")
                .borders(Borders::ALL)
                .border_style(theme.border)
                .bg(theme.dialog_bg);
            f.render_widget(block, area);
        }
    }

    // 3. Draw Footer
    let current_dir_node = state.arena.get(state.current_dir);
    let current_stats = current_dir_node.get_stats();
    let total_disk = crate::format::format_size(current_stats.total_dsize, state.si);
    let total_app = crate::format::format_size(current_stats.total_asize, state.si);
    let total_items = current_stats.item_count;

    let footer_text = format!(
        " Total disk usage: {}   Apparent size: {}   Items: {}",
        total_disk, total_app, total_items
    );
    f.render_widget(Paragraph::new(footer_text).style(theme.footer), chunks[2]);

    // 4. Draw Dialog Overlays
    if state.refreshing_rx.is_some() {
        super::dialogs::draw_refreshing_dialog(f, &theme);
    } else {
        match &state.active_dialog {
            Dialog::Help(page) => super::dialogs::draw_help_dialog(f, *page, &theme),
            Dialog::Info(node_id) => super::dialogs::draw_info_dialog(f, state, *node_id, &theme),
            Dialog::ConfirmDelete(node_id) => {
                super::dialogs::draw_confirm_delete(f, state, *node_id, &theme)
            }
            Dialog::ConfirmQuit => super::dialogs::draw_confirm_quit(f, &theme),
            Dialog::FilterInput(query) => super::dialogs::draw_live_filter(f, query, &theme),
            Dialog::FuzzySearch {
                query,
                results,
                selected_idx,
            } => super::dialogs::draw_fuzzy_search(f, query, results, *selected_idx, &theme),
            Dialog::DriveSelector {
                drives,
                selected_idx,
            } => super::dialogs::draw_drive_selector(f, state, drives, *selected_idx, &theme),
            Dialog::ExtensionAnalytics {
                stats,
                selected_idx,
                scroll_offset,
            } => super::dialogs::draw_extension_analytics(
                f,
                state,
                stats,
                *selected_idx,
                *scroll_offset,
                &theme,
            ),
            Dialog::None => {}
        }
    }
}
