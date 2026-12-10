pub mod actions;
mod analytics;
pub mod browser;
mod dialogs;
pub mod drives;
mod fuzzy;
mod input;
mod preview;
pub mod state;
pub mod theme;

pub use state::{AppState, Dialog, DriveInfo, GraphMode, HelpPage, SharedColumnMode};

use crate::cli::Args;
use crate::tree::{NodeId, TreeArena};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

/// Restores the terminal on drop so raw mode, the alternate screen, the mouse
/// capture and the cursor are released on *every* exit path -- including the
/// `?` early returns from `draw`/`poll`/`read` below and any panic in a
/// handler. Without this, an error left the user's shell in raw mode with a
/// hidden cursor.
struct TerminalRestore;

impl TerminalRestore {
    fn enter() -> Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        crossterm::execute!(
            std::io::stdout(),
            crossterm::terminal::EnterAlternateScreen,
            crossterm::cursor::Hide,
            crossterm::event::EnableMouseCapture
        )?;
        Ok(Self)
    }
}

impl Drop for TerminalRestore {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::terminal::LeaveAlternateScreen,
            crossterm::cursor::Show,
            crossterm::event::DisableMouseCapture
        );
    }
}

pub fn run_tui(arena: TreeArena, args: Args) -> Result<()> {
    // Set up raw mode and alternate screen; the guard restores them on drop.
    let _restore = TerminalRestore::enter()?;

    let stdout = std::io::stdout();
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut state = AppState {
        current_dir: arena.root,
        arena,
        selected_idx: 0,
        scroll_offset: 0,
        history: Vec::new(),
        apparent_size: args.apparent_size,
        si: args.si,
        // `--show-X` and `--hide-X` are opposites; honour both rather than
        // only the `hide_` half, which made every `--show-*` flag a no-op.
        show_itemcount: args.show_itemcount || !args.hide_itemcount,
        show_mtime: args.show_mtime || !args.hide_mtime,
        show_hidden: args.show_hidden || !args.hide_hidden,
        group_dirs_first: args.group_directories_first,
        graph_mode: match (
            args.show_graph || !args.hide_graph,
            args.show_percent || !args.hide_percent,
        ) {
            (true, true) => GraphMode::Both,
            (true, false) => GraphMode::Graph,
            (false, true) => GraphMode::Percent,
            (false, false) => GraphMode::None,
        },
        shared_column_mode: match args.shared_column.as_str() {
            "off" => SharedColumnMode::Off,
            "unique" => SharedColumnMode::Unique,
            _ => SharedColumnMode::Shared,
        },
        active_dialog: Dialog::None,
        show_icons: args.icons,
        quit_requested: false,
        refreshing_rx: None,
        args,
        visible_children: Vec::new(),
        custom_actions: actions::load_custom_actions(),
        filter_query: None,
        show_preview: false,
        fs_modified: false,
        watcher: None,
        watcher_rx: None,
        terminal_rows: 24,
        terminal_cols: 80,
    };
    state.update_visible_children();
    state.setup_watcher();

    // Render loop
    loop {
        // Only respond to `q`/Ctrl+C once the terminal is actually in raw mode.
        // Reading stdin in canonical mode would consume a line of piped input
        // and can return `Err` on a non-tty stdin (e.g. `rusdu -o - < dir`),
        // so bail out early rather than touching the event queue.
        let interactive_terminal = std::io::IsTerminal::is_terminal(&std::io::stdin());

        // Check filesystem watcher channel
        if let Some(ref rx) = state.watcher_rx {
            while let Ok(Ok(event)) = rx.try_recv() {
                if event.kind.is_modify() || event.kind.is_create() || event.kind.is_remove() {
                    state.fs_modified = true;
                }
            }
        }

        // Check background refresh channel
        if let Some(ref rx) = state.refreshing_rx {
            match rx.try_recv() {
                Ok(res) => {
                    match res {
                        Ok(new_arena) => {
                            if state.current_dir == state.arena.root {
                                state.arena = new_arena;
                                state.selected_idx = 0;
                                state.scroll_offset = 0;
                            } else {
                                state.arena.replace_subtree(state.current_dir, &new_arena);
                                crate::tree::stats::recalculate_stats(&mut state.arena);
                                state.selected_idx = 0;
                                state.scroll_offset = 0;
                            }
                        }
                        Err(e) => {
                            log::error!("Directory refresh failed: {}", e);
                        }
                    }
                    state.refreshing_rx = None;
                    state.update_visible_children();
                    state.setup_watcher();
                }
                // The refresh worker died (panic, or an early `?` return) without
                // ever sending a result. Leaving `refreshing_rx` set would wedge
                // the TUI: the "Refreshing..." modal is drawn every frame and
                // every key is swallowed. Clear it so the UI stays usable.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    log::error!("Refresh worker terminated without sending a result");
                    state.refreshing_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }

        terminal.draw(|f| browser::draw(f, &mut state))?;
        state.terminal_rows = terminal.size()?.height;
        state.terminal_cols = terminal.size()?.width;

        let poll_interval = if state.args.slow_updates {
            std::time::Duration::from_millis(500)
        } else {
            std::time::Duration::from_millis(100)
        };

        if interactive_terminal && event::poll(poll_interval)? {
            let ev = event::read()?;
            if let Event::Key(key) = ev {
                // Ignore key releases
                if key.kind == event::KeyEventKind::Release {
                    continue;
                }

                // Global abort/exit checks
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    break;
                }

                if state.refreshing_rx.is_some() && state.active_dialog == Dialog::None {
                    if key.code == KeyCode::Char('q') {
                        if state.confirm_quit() {
                            state.active_dialog = Dialog::ConfirmQuit;
                        } else {
                            break;
                        }
                    }
                    continue;
                }

                if state.active_dialog != Dialog::None {
                    let handled = input::handle_dialog_keys(key.code, &mut state)?;
                    // A confirmed quit must be honoured even though the dialog
                    // handler reports the key as "handled". Checking before
                    // `continue` keeps the request from being swallowed, which
                    // previously left the dialog open forever.
                    if state.quit_requested {
                        break;
                    }
                    if handled {
                        continue;
                    }
                } else {
                    if input::handle_browser_keys(key, &mut state)? {
                        break;
                    }
                }
            } else if let Event::Mouse(mouse) = ev {
                if state.refreshing_rx.is_none() {
                    input::handle_mouse_event(mouse, &mut state)?;
                }
            }
        }
    }

    // Terminal restoration is handled by the `TerminalRestore` guard.
    Ok(())
}

