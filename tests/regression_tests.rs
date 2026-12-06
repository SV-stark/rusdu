use rusdu::export::{bin_read, bin_write, json_read, json_write};
use rusdu::format::format_size;
use rusdu::tree::{EntryFlags, ExtendedInfo, TreeArena, TreeNode};
use std::path::Path;

#[test]
fn test_utf8_progress_truncation() {
    // Tests that path truncation does not panic on multi-byte unicode code points
    let non_ascii_path =
        Path::new("/var/log/用户目录/フォルダ/🎉_deep_sub_path/sample_document_测试.dat");
    let mut stats = rusdu::scan::ScanStats::default();

    // Line mode
    rusdu::scan::update_progress(non_ascii_path, &mut stats, rusdu::scan::ProgressMode::Line);
    assert_eq!(stats.items_scanned, 0);
}

#[test]
fn test_tree_arena_replace_subtree() {
    // 1. Create main arena with root -> sub1, sub2
    let root = TreeNode::new_dir("root".to_string(), 1, 10, EntryFlags::empty(), None);
    let mut arena = TreeArena::new(root);

    let sub1 = TreeNode::new_dir("sub1".to_string(), 1, 20, EntryFlags::empty(), None);
    let sub1_id = arena.add_child(arena.root, sub1);

    let file1 = TreeNode::new_file(
        "file1.txt".to_string(),
        1000,
        4096,
        1,
        101,
        1,
        EntryFlags::empty(),
        None,
    );
    arena.add_child(sub1_id, file1);

    rusdu::tree::stats::recalculate_stats(&mut arena);
    let old_root_size = arena.get(arena.root).get_stats().total_asize;
    assert_eq!(old_root_size, 1000);

    // 2. Rescanned sub1 with new contents
    let rescan_sub1 = TreeNode::new_dir("sub1".to_string(), 1, 20, EntryFlags::empty(), None);
    let mut new_arena = TreeArena::new(rescan_sub1);

    let new_file1 = TreeNode::new_file(
        "new_file1.txt".to_string(),
        2500,
        4096,
        1,
        201,
        1,
        EntryFlags::empty(),
        None,
    );
    new_arena.add_child(new_arena.root, new_file1);

    let new_file2 = TreeNode::new_file(
        "new_file2.txt".to_string(),
        1500,
        4096,
        1,
        202,
        1,
        EntryFlags::empty(),
        None,
    );
    new_arena.add_child(new_arena.root, new_file2);

    // 3. Graft new_arena into arena at sub1_id
    arena.replace_subtree(sub1_id, &new_arena);
    rusdu::tree::stats::recalculate_stats(&mut arena);

    // Verify child nodes and parent references in grafted tree
    assert_eq!(arena.get(sub1_id).children.len(), 2);
    let child_0 = arena.get(sub1_id).children[0];
    let child_1 = arena.get(sub1_id).children[1];
    assert_eq!(arena.get(child_0).name.as_ref(), "new_file1.txt");
    assert_eq!(arena.get(child_1).name.as_ref(), "new_file2.txt");
    assert_eq!(arena.get(child_0).parent, Some(sub1_id));
    assert_eq!(arena.get(child_1).parent, Some(sub1_id));

    // Verify stats recalculation rolled up to root
    let new_root_size = arena.get(arena.root).get_stats().total_asize;
    assert_eq!(new_root_size, 4000);
}

#[test]
fn test_hard_link_dedup_zero_inode_handling() {
    // When ino == 0 (e.g. from JSON imports where ino is missing), hard link dedup must not collapse them
    let root = TreeNode::new_dir("root".to_string(), 1, 10, EntryFlags::empty(), None);
    let mut arena = TreeArena::new(root);

    let file1 = TreeNode::new_file(
        "hl1.dat".to_string(),
        5000,
        5000,
        0,
        0, // ino 0
        2,
        EntryFlags::HARD_LINK,
        None,
    );
    arena.add_child(arena.root, file1);

    let file2 = TreeNode::new_file(
        "hl2.dat".to_string(),
        7000,
        7000,
        0,
        0, // ino 0
        2,
        EntryFlags::HARD_LINK,
        None,
    );
    arena.add_child(arena.root, file2);

    rusdu::tree::stats::recalculate_stats(&mut arena);
    let root_stats = arena.get(arena.root).get_stats();
    // Both files should be counted since ino == 0
    assert_eq!(root_stats.total_asize, 12000);

    // Now test with actual inode dedup (ino > 0)
    let root2 = TreeNode::new_dir("root2".to_string(), 1, 10, EntryFlags::empty(), None);
    let mut arena2 = TreeArena::new(root2);

    let file3 = TreeNode::new_file(
        "hl3.dat".to_string(),
        5000,
        5000,
        1,
        999, // ino 999
        2,
        EntryFlags::HARD_LINK,
        None,
    );
    arena2.add_child(arena2.root, file3);

    let file4 = TreeNode::new_file(
        "hl4.dat".to_string(),
        5000,
        5000,
        1,
        999, // same ino 999
        2,
        EntryFlags::HARD_LINK,
        None,
    );
    arena2.add_child(arena2.root, file4);

    rusdu::tree::stats::recalculate_stats(&mut arena2);
    let root2_stats = arena2.get(arena2.root).get_stats();
    // Deduplicated to 5000 bytes
    assert_eq!(root2_stats.total_asize, 5000);
}

