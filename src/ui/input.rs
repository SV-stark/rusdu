use super::{
    AppState, Dialog, GraphMode, HelpPage, SharedColumnMode, actions, browser, drives,
    get_node_path,
};
use anyhow::Result;
use crossterm::event::{self, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

pub(super) fn handle_mouse_event(mouse: MouseEvent, state: &mut AppState) -> Result<()> {
    if state.active_dialog != Dialog::None {
        return Ok(());
    }

    match mouse.kind {
        MouseEventKind::ScrollUp => {
            if state.selected_idx > 0 {
                state.selected_idx -= 1;
            }
        }
        MouseEventKind::ScrollDown => {
            let len = state.visible_children.len();
            if len > 0 && state.selected_idx < len - 1 {
                state.selected_idx += 1;
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // Bound the click to the file list. `mouse.row` is a screen
            // coordinate, so without this a click on the header/footer -- or
            // anywhere inside the preview pane -- was translated into a row
            // index and moved the selection.
            let (list_rows, list_cols) = browser::list_body_dimensions(state);
            let row = mouse.row as usize;
            if row == 0 || row > list_rows || usize::from(mouse.column) >= list_cols {
                return Ok(());
            }
            let clicked_idx = state.scroll_offset + (row - 1);
            if clicked_idx < state.visible_children.len() {
                if state.selected_idx == clicked_idx {
                    let selected_id = state.visible_children[state.selected_idx];
                    if state.arena.get(selected_id).is_dir() {
                        state.history.push((state.current_dir, state.selected_idx));
                        state.current_dir = selected_id;
                        state.selected_idx = 0;
                        state.scroll_offset = 0;
                        state.update_visible_children();
                        // Keyboard navigation re-arms the watcher here; without
                        // it, mouse navigation left the watcher pointed at the
                        // parent directory and refresh/change detection broke.
                        state.setup_watcher();
                    }
                } else {
                    state.selected_idx = clicked_idx;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn handle_dialog_keys(code: KeyCode, state: &mut AppState) -> Result<bool> {
    match &state.active_dialog {
        Dialog::Help(page) => match code {
            KeyCode::Char('q') | KeyCode::Esc | KeyCode::Char('?') => {
                state.active_dialog = Dialog::None;
            }
            KeyCode::Char('1') => {
                state.active_dialog = Dialog::Help(HelpPage::Keys);
            }
            KeyCode::Char('2') => {
                state.active_dialog = Dialog::Help(HelpPage::Format);
            }
            KeyCode::Char('3') => {
                state.active_dialog = Dialog::Help(HelpPage::About);
            }
            KeyCode::Left | KeyCode::Char('h') => {
                let prev_page = match page {
                    HelpPage::Keys => HelpPage::About,
                    HelpPage::Format => HelpPage::Keys,
                    HelpPage::About => HelpPage::Format,
                };
                state.active_dialog = Dialog::Help(prev_page);
            }
            KeyCode::Right | KeyCode::Char('l') => {
                let next_page = match page {
                    HelpPage::Keys => HelpPage::Format,
                    HelpPage::Format => HelpPage::About,
                    HelpPage::About => HelpPage::Keys,
                };
                state.active_dialog = Dialog::Help(next_page);
            }
            _ => {}
        },
        Dialog::Info(_) => match code {
            KeyCode::Char('q') | KeyCode::Esc | KeyCode::Char('i') | KeyCode::Enter => {
                state.active_dialog = Dialog::None;
            }
            _ => {}
        },
        Dialog::ConfirmDelete(node_id) => {
            let node_id = *node_id;
            match code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    let item_path = get_node_path(&state.arena, node_id);
                    let read_only = !state.allow_delete();
                    if let Err(e) = crate::delete::delete_item(
                        &item_path,
                        state.args.delete_command.as_deref(),
                        read_only,
                    ) {
                        log::error!("Delete failed: {}", e);
                    } else {
                        // Delete successfully from memory
                        state.arena.delete_node(node_id);
                        // Recalculate sizes
                        crate::tree::stats::recalculate_stats(&mut state.arena);
                        state.update_visible_children();
                        // Reset cursor if out of bounds
                        let items = &state.visible_children;
                        if state.selected_idx >= items.len() && !items.is_empty() {
                            state.selected_idx = items.len() - 1;
                        }
                    }
                    state.active_dialog = Dialog::None;
                }
                KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q') => {
                    state.active_dialog = Dialog::None;
                }
                _ => {}
            }
        }
        Dialog::ConfirmQuit => {
            match code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    // Signal the render loop to exit. Previously this returned
                    // `Ok(false)`, which the caller read as "key not handled",
                    // so `--confirm-quit` could never be confirmed and `q` was a
                    // dead key for the rest of the session.
                    state.quit_requested = true;
                    state.active_dialog = Dialog::None;
                }
                KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q') => {
                    state.active_dialog = Dialog::None;
                }
                _ => {}
            }
        }
        Dialog::FilterInput(query) => {
            let mut q = query.clone();
            match code {
                KeyCode::Esc => {
                    state.filter_query = None;
                    state.active_dialog = Dialog::None;
                    state.update_visible_children();
                }
                KeyCode::Enter => {
                    if q.trim().is_empty() {
                        state.filter_query = None;
                    } else {
                        state.filter_query = Some(q);
                    }
                    state.active_dialog = Dialog::None;
                    state.selected_idx = 0;
                    state.scroll_offset = 0;
                    state.update_visible_children();
                }
                KeyCode::Backspace => {
                    q.pop();
                    state.active_dialog = Dialog::FilterInput(q);
                }
                KeyCode::Char(c) => {
                    q.push(c);
                    state.active_dialog = Dialog::FilterInput(q);
                }
                _ => {}
            }
        }
        Dialog::FuzzySearch {
            query,
            results,
            selected_idx,
        } => {
            let mut q = query.clone();
            let res = results.clone();
            let mut sel = *selected_idx;
            match code {
                KeyCode::Esc => {
                    state.active_dialog = Dialog::None;
                }
                KeyCode::Enter => {
                    if sel < res.len() {
                        let target_id = res[sel].0;
                        state.active_dialog = Dialog::None;
                        super::fuzzy::jump_to_node(state, target_id);
                    } else {
                        state.active_dialog = Dialog::None;
                    }
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if sel > 0 {
                        sel -= 1;
                        state.active_dialog = Dialog::FuzzySearch {
                            query: q,
                            results: res,
                            selected_idx: sel,
                        };
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !res.is_empty() && sel < res.len() - 1 {
                        sel += 1;
                        state.active_dialog = Dialog::FuzzySearch {
                            query: q,
                            results: res,
                            selected_idx: sel,
                        };
                    }
                }
                KeyCode::Backspace => {
                    q.pop();
                    let updated_results = super::fuzzy::update_fuzzy_results(&state.arena, &q);
                    state.active_dialog = Dialog::FuzzySearch {
                        query: q,
                        results: updated_results,
                        selected_idx: 0,
                    };
                }
                KeyCode::Char(c) => {
                    q.push(c);
                    let updated_results = super::fuzzy::update_fuzzy_results(&state.arena, &q);
                    state.active_dialog = Dialog::FuzzySearch {
                        query: q,
                        results: updated_results,
                        selected_idx: 0,
                    };
                }
                _ => {}
            }
        }
        Dialog::DriveSelector {
            drives,
            selected_idx,
        } => {
            let mut sel = *selected_idx;
            match code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    state.active_dialog = Dialog::None;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if sel > 0 {
                        sel -= 1;
                        state.active_dialog = Dialog::DriveSelector {
                            drives: drives.clone(),
                            selected_idx: sel,
                        };
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !drives.is_empty() && sel < drives.len() - 1 {
                        sel += 1;
                        state.active_dialog = Dialog::DriveSelector {
                            drives: drives.clone(),
                            selected_idx: sel,
                        };
                    }
                }
                KeyCode::Enter if sel < drives.len() => {
                    let path = drives[sel].mount_point.clone();
                    state.active_dialog = Dialog::None;
                    state.history.clear();
                    state.selected_idx = 0;
                    state.scroll_offset = 0;

                    let opts = crate::scan::ScanOptions::from_args(&state.args);
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = crate::scan::scan_directory(
                            &path,
                            opts,
                            crate::scan::ProgressMode::Silent,
                        )
                        .map_err(|e| e.to_string());
                        let _ = tx.send(res);
                    });
                    state.current_dir = state.arena.root;
                    state.refreshing_rx = Some(rx);
                }
                _ => {}
            }
        }
        Dialog::ExtensionAnalytics {
            stats,
            selected_idx,
            scroll_offset,
        } => {
            let mut sel = *selected_idx;
            let mut scroll = *scroll_offset;
            match code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => {
                    state.active_dialog = Dialog::None;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if sel > 0 {
                        sel -= 1;
                        if sel < scroll {
                            scroll = sel;
                        }
                        state.active_dialog = Dialog::ExtensionAnalytics {
                            stats: stats.clone(),
                            selected_idx: sel,
                            scroll_offset: scroll,
                        };
                    }
                }
                KeyCode::Down | KeyCode::Char('j')
                    if !stats.is_empty() && sel < stats.len() - 1 =>
                {
                    sel += 1;
                    if sel >= scroll + 10 {
                        scroll = sel - 10 + 1;
                    }
                    state.active_dialog = Dialog::ExtensionAnalytics {
                        stats: stats.clone(),
                        selected_idx: sel,
                        scroll_offset: scroll,
                    };
                }
                _ => {}
            }
        }
        Dialog::None => {}
    }
    Ok(true)
}

