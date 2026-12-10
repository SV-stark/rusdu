use crate::tree::{NodeId, TreeArena};

pub(super) fn calculate_extension_stats(arena: &TreeArena, dir_id: NodeId) -> Vec<(String, u64)> {
    let mut ext_sizes = std::collections::HashMap::new();
    let mut stack = vec![dir_id];
    while let Some(node_id) = stack.pop() {
        let node = arena.get(node_id);
        if node.is_dir() {
            for &child_id in &node.children {
                stack.push(child_id);
            }
        } else {
            // Mirror `recalculate_stats`: excluded entries and hard-link
            // duplicates contribute nothing to totals, so counting them here
            // made the per-extension percentages disagree with the footer total.
            if node.flags.contains(crate::tree::EntryFlags::EXCLUDED)
                || node
                    .flags
                    .contains(crate::tree::EntryFlags::HARD_LINK_DUPLICATE)
            {
                continue;
            }
            let ext = std::path::Path::new(&*node.name)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_else(|| "no extension".to_string());
            // `dsize` is i64; clamp before widening so a negative value cannot
            // wrap to ~1.8e19 and collapse every other percentage to 0.0.
            *ext_sizes.entry(ext).or_insert(0) += node.dsize.max(0) as u64;
        }
    }
    let mut list: Vec<(String, u64)> = ext_sizes.into_iter().collect();
    list.sort_by_key(|b| std::cmp::Reverse(b.1));
    list
}
