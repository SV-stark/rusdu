use crate::tree::{EntryFlags, NodeId, TreeArena};
use anyhow::{Result, anyhow};
use rustc_hash::FxHashMap;

struct DecompressedBlock {
    data: Vec<u8>,
}

pub fn export_bin(arena: &TreeArena, block_size_kb: usize, compress_level: i32) -> Result<Vec<u8>> {
    let owned = arena.clone();
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || export_bin_inner(&owned, block_size_kb, compress_level))
        .map_err(|e| anyhow!("failed to spawn binary export thread: {}", e))?
        .join()
        .map_err(|_| anyhow!("binary export panicked"))?
}

fn export_bin_inner(
    arena: &TreeArena,
    block_size_kb: usize,
    compress_level: i32,
) -> Result<Vec<u8>> {
    let mut file_bytes = Vec::new();

    // 1. Write File Signature: "\xbfncduEX1"
    file_bytes.extend_from_slice(b"\xbfncduEX1");

    // Target block size in bytes (clamped to max 15.8 MiB to safely fit 24-bit pointer limits)
    let target_block_bytes = if block_size_kb == 0 {
        64 * 1024
    } else {
        (block_size_kb * 1024).clamp(32 * 1024, 0x00F0_0000)
    };

    let mut blocks: Vec<DecompressedBlock> = vec![DecompressedBlock { data: Vec::new() }];

    // Map each node to its (block_num, offset_in_decompressed_block)
    let mut node_offsets: FxHashMap<NodeId, (u32, usize)> = FxHashMap::default();

    // Perform post-order depth-first traversal (children before parent)
    let root_id = arena.root;
    serialize_item_postorder(
        arena,
        root_id,
        None,
        None,
        target_block_bytes,
        &mut blocks,
        &mut node_offsets,
    )?;

    let mut index_content = Vec::new();

    // Compress and write each Data Block (Type 0)
    for (block_idx, block) in blocks.iter().enumerate() {
        if block.data.len() > 0x00FF_FFFF {
            return Err(anyhow!(
                "Decompressed block size exceeds 16 MiB limit: {} bytes",
                block.data.len()
            ));
        }

        let compressed_data = zstd::bulk::compress(&block.data, compress_level)?;

        // Block payload = 4 bytes block_num + compressed_data
        let mut data_payload = Vec::with_capacity(4 + compressed_data.len());
        data_payload.extend_from_slice(&(block_idx as u32).to_be_bytes());
        data_payload.extend_from_slice(&compressed_data);

        // Block length = TypeLen header (4 bytes) + data_payload + TypeLen footer (4 bytes)
        let block_len = 4 + data_payload.len() as u32 + 4;
        if block_len > 0x00FF_FFFF {
            return Err(anyhow!(
                "Compressed block size exceeds 24-bit pointer limit: {} bytes",
                block_len
            ));
        }

        let typelen = block_len; // Type 0 (high 4 bits 0x0)
        let typelen_bytes = typelen.to_be_bytes();

        let file_offset = file_bytes.len() as u64;

        file_bytes.extend_from_slice(&typelen_bytes);
        file_bytes.extend_from_slice(&data_payload);
        file_bytes.extend_from_slice(&typelen_bytes);

        // Record 8-byte pointer in index table
        let pointer = (file_offset << 24) | (block_len as u64 & 0xFFFFFF);
        index_content.extend_from_slice(&pointer.to_be_bytes());
    }

    // Root_itemref: final 8 bytes in index block pointing to root item
    let &(root_block, root_offset) = node_offsets
        .get(&root_id)
        .ok_or_else(|| anyhow!("Root offset missing"))?;
    let root_itemref = ((root_block as u64) << 24) | (root_offset as u64 & 0xFFFFFF);
    index_content.extend_from_slice(&root_itemref.to_be_bytes());

    // Write the Index Block (Type 1)
    let index_block_len = 4 + index_content.len() as u32 + 4;
    if index_block_len > 0x00FF_FFFF {
        return Err(anyhow!("Index block length exceeds 24-bit pointer limit"));
    }
    let index_typelen = (1u32 << 28) | (index_block_len & 0x0FFFFFFF);
    let index_typelen_bytes = index_typelen.to_be_bytes();

    file_bytes.extend_from_slice(&index_typelen_bytes);
    file_bytes.extend_from_slice(&index_content);
    file_bytes.extend_from_slice(&index_typelen_bytes);

    Ok(file_bytes)
}