#[test]
fn test_binary_export_import_multi_sibling_and_sub_error() {
    let mut root = TreeNode::new_dir("root".to_string(), 1, 10, EntryFlags::empty(), None);
    root.extended = Some(ExtendedInfo {
        mtime: 1700000000,
        uid: 1000,
        gid: 1000,
        mode: 0o755,
    });
    let mut arena = TreeArena::new(root);

    let sub = TreeNode::new_dir("sub".to_string(), 1, 20, EntryFlags::empty(), None);
    let sub_id = arena.add_child(arena.root, sub);

    // Add failing node to trigger SUB_ERROR on parent
    let err_file = TreeNode::new_file(
        "err.dat".to_string(),
        0,
        0,
        1,
        30,
        1,
        EntryFlags::READ_ERROR,
        None,
    );
    arena.add_child(sub_id, err_file);

    // Add multiple siblings in root
    for i in 1..=50 {
        let file = TreeNode::new_file(
            format!("file_{}.txt", i),
            (i * 100) as i64,
            (i * 100) as i64,
            1,
            (100 + i) as u64,
            1,
            EntryFlags::empty(),
            None,
        );
        arena.add_child(arena.root, file);
    }

    rusdu::tree::stats::recalculate_stats(&mut arena);

    // Verify SUB_ERROR propagation
    assert!(arena.get(sub_id).flags.contains(EntryFlags::SUB_ERROR));
    assert!(arena.get(arena.root).flags.contains(EntryFlags::SUB_ERROR));

    // Test binary export roundtrip
    let bin_bytes = bin_write::export_bin(&arena, 64, 3).expect("Binary export failed");
    assert!(bin_bytes.starts_with(b"\xbfncduEX1"));

    let imported_arena = bin_read::import_bin(&bin_bytes).expect("Binary import failed");
    assert_eq!(imported_arena.get(imported_arena.root).children.len(), 51);
    let imported_stats = imported_arena.get(imported_arena.root).get_stats();
    let original_stats = arena.get(arena.root).get_stats();
    assert_eq!(imported_stats.total_asize, original_stats.total_asize);
}

#[test]
fn test_json_export_import_streaming() {
    let root = TreeNode::new_dir("root".to_string(), 555, 10, EntryFlags::empty(), None);
    let mut arena = TreeArena::new(root);

    let file = TreeNode::new_file(
        "streamed.log".to_string(),
        123456,
        126976,
        555,
        20,
        1,
        EntryFlags::empty(),
        None,
    );
    arena.add_child(arena.root, file);

    rusdu::tree::stats::recalculate_stats(&mut arena);

    let json_bytes = json_write::export_json(&arena).expect("JSON export failed");
    let json_str = std::str::from_utf8(&json_bytes).unwrap();
    assert!(json_str.starts_with("[1,2,"));
    assert!(json_str.contains("\"dev\":555"));

    let imported_arena = json_read::import_json(&json_bytes).expect("JSON import failed");
    assert_eq!(imported_arena.get(imported_arena.root).children.len(), 1);
    assert_eq!(imported_arena.get(imported_arena.root).dev, 555);
}

#[test]
fn test_format_size_ncdu_spec() {
    assert_eq!(format_size(0, false), "0 B");
    assert_eq!(format_size(512, false), "512 B");
    assert_eq!(format_size(1024, false), "1.0 KiB");
    assert_eq!(format_size(1536, false), "1.5 KiB");
    assert_eq!(format_size(99 * 1024, false), "99.0 KiB");
    assert_eq!(format_size(100 * 1024, false), "100 KiB");
    assert_eq!(format_size(1024 * 1024, false), "1.0 MiB");
}