pub(super) fn handle_browser_keys(key: event::KeyEvent, state: &mut AppState) -> Result<bool> {
    // Check Ctrl+F or 'f' for global fuzzy search
    let is_ctrl_f = key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('f');
    let is_f = key.code == KeyCode::Char('f');
    if is_ctrl_f || is_f {
        state.active_dialog = Dialog::FuzzySearch {
            query: String::new(),
            results: Vec::new(),
            selected_idx: 0,
        };
        return Ok(false);
    }

    match key.code {
        // Navigation keys
        KeyCode::Char('q') => {
            if state.confirm_quit() {
                state.active_dialog = Dialog::ConfirmQuit;
            } else {
                return Ok(true); // Signal exit loop
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            if state.selected_idx > 0 {
                state.selected_idx -= 1;
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            let len = state.visible_children.len();
            if len > 0 && state.selected_idx < len - 1 {
                state.selected_idx += 1;
            }
        }
        KeyCode::PageUp => {
            if state.selected_idx > 10 {
                state.selected_idx -= 10;
            } else {
                state.selected_idx = 0;
            }
        }
        KeyCode::PageDown => {
            let len = state.visible_children.len();
            if len > 0 {
                if state.selected_idx + 10 < len {
                    state.selected_idx += 10;
                } else {
                    state.selected_idx = len - 1;
                }
            }
        }
        KeyCode::Home => {
            state.selected_idx = 0;
        }
        KeyCode::End => {
            let len = state.visible_children.len();
            if len > 0 {
                state.selected_idx = len - 1;
            }
        }
        KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter => {
            if !state.visible_children.is_empty() {
                let selected_id = state.visible_children[state.selected_idx];
                if state.arena.get(selected_id).is_dir() {
                    state.history.push((state.current_dir, state.selected_idx));
                    state.current_dir = selected_id;
                    state.selected_idx = 0;
                    state.scroll_offset = 0;
                    state.update_visible_children();
                    state.setup_watcher();
                }
            }
        }
        KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => {
            if let Some((parent_id, prev_idx)) = state.history.pop() {
                state.current_dir = parent_id;
                state.selected_idx = prev_idx;
                state.scroll_offset = 0;
                state.update_visible_children();
                state.setup_watcher();
            }
        }

        // Live filter
        KeyCode::Char('/') => {
            state.active_dialog = Dialog::FilterInput(String::new());
        }

        // Preview panel toggling
        KeyCode::Tab | KeyCode::Char('p') => {
            state.show_preview = !state.show_preview;
        }

        // Disk/Drive Selector
        KeyCode::Char('V') => {
            let drives = drives::get_system_drives();
            state.active_dialog = Dialog::DriveSelector {
                drives,
                selected_idx: 0,
            };
        }

        // Extension analytics
        KeyCode::Char('E') => {
            let stats =
                super::analytics::calculate_extension_stats(&state.arena, state.current_dir);
            state.active_dialog = Dialog::ExtensionAnalytics {
                stats,
                selected_idx: 0,
                scroll_offset: 0,
            };
        }

        // Sorting toggles
        KeyCode::Char('n') => {
            toggle_sort(state, "name");
            state.update_visible_children();
        }
        KeyCode::Char('s') => {
            toggle_sort(state, "disk-usage");
            state.update_visible_children();
        }
        KeyCode::Char('C') => {
            toggle_sort(state, "itemcount");
            state.update_visible_children();
        }
        KeyCode::Char('M') => {
            if state.args.extended {
                toggle_sort(state, "mtime");
                state.update_visible_children();
            }
        }
        KeyCode::Char('t') => {
            state.group_dirs_first = !state.group_dirs_first;
            state.update_visible_children();
        }

        // UI Toggles
        KeyCode::Char('a') => {
            state.apparent_size = !state.apparent_size;
            state.update_visible_children();
        }
        KeyCode::Char('g') => {
            state.graph_mode = match state.graph_mode {
                GraphMode::Both => GraphMode::Percent,
                GraphMode::Percent => GraphMode::Graph,
                GraphMode::Graph => GraphMode::None,
                GraphMode::None => GraphMode::Both,
            };
        }
        KeyCode::Char('u') => {
            state.shared_column_mode = match state.shared_column_mode {
                SharedColumnMode::Off => SharedColumnMode::Shared,
                SharedColumnMode::Shared => SharedColumnMode::Unique,
                SharedColumnMode::Unique => SharedColumnMode::Off,
            };
        }
        KeyCode::Char('c') => {
            state.show_itemcount = !state.show_itemcount;
        }
        KeyCode::Char('m') => {
            if state.args.extended {
                state.show_mtime = !state.show_mtime;
            }
        }
        KeyCode::Char('e') => {
            state.show_hidden = !state.show_hidden;
            state.update_visible_children();
        }

        // Dialogs & Actions
        KeyCode::Char('?') | KeyCode::F(1) => {
            state.active_dialog = Dialog::Help(HelpPage::Keys);
        }
        KeyCode::Char('i') => {
            if !state.visible_children.is_empty() {
                state.active_dialog = Dialog::Info(state.visible_children[state.selected_idx]);
            }
        }
        KeyCode::Char('d') => {
            if state.allow_delete() && !state.visible_children.is_empty() {
                let selected_id = state.visible_children[state.selected_idx];
                if !state.args.no_confirm_delete {
                    state.active_dialog = Dialog::ConfirmDelete(selected_id);
                } else {
                    let item_path = get_node_path(&state.arena, selected_id);
                    match crate::delete::delete_item(
                        &item_path,
                        state.args.delete_command.as_deref(),
                        false,
                    ) {
                        Ok(()) => {
                            state.arena.delete_node(selected_id);
                            crate::tree::stats::recalculate_stats(&mut state.arena);
                            state.update_visible_children();
                        }
                        Err(e) => {
                            log::error!("Failed to delete {}: {}", item_path.display(), e);
                        }
                    }
                }
            }
        }
        KeyCode::Char('b') => {
            if state.allow_shell() {
                let current_path = get_node_path(&state.arena, state.current_dir);
                let _ = crate::shell::spawn_shell(&current_path, false);
            }
        }
        KeyCode::Char('r') => {
            if state.allow_refresh() && state.refreshing_rx.is_none() {
                let current_path = get_node_path(&state.arena, state.current_dir);
                let opts = crate::scan::ScanOptions::from_args(&state.args);
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let res = crate::scan::scan_directory(
                        &current_path,
                        opts,
                        crate::scan::ProgressMode::Silent,
                    )
                    .map_err(|e| e.to_string());
                    let _ = tx.send(res);
                });
                state.refreshing_rx = Some(rx);
            }
        }
        KeyCode::Char(c) => {
            if let Some(cmd) = state.custom_actions.get(&c).cloned() {
                if !state.visible_children.is_empty() {
                    let selected_id = state.visible_children[state.selected_idx];
                    let selected_path = get_node_path(&state.arena, selected_id);
                    let _ = actions::execute_custom_action(&cmd, &selected_path);
                    state.update_visible_children();
                    state.setup_watcher();
                }
            }
        }
        _ => {}
    }
    Ok(false)
}

fn toggle_sort(state: &mut AppState, col: &str) {
    if state.args.sort.starts_with(col) {
        if state.args.sort.ends_with("-desc") {
            state.args.sort = format!("{}-asc", col);
        } else {
            state.args.sort = format!("{}-desc", col);
        }
    } else {
        state.args.sort = format!("{}-desc", col);
    }
}