fn itemref_rel_or_abs(
    target_block: u32,
    target_offset: usize,
    cur_block: u32,
    cur_offset: usize,
) -> i64 {
    if target_block == cur_block {
        (target_offset as i64) - (cur_offset as i64)
    } else {
        let abs_ref = ((target_block as u64) << 24) | (target_offset as u64 & 0xFFFFFF);
        abs_ref as i64
    }
}

fn serialize_item_postorder(
    arena: &TreeArena,
    node_id: NodeId,
    prev_sibling_id: Option<NodeId>,
    parent_dev: Option<u64>,
    target_block_bytes: usize,
    blocks: &mut Vec<DecompressedBlock>,
    node_offsets: &mut FxHashMap<NodeId, (u32, usize)>,
) -> Result<()> {
    let node = arena.get(node_id);

    // Determine ncdu 2.x item type code:
    // 0 = dir, 1 = file, 2 = not-reg, 3 = hardlink, -1 = read-err, -2 = excluded, -3 = other-fs, -4 = kernfs
    let item_type = if node.flags.contains(EntryFlags::KERNFS) {
        -4i64
    } else if node.flags.contains(EntryFlags::OTHER_FS) {
        -3i64
    } else if node.flags.contains(EntryFlags::EXCLUDED) {
        -2i64
    } else if node.flags.contains(EntryFlags::READ_ERROR) && !node.is_dir() {
        -1i64
    } else if node.is_dir() {
        0i64
    } else if node.flags.contains(EntryFlags::NOT_REG) {
        2i64
    } else if node.flags.contains(EntryFlags::HARD_LINK) || node.nlink > 1 {
        3i64
    } else {
        1i64
    };

    // Serialize children first (post-order) for non-excluded directories
    if item_type == 0 {
        let next_parent_dev = if node.dev != 0 {
            Some(node.dev)
        } else {
            parent_dev
        };
        let mut prev_child = None;
        for &child_id in &node.children {
            serialize_item_postorder(
                arena,
                child_id,
                prev_child,
                next_parent_dev,
                target_block_bytes,
                blocks,
                node_offsets,
            )?;
            prev_child = Some(child_id);
        }
    }

    // Check if the current block has reached target size
    if blocks.last().unwrap().data.len() >= target_block_bytes {
        blocks.push(DecompressedBlock { data: Vec::new() });
    }

    let block_idx = blocks.len() - 1;
    let offset = blocks[block_idx].data.len();
    node_offsets.insert(node_id, (block_idx as u32, offset));

    let mut fields = Vec::new();

    // 0: type
    fields.push((0u8, CborValue::Int(item_type)));

    // 1: name (CBOR byte string in ncduEX1)
    fields.push((1u8, CborValue::Bytes(node.name.as_bytes())));

    // 2: prev (relative Itemref if same block, or absolute if different block)
    if let Some(prev_id) = prev_sibling_id {
        if let Some(&(prev_block, prev_offset)) = node_offsets.get(&prev_id) {
            let rel_or_abs = itemref_rel_or_abs(prev_block, prev_offset, block_idx as u32, offset);
            fields.push((2u8, CborValue::Int(rel_or_abs)));
        }
    }

    if item_type > -2 {
        // 3: asize
        fields.push((3u8, CborValue::Int(node.asize)));

        // 4: dsize
        fields.push((4u8, CborValue::Int(node.dsize)));

        // 5: dev (only on root or mountpoint boundary)
        if node.dev != 0 && parent_dev != Some(node.dev) {
            fields.push((5u8, CborValue::Int(node.dev as i64)));
        }

        // 6: rderr (true = error on dir itself, false = error in subtree)
        if node.flags.contains(EntryFlags::READ_ERROR) {
            fields.push((6u8, CborValue::Bool(true)));
        } else if node.flags.contains(EntryFlags::SUB_ERROR) {
            fields.push((6u8, CborValue::Bool(false)));
        }

        if item_type == 0 {
            let stats = node.get_stats();
            // 7: cumasize
            fields.push((7u8, CborValue::Int(stats.total_asize)));
            // 8: cumdsize
            fields.push((8u8, CborValue::Int(stats.total_dsize)));

            // 9: shrasize & 10: shrdsize
            if stats.shared_size > 0 {
                fields.push((9u8, CborValue::Int(stats.shared_size)));
                fields.push((10u8, CborValue::Int(stats.shared_size)));
            }

            // 11: items
            fields.push((11u8, CborValue::Int(stats.item_count as i64)));

            // 12: sub (pointer to LAST child)
            if let Some(&last_child_id) = node.children.last() {
                if let Some(&(child_block, child_offset)) = node_offsets.get(&last_child_id) {
                    let sub_ref =
                        itemref_rel_or_abs(child_block, child_offset, block_idx as u32, offset);
                    fields.push((12u8, CborValue::Int(sub_ref)));
                }
            }
        }

        // 13: ino & 14: nlink (only for type 3 hard-link candidates or when nlink > 1)
        if item_type == 3 || node.nlink > 1 {
            if node.ino != 0 {
                fields.push((13u8, CborValue::Int(node.ino as i64)));
            }
            if node.nlink > 1 {
                fields.push((14u8, CborValue::Int(node.nlink as i64)));
            }
        }

        if let Some(ref ext) = node.extended {
            // 15: uid
            fields.push((15u8, CborValue::Int(ext.uid as i64)));
            // 16: gid
            fields.push((16u8, CborValue::Int(ext.gid as i64)));
            // 17: mode
            fields.push((17u8, CborValue::Int(ext.mode as i64)));
            // 18: mtime
            fields.push((18u8, CborValue::Int(ext.mtime)));
        }
    }

    let buf = &mut blocks[block_idx].data;

    // Write indefinite-length CBOR Map Header (0xbf) and break footer (0xff)
    buf.push(0xBF);
    for (k, v) in fields {
        if k <= 23 {
            buf.push(k);
        } else {
            buf.push(0x18);
            buf.push(k);
        }

        match v {
            CborValue::Int(val) => encode_cbor_int(buf, val),
            CborValue::Bytes(b) => encode_cbor_bytes(buf, b),
            CborValue::Bool(b) => buf.push(if b { 0xF5 } else { 0xF4 }),
        }
    }
    buf.push(0xFF);

    Ok(())
}