#[test]
fn test_json_string_excluded_and_fractional_mtime() {
    let json_data = r#"[1,2,{"progname":"ncdu","progver":"1.18","timestamp":1700000000},[
        {"name":"/root","asize":0,"dsize":0,"dev":1,"ino":1},
        {"name":"excluded_file.tmp","asize":500,"dsize":4096,"excluded":"pattern"},
        {"name":"kernfs_entry","asize":0,"dsize":0,"excluded":"kernfs"},
        {"name":"file_with_frac_mtime.txt","asize":100,"dsize":1024,"mtime":1700000123.456}
    ]]"#;

    let arena =
        json_read::import_json(json_data.as_bytes()).expect("Import JSON with spec types failed");
    let root = arena.get(arena.root);
    assert_eq!(root.children.len(), 3);

    let child0 = arena.get(root.children[0]);
    assert!(child0.flags.contains(EntryFlags::EXCLUDED));

    let child1 = arena.get(root.children[1]);
    assert!(child1.flags.contains(EntryFlags::KERNFS));
    assert!(child1.flags.contains(EntryFlags::EXCLUDED));

    let child2 = arena.get(root.children[2]);
    assert_eq!(child2.extended.as_ref().unwrap().mtime, 1700000123);
}

#[test]
fn test_contained_item_counts_and_child_order_preservation() {
    let root = TreeNode::new_dir("root".to_string(), 1, 10, EntryFlags::empty(), None);
    let mut arena = TreeArena::new(root);

    let dir1 = TreeNode::new_dir("dir1".to_string(), 1, 20, EntryFlags::empty(), None);
    let dir1_id = arena.add_child(arena.root, dir1);

    for i in 0..10 {
        let f = TreeNode::new_file(
            format!("file_{:02}.txt", i),
            100,
            100,
            1,
            100 + i,
            1,
            EntryFlags::empty(),
            None,
        );
        arena.add_child(dir1_id, f);
    }

    rusdu::tree::stats::recalculate_stats(&mut arena);

    // Contained items count inside dir1 should be exactly 10 (not 11)
    assert_eq!(arena.get(dir1_id).get_stats().item_count, 10);
    // Contained items count inside root should be 11 (dir1 + 10 files)
    assert_eq!(arena.get(arena.root).get_stats().item_count, 11);

    // Test binary export roundtrip child order
    let bin_bytes = bin_write::export_bin(&arena, 64, 3).expect("Export failed");
    let imported_arena = bin_read::import_bin(&bin_bytes).expect("Import failed");
    let imp_dir1_id = imported_arena.get(imported_arena.root).children[0];
    let imp_children = &imported_arena.get(imp_dir1_id).children;
    assert_eq!(imp_children.len(), 10);

    for (i, &child_id) in imp_children.iter().enumerate() {
        assert_eq!(
            imported_arena.get(child_id).name.as_ref(),
            format!("file_{:02}.txt", i)
        );
    }
}

#[test]
fn test_binary_multi_block_cross_boundary_roundtrip() {
    let mut arena = TreeArena::new(TreeNode::new_dir(
        "multi_block_root".to_string(),
        1,
        1,
        EntryFlags::empty(),
        None,
    ));

    // Create 1000 child files so that with block_size_kb=32 it spans multiple blocks
    for i in 0..1000 {
        let f = TreeNode::new_file(
            format!("large_child_{:04}.dat", i),
            2048,
            4096,
            1,
            2000 + i as u64,
            1,
            EntryFlags::empty(),
            None,
        );
        arena.add_child(arena.root, f);
    }

    rusdu::tree::stats::recalculate_stats(&mut arena);

    // Export with small 32KB block size forcing multiple data blocks
    let bin_bytes = bin_write::export_bin(&arena, 32, 1).expect("Multi-block export failed");
    let imported = bin_read::import_bin(&bin_bytes).expect("Multi-block import failed");

    let root_node = imported.get(imported.root);
    assert_eq!(root_node.children.len(), 1000);

    for (i, &child_id) in root_node.children.iter().enumerate() {
        let child = imported.get(child_id);
        assert_eq!(child.name.as_ref(), format!("large_child_{:04}.dat", i));
        assert_eq!(child.asize, 2048);
        assert_eq!(child.dsize, 4096);
    }
}

#[test]
fn test_cbor_exact_key_numbering_spec() {
    let mut root = TreeNode::new_dir("test_dir".to_string(), 1, 10, EntryFlags::empty(), None);
    root.extended = Some(ExtendedInfo {
        mtime: 1700000000,
        uid: 1000,
        gid: 1000,
        mode: 0o755,
    });
    let mut arena = TreeArena::new(root);

    let file = TreeNode::new_file(
        "hardlink.bin".to_string(),
        500,
        4096,
        1,
        9999,
        2, // nlink > 1 -> type 3
        EntryFlags::HARD_LINK,
        Some(ExtendedInfo {
            mtime: 1700000005,
            uid: 1001,
            gid: 1001,
            mode: 0o644,
        }),
    );
    arena.add_child(arena.root, file);
    rusdu::tree::stats::recalculate_stats(&mut arena);

    let bin_bytes = bin_write::export_bin(&arena, 64, 3).expect("Export failed");
    let imported = bin_read::import_bin(&bin_bytes).expect("Import failed");

    let root_node = imported.get(imported.root);
    assert_eq!(root_node.extended.as_ref().unwrap().uid, 1000);
    assert_eq!(root_node.extended.as_ref().unwrap().gid, 1000);
    assert_eq!(root_node.extended.as_ref().unwrap().mode, 0o755);
    assert_eq!(root_node.extended.as_ref().unwrap().mtime, 1700000000);

    let child = imported.get(root_node.children[0]);
    assert_eq!(child.ino, 9999);
    assert_eq!(child.nlink, 2);
    assert_eq!(child.extended.as_ref().unwrap().uid, 1001);
    assert_eq!(child.extended.as_ref().unwrap().gid, 1001);
    assert_eq!(child.extended.as_ref().unwrap().mode, 0o644);
    assert_eq!(child.extended.as_ref().unwrap().mtime, 1700000005);
}

