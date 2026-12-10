use crate::tree::NodeId;
use crate::ui::{AppState, DriveInfo, HelpPage, get_node_path};
use ratatui::prelude::*;
use ratatui::widgets::*;

pub(super) fn draw_help_dialog(f: &mut Frame, page: HelpPage, theme: &crate::ui::theme::Theme) {
    let size = f.area();
    let area = centered_rect(75, 90, size);

    let mut text = Vec::new();
    match page {
        HelpPage::Keys => {
            text.push(Line::from(vec![
                Span::styled("Keys  ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw("   Format     About\n\n"),
            ]));
            text.push(Line::from("  k, Up          Move cursor up"));
            text.push(Line::from("  j, Down        Move cursor down"));
            text.push(Line::from("  l, Enter, →    Open selected directory"));
            text.push(Line::from("  h, Backsp, ←   Go to parent directory"));
            text.push(Line::from("  PageUp, PageDn Scroll up/down 10 items"));
            text.push(Line::from("  Home, End      Jump to first/last item"));
            text.push(Line::from("  n              Sort by name (desc/asc)"));
            text.push(Line::from("  s              Sort by size (desc/asc)"));
            text.push(Line::from("  C              Sort by item count (desc/asc)"));
            text.push(Line::from(
                "  M              Sort by mtime (desc/asc, req. -e)",
            ));
            text.push(Line::from(
                "  t              Toggle group directories first",
            ));
            text.push(Line::from(
                "  a              Toggle apparent ↔ disk usage size",
            ));
            text.push(Line::from(
                "  g              Cycle graph: both → pct → graph → off",
            ));
            text.push(Line::from(
                "  u              Cycle shared column: off → shared → unique",
            ));
            text.push(Line::from(
                "  c              Toggle item count column visibility",
            ));
            text.push(Line::from(
                "  m              Toggle mtime column visibility (req. -e)",
            ));
            text.push(Line::from(
                "  e              Toggle hidden/excluded files visibility",
            ));
            text.push(Line::from("  d              Delete selected item"));
            text.push(Line::from(
                "  b              Spawn shell in current directory",
            ));
            text.push(Line::from(
                "  r              Refresh/rescan current directory",
            ));
            text.push(Line::from(
                "  i              Show detailed info about selected item",
            ));
            text.push(Line::from("  /              Open live filter query input"));
            text.push(Line::from("  f, Ctrl+F      Open global fuzzy search"));
            text.push(Line::from(
                "  Tab, p         Toggle sidebar file preview panel",
            ));
            text.push(Line::from("  V              Open disk/drive selector"));
            text.push(Line::from("  E              Show file extension analytics"));
            text.push(Line::from(
                "  y, o, v        Custom actions (Copy path, Open folder, Open editor)",
            ));
            text.push(Line::from("  ?, F1          Open help screen"));
            text.push(Line::from("  q              Quit (or close dialog)"));
        }
        HelpPage::Format => {
            text.push(Line::from(vec![
                Span::raw("  Keys     "),
                Span::styled("Format", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw("    About\n\n"),
            ]));
            text.push(Line::from("  !  Error occurred reading directory"));
            text.push(Line::from("  .  Error occurred reading subdirectory"));
            text.push(Line::from("  <  Excluded from statistics"));
            text.push(Line::from("  >  On another filesystem"));
            text.push(Line::from("  ^  Linux kernel pseudo-filesystem"));
            text.push(Line::from("  @  Not a regular file (symlink, socket...)"));
            text.push(Line::from("  H  Hard link (already counted)"));
            text.push(Line::from("  e  Empty directory"));
        }
        HelpPage::About => {
            text.push(Line::from(vec![
                Span::raw("  Keys     Format     "),
                Span::styled("About", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw("\n\n"),
            ]));
            text.push(Line::from("  rusdu — Rust rewrite of ncdu"));
            text.push(Line::from(format!(
                "  Version: {}",
                env!("CARGO_PKG_VERSION")
            )));
            text.push(Line::from(
                "  Compatible with ncdu export format & keybindings",
            ));
            text.push(Line::from("  Powered by ratatui and crossterm."));
        }
    }

    let block = Block::default()
        .title(" Help / About ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(Clear, area);
    f.render_widget(paragraph, area);
}

pub(super) fn draw_info_dialog(
    f: &mut Frame,
    state: &AppState,
    node_id: NodeId,
    theme: &crate::ui::theme::Theme,
) {
    let size = f.area();
    let area = centered_rect(70, 50, size);

    let node = state.arena.get(node_id);
    let full_path = get_node_path(&state.arena, node_id);

    let mut text = Vec::new();
    text.push(Line::from(vec![
        Span::styled("Name: ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(node.name.to_string()),
    ]));
    text.push(Line::from(vec![
        Span::styled("Path: ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(full_path.to_string_lossy().into_owned()),
    ]));
    text.push(Line::from(vec![
        Span::styled("Type: ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(if node.is_dir() {
            "Directory"
        } else {
            "Regular File"
        }),
    ]));
    text.push(Line::from(vec![
        Span::styled(
            "Apparent size: ",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw(crate::format::format_size(node.asize, state.si)),
    ]));
    text.push(Line::from(vec![
        Span::styled(
            "Disk usage:    ",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw(crate::format::format_size(node.dsize, state.si)),
    ]));

    if node.is_dir() {
        text.push(Line::from(vec![
            Span::styled(
                "Sub-items:     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(node.get_stats().item_count.to_string()),
        ]));
    }

    if let Some(ref ext) = node.extended {
        text.push(Line::from(vec![
            Span::styled(
                "Last modified: ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(
                if let Ok(odt) = time::OffsetDateTime::from_unix_timestamp(ext.mtime) {
                    odt.format(&time::format_description::well_known::Rfc3339)
                        .unwrap_or_else(|_| "Unknown".to_string())
                } else {
                    "Unknown".to_string()
                },
            ),
        ]));
        text.push(Line::from(vec![
            Span::styled(
                "UID / GID:     ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("{} / {}", ext.uid, ext.gid)),
        ]));
        text.push(Line::from(vec![
            Span::styled(
                "Permissions:   ",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("{:o}", ext.mode)),
        ]));
    }

    let block = Block::default()
        .title(" Item Info ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(Clear, area);
    f.render_widget(paragraph, area);
}

pub(super) fn draw_confirm_delete(
    f: &mut Frame,
    state: &AppState,
    node_id: NodeId,
    theme: &crate::ui::theme::Theme,
) {
    let size = f.area();
    let area = centered_rect(50, 20, size);

    let node = state.arena.get(node_id);
    let text = vec![
        Line::from("Are you sure you want to delete:"),
        Line::from(vec![Span::styled(
            &*node.name,
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )]),
        Line::from("\n(Press 'y' to confirm, 'n' to cancel)"),
    ];

    let block = Block::default()
        .title(" Confirm Delete ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(Clear, area);
    f.render_widget(paragraph, area);
}

pub(super) fn draw_confirm_quit(f: &mut Frame, theme: &crate::ui::theme::Theme) {
    let size = f.area();
    let area = centered_rect(40, 20, size);

    let text = vec![
        Line::from("Really quit rusdu?"),
        Line::from("\n(Press 'y' to confirm, 'n' to cancel)"),
    ];

    let block = Block::default()
        .title(" Confirm Quit ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(Clear, area);
    f.render_widget(paragraph, area);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

pub(super) fn draw_refreshing_dialog(f: &mut Frame, theme: &crate::ui::theme::Theme) {
    let size = f.area();
    let area = centered_rect(40, 15, size);

    let text = vec![
        Line::from(""),
        Line::from("  Refreshing directory..."),
        Line::from("  Please wait."),
    ];

    let block = Block::default()
        .title(" Refreshing ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(Clear, area);
    f.render_widget(paragraph, area);
}

pub(super) fn draw_fuzzy_search(
    f: &mut Frame,
    query: &str,
    results: &[(NodeId, String)],
    selected_idx: usize,
    theme: &crate::ui::theme::Theme,
) {
    let size = f.area();
    let area = centered_rect(80, 80, size);

    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Input query block
            Constraint::Min(3),    // Results list
        ])
        .split(area);

    let input_block = Block::default()
        .title(" Fuzzy Search Query ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let input_paragraph = Paragraph::new(format!("> {}", query)).block(input_block);
    f.render_widget(Clear, popup_layout[0]);
    f.render_widget(input_paragraph, popup_layout[0]);

    let results_block = Block::default()
        .title(" Matching Items (Max 50) ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let height = (popup_layout[1].height as usize).saturating_sub(2).max(1);
    let scroll_offset = if selected_idx >= height {
        selected_idx - height + 1
    } else {
        0
    };
    let end_idx = (scroll_offset + height).min(results.len());

    let mut list_items = Vec::new();
    for (i, res) in results[scroll_offset..end_idx].iter().enumerate() {
        let actual_idx = scroll_offset + i;
        let style = if actual_idx == selected_idx {
            theme.selected
        } else {
            theme.file
        };
        list_items.push(ListItem::new(res.1.clone()).style(style));
    }

    let list = List::new(list_items).block(results_block);
    f.render_widget(Clear, popup_layout[1]);
    f.render_widget(list, popup_layout[1]);
}

pub(super) fn draw_live_filter(f: &mut Frame, query: &str, theme: &crate::ui::theme::Theme) {
    let size = f.area();
    let area = centered_rect(50, 20, size);

    let text = vec![
        Line::from("Type filter query (case-insensitive substring):"),
        Line::from(Span::styled(
            format!("  / {}", query),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from("(Press Enter to apply, Esc to clear & cancel)"),
    ];

    let block = Block::default()
        .title(" Live Filter ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(Clear, area);
    f.render_widget(paragraph, area);
}

pub(super) fn draw_drive_selector(
    f: &mut Frame,
    state: &AppState,
    drives: &[DriveInfo],
    selected_idx: usize,
    theme: &crate::ui::theme::Theme,
) {
    let size = f.area();
    let area = centered_rect(65, 55, size);

    let height = (area.height as usize).saturating_sub(2).max(1);
    let scroll_offset = if selected_idx >= height {
        selected_idx - height + 1
    } else {
        0
    };
    let end_idx = (scroll_offset + height).min(drives.len());

    let mut list_items = Vec::new();
    for (i, drive) in drives[scroll_offset..end_idx].iter().enumerate() {
        let actual_idx = scroll_offset + i;
        let line = format!(
            "  {:<15} [{}] (Free: {} / Total: {})",
            drive.name,
            drive.mount_point.display(),
            crate::format::format_size(drive.available_space as i64, state.si),
            crate::format::format_size(drive.total_space as i64, state.si)
        );
        let style = if actual_idx == selected_idx {
            theme.selected
        } else {
            theme.dir
        };
        list_items.push(ListItem::new(line).style(style));
    }

    let block = Block::default()
        .title(" Select Disk/Drive to Scan ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let list = List::new(list_items).block(block);
    f.render_widget(Clear, area);
    f.render_widget(list, area);
}

pub(super) fn draw_extension_analytics(
    f: &mut Frame,
    state: &AppState,
    stats: &[(String, u64)],
    selected_idx: usize,
    scroll_offset: usize,
    theme: &crate::ui::theme::Theme,
) {
    let size = f.area();
    let area = centered_rect(70, 60, size);

    let mut list_items = Vec::new();
    let total_ext_size: u64 = stats.iter().map(|s| s.1).sum();

    let height = (area.height as usize).saturating_sub(4); // subtract borders (2) + title (1) + padding (1)
    let height = height.max(1);
    let end_idx = (scroll_offset + height).min(stats.len());

    for (i, (ext, size_val)) in stats[scroll_offset..end_idx].iter().enumerate() {
        let idx = scroll_offset + i;
        let pct = if total_ext_size > 0 {
            (*size_val as f64 / total_ext_size as f64) * 100.0
        } else {
            0.0
        };
        let line = format!(
            "  {:<18} {:>12} ({:>5.1}%)",
            ext,
            crate::format::format_size(*size_val as i64, state.si),
            pct
        );
        let style = if idx == selected_idx {
            theme.selected
        } else {
            theme.file
        };
        list_items.push(ListItem::new(line).style(style));
    }

    let block = Block::default()
        .title(" Extension Space Distribution ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let list = List::new(list_items).block(block);
    f.render_widget(Clear, area);
    f.render_widget(list, area);
}