enum CborValue<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    Bool(bool),
}

fn encode_cbor_int(buf: &mut Vec<u8>, val: i64) {
    if val >= 0 {
        let u = val as u64;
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
        // In two's complement, -1 - val == !val for all negative integers,
        // which safely avoids signed overflow on i64::MIN.
        let u = (!val) as u64;
        if u < 24 {
            buf.push(0x20 | (u as u8));
        } else if u <= 0xff {
            buf.push(0x38);
            buf.push(u as u8);
        } else if u <= 0xffff {
            buf.push(0x39);
            buf.extend_from_slice(&(u as u16).to_be_bytes());
        } else if u <= 0xffffffff {
            buf.push(0x3a);
            buf.extend_from_slice(&(u as u32).to_be_bytes());
        } else {
            buf.push(0x3b);
            buf.extend_from_slice(&u.to_be_bytes());
        }
    }
}

fn encode_cbor_bytes(buf: &mut Vec<u8>, bytes: &[u8]) {
    let len = bytes.len() as u64;
    if len < 24 {
        buf.push(0x40 | (len as u8));
    } else if len <= 0xff {
        buf.push(0x58);
        buf.push(len as u8);
    } else if len <= 0xffff {
        buf.push(0x59);
        buf.extend_from_slice(&(len as u16).to_be_bytes());
    } else if len <= 0xffffffff {
        buf.push(0x5a);
        buf.extend_from_slice(&(len as u32).to_be_bytes());
    } else {
        buf.push(0x5b);
        buf.extend_from_slice(&len.to_be_bytes());
    }
    buf.extend_from_slice(bytes);
}