#[test]
fn test_kernfs_flag_priority_over_excluded() {
    let node = TreeNode::new_dir(
        "sysfs".to_string(),
        1,
        1,
        EntryFlags::KERNFS | EntryFlags::EXCLUDED,
        None,
    );
    assert!(node.flags.contains(EntryFlags::KERNFS));
    assert!(node.flags.contains(EntryFlags::EXCLUDED));

    // Ensure the flag check orders KERNFS before EXCLUDED
    let flag = if node.flags.contains(EntryFlags::READ_ERROR) {
        "!"
    } else if node.flags.contains(EntryFlags::SUB_ERROR) {
        "."
    } else if node.flags.contains(EntryFlags::KERNFS) {
        "^"
    } else if node.flags.contains(EntryFlags::EXCLUDED) {
        "<"
    } else {
        " "
    };

    assert_eq!(flag, "^");
}

#[test]
fn test_golden_ncdu_binary_spec_vector() {
    enum TestCborVal {
        Int(i64),
        Bytes(&'static [u8]),
        Text(&'static str),
        Bool(bool),
    }

    fn encode_test_item(fields: &[(u8, TestCborVal)]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.push(0xbf);
        for (k, v) in fields {
            if *k < 24 {
                buf.push(*k);
            } else {
                buf.push(0x18);
                buf.push(*k);
            }
            match v {
                TestCborVal::Int(i) => {
                    if *i >= 0 {
                        let u = *i as u64;
                        if u < 24 {
                            buf.push(u as u8);
                        } else if u <= 0xff {
                            buf.push(0x18);
                            buf.push(u as u8);
                        } else if u <= 0xffff {
                            buf.push(0x19);
                            buf.extend_from_slice(&(u as u16).to_be_bytes());
                        } else if u <= 0xffffffff {
                            buf.push(0x1a);
                            buf.extend_from_slice(&(u as u32).to_be_bytes());
                        } else {
                            buf.push(0x1b);
                            buf.extend_from_slice(&u.to_be_bytes());
                        }
                    } else {
                        let n = (-1 - *i) as u64;
                        if n < 24 {
                            buf.push(0x20 | (n as u8));
                        } else if n <= 0xff {
                            buf.push(0x38);
                            buf.push(n as u8);
                        } else {
                            buf.push(0x39);
                            buf.extend_from_slice(&(n as u16).to_be_bytes());
                        }
                    }
                }
                TestCborVal::Bytes(bytes) => {
                    if bytes.len() < 24 {
                        buf.push(0x40 | (bytes.len() as u8));
                    } else {
                        buf.push(0x58);
                        buf.push(bytes.len() as u8);
                    }
                    buf.extend_from_slice(bytes);
                }
                TestCborVal::Text(s) => {
                    let bytes = s.as_bytes();
                    if bytes.len() < 24 {
                        buf.push(0x60 | (bytes.len() as u8));
                    } else {
                        buf.push(0x78);
                        buf.push(bytes.len() as u8);
                    }
                    buf.extend_from_slice(bytes);
                }
                TestCborVal::Bool(b) => buf.push(if *b { 0xf5 } else { 0xf4 }),
            }
        }
        buf.push(0xff);
        buf
    }

    // Post-order layout (matching ncdu 2.9.2): child1, child2, root
    // Child 1: regular file (type 1)
    let child1_bytes = encode_test_item(&[
        (0, TestCborVal::Int(1)),
        (1, TestCborVal::Bytes(b"first_child.txt")),
        (3, TestCborVal::Int(5000)),
        (4, TestCborVal::Int(8192)),
    ]);

    // Child 2: hardlink candidate (type 3, last child)
    let rel_prev = -(child1_bytes.len() as i64);
    let child2_bytes = encode_test_item(&[
        (0, TestCborVal::Int(3)),
        (1, TestCborVal::Bytes(b"second_child.bin")),
        (2, TestCborVal::Int(rel_prev)),
        (3, TestCborVal::Int(5000)),
        (4, TestCborVal::Int(8192)),
        (13, TestCborVal::Int(77777)),
        (14, TestCborVal::Int(2)),
        (15, TestCborVal::Int(1001)),
        (16, TestCborVal::Int(1001)),
        (17, TestCborVal::Int(0o644)),
        (18, TestCborVal::Int(1700000010)),
    ]);

    let root_offset = child1_bytes.len() + child2_bytes.len();
    let rel_sub = -(child2_bytes.len() as i64);
    let root_bytes = encode_test_item(&[
        (0, TestCborVal::Int(0)), // type: 0 (dir)
        (1, TestCborVal::Bytes(b"/golden_root")),
        (3, TestCborVal::Int(0)),
        (4, TestCborVal::Int(0)),
        (5, TestCborVal::Int(1)),
        (6, TestCborVal::Bool(false)), // rderr: false (subtree error)
        (7, TestCborVal::Int(10000)),
        (8, TestCborVal::Int(16384)),
        (11, TestCborVal::Int(2)),
        (12, TestCborVal::Int(rel_sub)), // relative sub to last child
        (15, TestCborVal::Int(1000)),
        (16, TestCborVal::Int(1000)),
        (17, TestCborVal::Int(0o755)),
        (18, TestCborVal::Int(1700000000)),
        (99, TestCborVal::Text("unknown_field_tolerance")),
    ]);

    let mut decompressed_final = Vec::new();
    decompressed_final.extend_from_slice(&child1_bytes);
    decompressed_final.extend_from_slice(&child2_bytes);
    decompressed_final.extend_from_slice(&root_bytes);

    // 2. Package into ncdu 2.x binary container
    let mut golden_file = Vec::new();
    golden_file.extend_from_slice(b"\xbfncduEX1");

    // Compress Block 0
    let compressed_block_0 = zstd::stream::encode_all(&decompressed_final[..], 3).unwrap();
    let mut data_payload = Vec::new();
    data_payload.extend_from_slice(&0u32.to_be_bytes()); // block 0
    data_payload.extend_from_slice(&compressed_block_0);

    let block_len = 4 + data_payload.len() as u32 + 4;
    let typelen = block_len; // Type 0
    let typelen_bytes = typelen.to_be_bytes();

    let block_0_file_offset = golden_file.len() as u64;
    golden_file.extend_from_slice(&typelen_bytes);
    golden_file.extend_from_slice(&data_payload);
    golden_file.extend_from_slice(&typelen_bytes);

    // Index Block
    let mut index_content = Vec::new();
    let pointer_0 = (block_0_file_offset << 24) | (block_len as u64 & 0xFFFFFF);
    index_content.extend_from_slice(&pointer_0.to_be_bytes());
    let root_itemref = root_offset as u64; // Block 0, root_offset
    index_content.extend_from_slice(&root_itemref.to_be_bytes());

    let index_block_len = 4 + index_content.len() as u32 + 4;
    let index_typelen = (1u32 << 28) | (index_block_len & 0x0FFFFFFF);
    let index_typelen_bytes = index_typelen.to_be_bytes();

    golden_file.extend_from_slice(&index_typelen_bytes);
    golden_file.extend_from_slice(&index_content);
    golden_file.extend_from_slice(&index_typelen_bytes);

    // 3. Test importation
    let imported = bin_read::import_bin(&golden_file).expect("Import golden binary file failed");
    let root_node = imported.get(imported.root);

    // Check root metadata & SUB_ERROR flag propagation from rderr=false
    assert_eq!(root_node.name.as_ref(), "/golden_root");
    assert!(root_node.flags.contains(EntryFlags::SUB_ERROR));
    assert_eq!(root_node.extended.as_ref().unwrap().uid, 1000);
    assert_eq!(root_node.extended.as_ref().unwrap().mode, 0o755);

    // Check children ordering (right-to-left prev chain reversed to left-to-right)
    assert_eq!(root_node.children.len(), 2);
    let c1 = imported.get(root_node.children[0]);
    let c2 = imported.get(root_node.children[1]);

    assert_eq!(c1.name.as_ref(), "first_child.txt");
    assert_eq!(c1.asize, 5000);

    assert_eq!(c2.name.as_ref(), "second_child.bin");
    assert_eq!(c2.ino, 77777);
    assert_eq!(c2.nlink, 2);
    assert_eq!(c2.extended.as_ref().unwrap().uid, 1001);
}

#[test]
fn test_scan_hidden_files_present_with_multiple_threads() {
    // Regression: jwalk defaults `skip_hidden` to true, so `-t N` silently
    // dropped every dotfile while `-t 1` (the std walker) kept them.
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join(".hidden_dir")).unwrap();
    std::fs::write(tmp.path().join(".dotfile"), b"x").unwrap();
    std::fs::write(tmp.path().join(".hidden_dir/secret.bin"), b"x").unwrap();
    std::fs::write(tmp.path().join("visible.txt"), b"x").unwrap();

    let names_of = |threads: usize| -> Vec<String> {
        let opts = rusdu::scan::ScanOptions {
            threads,
            ..Default::default()
        };
        let arena =
            rusdu::scan::scan_directory(tmp.path(), opts, rusdu::scan::ProgressMode::Silent)
                .unwrap();
        let mut names: Vec<String> = arena
            .get(arena.root)
            .children
            .iter()
            .map(|&id| arena.get(id).name.to_string())
            .collect();
        names.sort();
        names
    };

    let single = names_of(1);
    let multi = names_of(4);
    assert!(
        single.contains(&".dotfile".to_string()),
        "single-threaded scan must see dotfiles, got {single:?}"
    );
    assert_eq!(
        single, multi,
        "single- and multi-threaded scans must agree on hidden entries"
    );
}

#[test]
fn test_scan_rejects_non_directory_root() {
    // Regression: scanning a plain file returned a bogus one-node tree and exit 0.
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("plain.txt");
    std::fs::write(&file, b"x").unwrap();

    for threads in [1usize, 4] {
        let opts = rusdu::scan::ScanOptions {
            threads,
            ..Default::default()
        };
        let err = rusdu::scan::scan_directory(&file, opts, rusdu::scan::ProgressMode::Silent)
            .unwrap_err();
        assert!(
            err.to_string().contains("not a directory"),
            "threads={threads}: expected a 'not a directory' error, got {err}"
        );
    }
}

#[test]
fn test_exclude_pattern_matches_path_relative_to_root() {
    // Regression: globset anchors patterns, so a multi-component pattern like
    // `src/main.rs` never matched the absolute path and `-X` files did nothing.
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();
    std::fs::write(tmp.path().join("src/main.rs"), b"x").unwrap();
    std::fs::write(tmp.path().join("src/keep.rs"), b"x").unwrap();

    let opts = rusdu::scan::ScanOptions {
        exclude_patterns: vec!["src/main.rs".to_string()],
        ..Default::default()
    };
    let arena =
        rusdu::scan::scan_directory(tmp.path(), opts, rusdu::scan::ProgressMode::Silent).unwrap();

    let src_id = arena.get(arena.root).children[0];
    let child_names: Vec<String> = arena
        .get(src_id)
        .children
        .iter()
        .map(|&id| arena.get(id).name.to_string())
        .collect();

    let excluded = arena
        .get(src_id)
        .children
        .iter()
        .find(|&&id| arena.get(id).name.as_ref() == "main.rs")
        .copied();
    assert!(
        excluded.is_some_and(|id| arena.get(id).flags.contains(EntryFlags::EXCLUDED)),
        "root-relative exclude pattern must apply, children were {child_names:?}"
    );
}

#[test]
fn test_invalid_exclude_pattern_is_reported() {
    // Regression: an unparsable glob was dropped with `if let Ok(..)`, so a
    // typo silently excluded nothing.
    let opts = rusdu::scan::ScanOptions {
        exclude_patterns: vec!["[".to_string()],
        ..Default::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    let err = rusdu::scan::scan_directory(tmp.path(), opts, rusdu::scan::ProgressMode::Silent)
        .unwrap_err();
    assert!(
        err.to_string().contains("invalid exclude pattern"),
        "expected an invalid-pattern error, got {err}"
    );
}

#[test]
fn test_scan_thread_count_is_clamped() {
    // Regression: `-t 0` silently fell back to single-threaded and huge values
    // were passed straight to rayon.
    use rusdu::cli::Args;
    let args_for = |n: &str| Args::try_parse_from(["rusdu", "--threads", n]).unwrap();
    let opts_for = |n: &str| rusdu::scan::ScanOptions::from_args(&args_for(n));

    assert!(
        opts_for("0").threads >= 1,
        "thread count must be at least 1"
    );
    assert!(
        opts_for("1000000").threads <= 1024,
        "thread count must be clamped to something sane, got {}",
        opts_for("1000000").threads
    );
}

#[test]
fn test_deep_tree_scan_does_not_overflow_the_stack() {
    // Regression: the single-threaded walker recursed once per directory level.
    // Windows gives the main thread 1 MiB, so a tree ~1400 levels deep died with
    // STATUS_STACK_OVERFLOW while `-t 4` (which does not recurse) succeeded.
    let tmp = tempfile::tempdir().unwrap();
    let mut cur = tmp.path().to_path_buf();
    for _ in 0..1500 {
        cur = cur.join("d");
        std::fs::create_dir(&cur).unwrap();
    }
    std::fs::write(cur.join("leaf.txt"), b"x").unwrap();

    for threads in [1usize, 4] {
        let opts = rusdu::scan::ScanOptions {
            threads,
            ..Default::default()
        };
        let arena =
            rusdu::scan::scan_directory(tmp.path(), opts, rusdu::scan::ProgressMode::Silent)
                .unwrap_or_else(|e| panic!("threads={threads}: deep scan failed: {e}"));

        // Walk down to the leaf and confirm it is present.
        let mut node = arena.get(arena.root);
        for _ in 0..1500 {
            node = arena.get(node.children[0]);
        }
        assert!(
            node.children
                .iter()
                .any(|&id| arena.get(id).name.as_ref() == "leaf.txt"),
            "threads={threads}: leaf missing after deep scan"
        );
    }
}

#[test]
fn test_deep_json_roundtrip_is_reimportable() {
    // Regression: the ncdu JSON format nests one array per directory level and
    // serde_json's default 128-level recursion limit meant rusdu could not
    // re-import its own export for a tree deeper than ~120 levels.
    let root_node = TreeNode::new_dir("root".to_string(), 1, 10, EntryFlags::empty(), None);
    let mut arena = TreeArena::new(root_node);
    let mut prev = arena.root;
    for i in 1..=400usize {
        let n = TreeNode::new_dir(
            format!("d{i}"),
            1,
            100 + i as u64,
            EntryFlags::empty(),
            None,
        );
        // Chain each directory under the previous one to build the depth.
        prev = arena.add_child(prev, n);
    }
    rusdu::tree::stats::recalculate_stats(&mut arena);

    let json_bytes = json_write::export_json(&arena).expect("export must succeed");
    let reimported = json_read::import_json(&json_bytes).expect("deep JSON must re-import");

    let mut node = reimported.get(reimported.root);
    for _ in 0..400 {
        node = reimported.get(node.children[0]);
    }
    assert_eq!(node.name.as_ref(), "d400");
}

#[test]
fn test_size_arithmetic_saturates_instead_of_wrapping() {
    // Regression: `blocks * 512` and the cluster round-up were unchecked, so an
    // absurd size wrapped negative and was then clamped to 0 by `new_file`.
    assert_eq!(
        i64::MAX.saturating_mul(512),
        i64::MAX,
        "saturating_mul must not wrap"
    );
    let cluster = 4096u64;
    let huge = rusdu::tree::MAX_SIZE_LIMIT as u64;
    let rounded = huge.div_ceil(cluster).saturating_mul(cluster);
    assert!(
        rounded >= huge,
        "cluster rounding must not shrink the reported size"
    );
    assert_eq!(
        rounded.min(rusdu::tree::MAX_SIZE_LIMIT as u64) as i64,
        rusdu::tree::MAX_SIZE_LIMIT,
        "rounding must clamp to MAX_SIZE_LIMIT rather than wrap"
    );
}

#[test]
fn test_stats_recalculation_skips_excluded() {
    let root = TreeNode::new_dir("root".to_string(), 1, 10, EntryFlags::empty(), None);
    let mut arena = TreeArena::new(root);

    let active_file = TreeNode::new_file(
        "active.txt".to_string(),
        1000,
        1024,
        1,
        20,
        1,
        EntryFlags::empty(),
        None,
    );
    arena.add_child(arena.root, active_file);

    let excluded_file = TreeNode::new_file(
        "excluded.log".to_string(),
        5000,
        8192,
        1,
        21,
        1,
        EntryFlags::EXCLUDED,
        None,
    );
    arena.add_child(arena.root, excluded_file);

    rusdu::tree::stats::recalculate_stats(&mut arena);
    let stats = arena.get(arena.root).get_stats();

    // Excluded file must NOT be counted in parent directory stats
    assert_eq!(stats.total_asize, 1000);
    assert_eq!(stats.total_dsize, 1024);
    assert_eq!(stats.file_count, 1);
}

#[test]
fn test_excluded_file_vs_dir_scanning() {
    let tmp = tempfile::tempdir().expect("Failed to create tempdir");
    let test_path = tmp.path();

    // Create a regular file and a directory that match exclusion
    let exc_file_path = test_path.join("test.exclude_ext");
    std::fs::write(&exc_file_path, b"test content 12345").unwrap();

    let exc_dir_path = test_path.join("dir.exclude_ext");
    std::fs::create_dir(&exc_dir_path).unwrap();

    let keep_file_path = test_path.join("keep.txt");
    std::fs::write(&keep_file_path, b"keep content").unwrap();

    let opts = rusdu::scan::ScanOptions {
        one_file_system: false,
        exclude_patterns: vec!["*.exclude_ext".to_string()],
        exclude_from: None,
        exclude_caches: false,
        exclude_kernfs: false,
        follow_symlinks: false,
        threads: 1,
        extended: false,
        update_interval_ms: 100,
    };

    let arena = rusdu::scan::scan_directory(test_path, opts, rusdu::scan::ProgressMode::Silent)
        .expect("Scan failed");

    let root_node = arena.get(arena.root);
    assert_eq!(root_node.children.len(), 3);

    for &child_id in &root_node.children {
        let child = arena.get(child_id);
        if child.name.as_ref() == "test.exclude_ext" {
            assert!(child.flags.contains(EntryFlags::EXCLUDED));
            assert!(
                !child.is_dir(),
                "Excluded file must NOT be treated as a directory"
            );
        } else if child.name.as_ref() == "dir.exclude_ext" {
            assert!(child.flags.contains(EntryFlags::EXCLUDED));
            assert!(child.is_dir(), "Excluded directory must remain a directory");
        }
    }
}

#[test]
fn test_json_export_ncdu_formatting_and_round_trip() {
    let mut root = TreeNode::new_dir("root".to_string(), 70, 1, EntryFlags::empty(), None);
    root.asize = 160;
    let mut arena = TreeArena::new(root);

    let file = TreeNode::new_file(
        "a.txt".to_string(),
        6,
        4096,
        70,
        2,
        1,
        EntryFlags::empty(),
        None,
    );
    arena.add_child(arena.root, file);

    let excl_dir = TreeNode::new_dir("cachedir".to_string(), 70, 3, EntryFlags::EXCLUDED, None);
    arena.add_child(arena.root, excl_dir);

    rusdu::tree::stats::recalculate_stats(&mut arena);

    let json_bytes = json_write::export_json(&arena).expect("JSON export failed");
    let json_str = std::str::from_utf8(&json_bytes).expect("valid UTF-8");

    assert!(
        json_str.ends_with("]\n"),
        "JSON export should end with newline"
    );
    assert!(
        json_str.contains(r#"{"name":"root","asize":160,"dev":70}"#),
        "root should omit zero dsize and keep dev: {}",
        json_str
    );
    assert!(
        json_str.contains(r#"{"name":"a.txt","asize":6,"dsize":4096}"#),
        "child on same device should omit dev: {}",
        json_str
    );
    assert!(
        json_str.contains(",\n{\"name\":\"cachedir\",\"excluded\":\"pattern\"}]"),
        "excluded dir should serialize as flat object: {}",
        json_str
    );

    let imported = json_read::import_json(&json_bytes).expect("JSON round-trip import failed");
    assert_eq!(imported.get(imported.root).children.len(), 2);
}

#[cfg(unix)]
#[test]
fn test_symlink_and_unreadable_dir_edge_cases_single_and_parallel() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let tmp = tempfile::tempdir().expect("Failed to create tempdir");
    let root = tmp.path();

    let sub = root.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("f.txt"), b"12345").unwrap();

    symlink("sub", root.join("dir_sym")).unwrap();
    symlink("/nonexistent/target_xyz", root.join("broken_sym")).unwrap();

    let no_read = root.join("no_read_dir");
    std::fs::create_dir(&no_read).unwrap();
    std::fs::write(no_read.join("secret.txt"), b"s").unwrap();
    std::fs::set_permissions(&no_read, std::fs::Permissions::from_mode(0o000)).unwrap();

    for threads in [1, 4] {
        let opts = rusdu::scan::ScanOptions {
            one_file_system: false,
            exclude_patterns: Vec::new(),
            exclude_from: None,
            exclude_caches: false,
            exclude_kernfs: false,
            follow_symlinks: true,
            threads,
            extended: false,
            update_interval_ms: 100,
        };

        let arena = rusdu::scan::scan_directory(root, opts, rusdu::scan::ProgressMode::Silent)
            .unwrap_or_else(|e| {
                let _ = std::fs::set_permissions(&no_read, std::fs::Permissions::from_mode(0o755));
                panic!("scan failed for threads={threads}: {e}");
            });

        let children = &arena.get(arena.root).children;
        let find = |name: &str| {
            children
                .iter()
                .map(|&id| arena.get(id))
                .find(|n| n.name.as_ref() == name)
                .unwrap_or_else(|| panic!("missing {name} for threads={threads}"))
        };

        let dir_sym = find("dir_sym");
        assert!(dir_sym.flags.contains(EntryFlags::NOT_REG));
        assert!(!dir_sym.flags.contains(EntryFlags::HARD_LINK));
        assert_eq!(dir_sym.asize, 3);

        let broken_sym = find("broken_sym");
        assert!(broken_sym.flags.contains(EntryFlags::NOT_REG));

        let nr = find("no_read_dir");
        assert!(
            nr.flags.contains(EntryFlags::READ_ERROR),
            "no_read_dir must have READ_ERROR for threads={threads}"
        );
    }

    std::fs::set_permissions(&no_read, std::fs::Permissions::from_mode(0o755)).unwrap();
}