pub fn get_visible_children(state: &AppState, dir_id: NodeId) -> Vec<NodeId> {
    let dir = state.arena.get(dir_id);
    let mut children = dir.children.clone();

    // Filter hidden/excluded if show_hidden is false
    if !state.show_hidden {
        children.retain(|&id| {
            let child = state.arena.get(id);
            !child.flags.contains(crate::tree::EntryFlags::EXCLUDED)
        });
    }

    // Filter by live query if active
    if let Some(ref query) = state.filter_query {
        let query_lower = query.to_lowercase();
        children.retain(|&id| {
            let child = state.arena.get(id);
            child.name.to_lowercase().contains(&query_lower)
        });
    }

    // Sort the list based on state.args.sort and state.group_dirs_first
    children.sort_by(|&a_id, &b_id| {
        let a = state.arena.get(a_id);
        let b = state.arena.get(b_id);

        if state.group_dirs_first {
            if a.is_dir() && !b.is_dir() {
                return std::cmp::Ordering::Less;
            }
            if !a.is_dir() && b.is_dir() {
                return std::cmp::Ordering::Greater;
            }
        }

        let is_desc = !state.args.sort.ends_with("-asc");
        let sort_col = state
            .args
            .sort
            .strip_suffix("-desc")
            .or_else(|| state.args.sort.strip_suffix("-asc"))
            .unwrap_or(&state.args.sort);

        let ord = match sort_col {
            "name" => {
                if !state.args.disable_natsort {
                    natord::compare(&a.name, &b.name)
                } else {
                    a.name.cmp(&b.name)
                }
            }
            "apparent-size" => {
                let a_sz = if a.is_dir() {
                    a.get_stats().total_asize
                } else {
                    a.asize
                };
                let b_sz = if b.is_dir() {
                    b.get_stats().total_asize
                } else {
                    b.asize
                };
                a_sz.cmp(&b_sz)
            }
            "itemcount" => a.get_stats().item_count.cmp(&b.get_stats().item_count),
            "mtime" => {
                let a_time = a.extended.as_ref().map(|e| e.mtime).unwrap_or(0);
                let b_time = b.extended.as_ref().map(|e| e.mtime).unwrap_or(0);
                a_time.cmp(&b_time)
            }
            _ => {
                // Default: disk-usage
                let a_sz = if a.is_dir() {
                    a.get_stats().total_dsize
                } else {
                    a.dsize
                };
                let b_sz = if b.is_dir() {
                    b.get_stats().total_dsize
                } else {
                    b.dsize
                };
                a_sz.cmp(&b_sz)
            }
        };

        if is_desc { ord.reverse() } else { ord }
    });

    children
}

pub fn get_node_path(arena: &TreeArena, node_id: NodeId) -> std::path::PathBuf {
    let mut path_components = Vec::new();
    let mut curr = node_id;

    loop {
        let node = arena.get(curr);
        path_components.push(&*node.name);
        if let Some(p) = node.parent {
            curr = p;
        } else {
            break;
        }
    }

    path_components.reverse();

    // Join path components
    let mut path = std::path::PathBuf::new();
    for comp in path_components {
        path.push(comp);
    }
    path
}
