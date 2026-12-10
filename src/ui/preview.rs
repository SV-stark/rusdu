use crate::tree::NodeId;
use crate::ui::{AppState, get_node_path};
use ratatui::prelude::*;
use ratatui::widgets::*;

pub(super) fn draw_sidebar_preview(
    f: &mut Frame,
    state: &AppState,
    node_id: NodeId,
    area: Rect,
    theme: &crate::ui::theme::Theme,
) {
    let node = state.arena.get(node_id);
    let full_path = get_node_path(&state.arena, node_id);

    let mut text = Vec::new();
    text.push(Line::from(vec![
        Span::styled("Name: ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(node.name.to_string()),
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
        Span::styled("Size: ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(crate::format::format_size(node.asize, state.si)),
    ]));
    text.push(Line::from(vec![
        Span::styled("Disk: ", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(crate::format::format_size(node.dsize, state.si)),
    ]));

    if node.is_dir() {
        let stats = node.get_stats();
        text.push(Line::from(vec![
            Span::styled("Items: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(stats.item_count.to_string()),
        ]));
        text.push(Line::from(vec![
            Span::styled("Files: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(stats.file_count.to_string()),
        ]));
        text.push(Line::from(vec![
            Span::styled("Dirs:  ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(stats.dir_count.to_string()),
        ]));
    }

    if let Some(ref ext) = node.extended {
        text.push(Line::from(vec![
            Span::styled("Owner: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(format!("{} / {}", ext.uid, ext.gid)),
        ]));
        text.push(Line::from(vec![
            Span::styled("Perms: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(format!("{:o}", ext.mode)),
        ]));
    }

    // Created & Last Modified Timestamps
    if let Ok(meta) = full_path.symlink_metadata() {
        let created_str = meta
            .created()
            .ok()
            .map(format_system_time)
            .unwrap_or_else(|| "N/A".to_string());
        text.push(Line::from(vec![
            Span::styled("Created: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(created_str),
        ]));

        let modified_str = meta
            .modified()
            .ok()
            .map(format_system_time)
            .unwrap_or_else(|| {
                node.extended
                    .as_ref()
                    .and_then(|ext| {
                        time::OffsetDateTime::from_unix_timestamp(ext.mtime)
                            .ok()
                            .map(|odt| {
                                let format = time::macros::format_description!(
                                    "[year]-[month]-[day] [hour]:[minute]:[second]"
                                );
                                odt.format(&format)
                                    .unwrap_or_else(|_| "Unknown".to_string())
                            })
                    })
                    .unwrap_or_else(|| "Unknown".to_string())
            });
        text.push(Line::from(vec![
            Span::styled("Updated: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(modified_str),
        ]));
    } else if let Some(ref ext) = node.extended {
        text.push(Line::from(vec![
            Span::styled("Updated: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(
                if let Ok(odt) = time::OffsetDateTime::from_unix_timestamp(ext.mtime) {
                    let format = time::macros::format_description!(
                        "[year]-[month]-[day] [hour]:[minute]:[second]"
                    );
                    odt.format(&format)
                        .unwrap_or_else(|_| "Unknown".to_string())
                } else {
                    "Unknown".to_string()
                },
            ),
        ]));
    }

    // Add visual line separator
    text.push(Line::from("-".repeat(area.width as usize)));

    // File contents preview
    if !node.is_dir() {
        text.push(Line::from(Span::styled(
            "--- File Preview ---",
            Style::default().fg(Color::Yellow),
        )));
        let preview = read_file_preview(&full_path);
        for line in preview.lines() {
            text.push(Line::from(line.to_string()));
        }
    }

    let block = Block::default()
        .title(" Preview ")
        .borders(Borders::ALL)
        .border_style(theme.border)
        .bg(theme.dialog_bg);

    let paragraph = Paragraph::new(text).block(block);
    f.render_widget(Clear, area);
    f.render_widget(paragraph, area);
}

fn format_system_time(st: std::time::SystemTime) -> String {
    if let Ok(d) = st.duration_since(std::time::UNIX_EPOCH) {
        if let Ok(odt) = time::OffsetDateTime::from_unix_timestamp(d.as_secs() as i64) {
            let format =
                time::macros::format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
            return odt
                .format(&format)
                .unwrap_or_else(|_| "Unknown".to_string());
        }
    }
    "Unknown".to_string()
}

fn read_file_preview(path: &std::path::Path) -> String {
    use std::fs::File;
    use std::io::Read;
    if let Ok(file) = File::open(path) {
        let mut buf = Vec::with_capacity(16 * 1024);
        if file.take(16 * 1024).read_to_end(&mut buf).is_ok() && !buf.is_empty() {
            if buf.contains(&0) {
                return "[Binary file]".to_string();
            }
            let text = String::from_utf8_lossy(&buf);
            let mut lines = Vec::new();
            for line in text.lines().take(15) {
                if line.chars().count() > 40 {
                    let truncated: String = line.chars().take(40).collect();
                    lines.push(format!("{}...", truncated));
                } else {
                    lines.push(line.to_string());
                }
            }
            if !lines.is_empty() {
                return lines.join("\n");
            }
        }
        return "[Empty file]".to_string();
    }
    "[Error reading file]".to_string()
}
