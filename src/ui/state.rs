use super::{get_node_path, get_visible_children};
use crate::cli::Args;
use crate::tree::{NodeId, TreeArena};
use anyhow::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveInfo {
    pub name: String,
    pub mount_point: std::path::PathBuf,
    pub total_space: u64,
    pub available_space: u64,
}

pub struct AppState {
    pub arena: TreeArena,
    pub current_dir: NodeId,
    pub selected_idx: usize,
    pub scroll_offset: usize,
    pub history: Vec<(NodeId, usize)>, // Stack of (directory_node_id, selected_index)
    pub args: Args,

    // UI state toggles
    pub apparent_size: bool,
    pub si: bool,
    pub show_itemcount: bool,
    pub show_mtime: bool,
    pub show_hidden: bool,
    pub group_dirs_first: bool,
    pub graph_mode: GraphMode, // cycle: both, percent, graph, none
    pub shared_column_mode: SharedColumnMode, // off, shared, unique

    // Active dialogs
    pub active_dialog: Dialog,
    pub show_icons: bool,
    /// Set once a quit has been confirmed; the render loop breaks on it.
    /// Needed because dialogs cannot return through the key handlers without
    /// losing the fact that the user asked to exit.
    pub quit_requested: bool,
    pub refreshing_rx: Option<std::sync::mpsc::Receiver<Result<TreeArena, String>>>,
    pub visible_children: Vec<NodeId>,

    // New features state
    pub custom_actions: std::collections::HashMap<char, String>,
    pub filter_query: Option<String>,
    pub show_preview: bool,
    pub fs_modified: bool,
    pub watcher: Option<notify::RecommendedWatcher>,
    pub watcher_rx: Option<std::sync::mpsc::Receiver<notify::Result<notify::Event>>>,

    /// Terminal size, refreshed each frame so mouse hit-testing (which happens
    /// outside `draw`) knows the list geometry.
    pub terminal_rows: u16,
    pub terminal_cols: u16,
}

impl AppState {
    pub fn update_visible_children(&mut self) {
        self.visible_children = get_visible_children(self, self.current_dir);
        if self.visible_children.is_empty() {
            self.selected_idx = 0;
            self.scroll_offset = 0;
        } else if self.selected_idx >= self.visible_children.len() {
            self.selected_idx = self.visible_children.len() - 1;
        }
    }

    pub fn setup_watcher(&mut self) {
        self.watcher = None;
        self.watcher_rx = None;
        self.fs_modified = false;

        if self.args.import_file.is_some() {
            return;
        }

        let current_path = get_node_path(&self.arena, self.current_dir);
        if !current_path.exists() {
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        use notify::Watcher;
        let watcher_res = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let _ = tx.send(res);
        });

        if let Ok(mut w) = watcher_res {
            if w.watch(&current_path, notify::RecursiveMode::NonRecursive)
                .is_ok()
            {
                self.watcher = Some(w);
                self.watcher_rx = Some(rx);
            }
        }
    }

    pub fn allow_delete(&self) -> bool {
        let is_import = self.args.import_file.is_some();
        if self.args.disable_delete {
            false
        } else if self.args.enable_delete {
            true
        } else if is_import {
            false
        } else {
            self.args.read_only < 1
        }
    }

    pub fn allow_shell(&self) -> bool {
        let is_import = self.args.import_file.is_some();
        if self.args.disable_shell {
            false
        } else if self.args.enable_shell {
            true
        } else if is_import {
            false
        } else {
            self.args.read_only < 2
        }
    }

    /// Whether quitting needs a confirmation dialog. `--no-confirm-quit`
    /// overrides `--confirm-quit`.
    pub fn confirm_quit(&self) -> bool {
        self.args.confirm_quit && !self.args.no_confirm_quit
    }

    pub fn allow_refresh(&self) -> bool {
        let is_import = self.args.import_file.is_some();
        if self.args.disable_refresh {
            false
        } else if self.args.enable_refresh {
            true
        } else {
            !is_import
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphMode {
    Both,
    Percent,
    Graph,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedColumnMode {
    Off,
    Shared,
    Unique,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    None,
    Help(HelpPage),
    Info(NodeId),
    ConfirmDelete(NodeId),
    ConfirmQuit,
    FilterInput(String),
    FuzzySearch {
        query: String,
        results: Vec<(NodeId, String)>,
        selected_idx: usize,
    },
    DriveSelector {
        drives: Vec<DriveInfo>,
        selected_idx: usize,
    },
    ExtensionAnalytics {
        stats: Vec<(String, u64)>,
        selected_idx: usize,
        scroll_offset: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpPage {
    Keys,
    Format,
    About,
}
