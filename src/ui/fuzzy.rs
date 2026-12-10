use super::{AppState, get_node_path};
use crate::tree::{NodeId, TreeArena};

fn fuzzy_match(text: &str, query: &str) -> bool {
    let mut text_chars = text.chars().flat_map(|c| c.to_lowercase());
    for q_char in query.chars().flat_map(|c| c.to_lowercase()) {
        if text_chars
            .by_ref()
            .find(|&t_char| t_char == q_char)
            .is_none()
        {
            return false;
        }
    }
    true
}

pub(super) fn update_fuzzy_results(arena: &TreeArena, query: &str) -> Vec<(NodeId, String)> {
    let query_trimmed = query.trim();
    if query_trimmed.is_empty() {
        return Vec::new();
    }
    let query_chars: Vec<char> = query_trimmed
        .chars()
        .flat_map(|c| c.to_lowercase())
        .collect();
    if query_chars.is_empty() {
        return Vec::new();
    }

    let mut results = Vec::new();
    let mut stack = vec![(arena.root, 0usize)];

    while let Some((node_id, parent_matched_len)) = stack.pop() {
        let node = arena.get(node_id);
        let mut matched_len = parent_matched_len;

        let mut name_chars = node.name.chars().flat_map(|c| c.to_lowercase());
        while matched_len < query_chars.len() {
            let q_char = query_chars[matched_len];
            if name_chars
                .by_ref()
                .find(|&t_char| t_char == q_char)
                .is_some()
            {
                matched_len += 1;
            } else {
                break;
            }
        }

        let name_matches = fuzzy_match(&node.name, query_trimmed);
        let path_matches = matched_len == query_chars.len();

        if name_matches || path_matches {
            results.push((
                node_id,
                get_node_path(arena, node_id).to_string_lossy().into_owned(),
            ));
            if results.len() >= 50 {
                break;
            }
        }

        if node.is_dir() {
            let child_matched_len =
                if matched_len < query_chars.len() && query_chars[matched_len] == '/' {
                    matched_len + 1
                } else {
                    matched_len
                };
            for &child_id in node.children.iter().rev() {
                stack.push((child_id, child_matched_len));
            }
        }
    }

    results
}

pub(super) fn jump_to_node(state: &mut AppState, target_id: NodeId) {
    let mut path_nodes = Vec::new();
    let mut curr = target_id;

    loop {
        path_nodes.push(curr);
        if let Some(parent) = state.arena.get(curr).parent {
            curr = parent;
        } else {
            break;
        }
    }
    path_nodes.reverse();

    state.history.clear();
    state.current_dir = state.arena.root;
    state.selected_idx = 0;
    state.scroll_offset = 0;

    if state
        .arena
        .get(target_id)
        .flags
        .contains(crate::tree::EntryFlags::EXCLUDED)
    {
        state.show_hidden = true;
    }

    let (target_dir, focus_id) = if state.arena.get(target_id).is_dir() {
        (target_id, None)
    } else {
        let parent = state
            .arena
            .get(target_id)
            .parent
            .unwrap_or(state.arena.root);
        (parent, Some(target_id))
    };

    let mut curr_dir = state.arena.root;
    for &next_id in &path_nodes {
        if next_id == state.arena.root {
            continue;
        }
        if next_id == target_dir && focus_id.is_some() {
            break;
        }
        if state.arena.get(curr_dir).is_dir() {
            state.current_dir = curr_dir;
            state.update_visible_children();
            let children = state.visible_children.clone();
            if let Some(idx) = children.iter().position(|&id| id == next_id) {
                state.history.push((curr_dir, idx));
            }
            curr_dir = next_id;
        }
    }

    state.current_dir = target_dir;
    state.update_visible_children();
    if let Some(fid) = focus_id {
        if let Some(idx) = state.visible_children.iter().position(|&id| id == fid) {
            state.selected_idx = idx;
        } else {
            state.selected_idx = 0;
        }
    } else {
        state.selected_idx = 0;
    }
    state.scroll_offset = 0;
    state.setup_watcher();
}
