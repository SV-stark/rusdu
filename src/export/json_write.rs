use crate::tree::{EntryFlags, NodeId, TreeArena};
use anyhow::Result;
use anyhow::anyhow;
use serde::Serialize;
use std::io::Write;

#[derive(Serialize)]
struct JsonFile<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    asize: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dsize: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dev: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ino: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nlink: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notreg: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    uid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mtime: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_error: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    excluded: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    othfs: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kernfs: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hlnkc: Option<bool>,
}

#[derive(Serialize)]
struct Metadata<'a> {
    progname: &'a str,
    progver: &'a str,
    timestamp: u64,
}

pub fn export_json(arena: &TreeArena) -> Result<Vec<u8>> {
    // `write_node` walks the tree per directory level, so deep trees need more
    // stack than the default main-thread stack provides.
    let owned = arena.clone();
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || export_json_inner(&owned))
        .map_err(|e| anyhow!("failed to spawn JSON export thread: {}", e))?
        .join()
        .map_err(|_| anyhow!("JSON export panicked"))?
}

fn export_json_inner(arena: &TreeArena) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let metadata = Metadata {
        progname: "rusdu",
        progver: env!("CARGO_PKG_VERSION"),
        timestamp: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };

    write!(out, "[1,2,")?;
    serde_json::to_writer(&mut out, &metadata)?;
    writeln!(out, ",")?;
    write_node(arena, arena.root, None, &mut out)?;
    writeln!(out, "]")?;

    Ok(out)
}

fn write_node(
    arena: &TreeArena,
    node_id: NodeId,
    parent_dev: Option<u64>,
    out: &mut Vec<u8>,
) -> Result<()> {
    let node = arena.get(node_id);

    let is_read_error = node.flags.contains(EntryFlags::READ_ERROR);
    let is_excluded = node.flags.contains(EntryFlags::EXCLUDED);
    let is_not_reg = node.flags.contains(EntryFlags::NOT_REG);
    let is_othfs = node.flags.contains(EntryFlags::OTHER_FS);
    let is_kernfs = node.flags.contains(EntryFlags::KERNFS);
    let is_hlnkc = node.flags.contains(EntryFlags::HARD_LINK);

    let excluded_str = if is_kernfs {
        Some("kernfs")
    } else if is_othfs {
        Some("otherfs")
    } else if is_excluded {
        Some("pattern")
    } else {
        None
    };

    if excluded_str.is_some() {
        let item = JsonFile {
            name: &node.name,
            asize: None,
            dsize: None,
            dev: None,
            ino: None,
            nlink: None,
            notreg: None,
            uid: None,
            gid: None,
            mode: None,
            mtime: None,
            read_error: None,
            excluded: excluded_str,
            othfs: None,
            kernfs: None,
            hlnkc: None,
        };
        serde_json::to_writer(&mut *out, &item)?;
        return Ok(());
    }

    let item = JsonFile {
        name: &node.name,
        asize: if node.asize > 0 {
            Some(node.asize)
        } else {
            None
        },
        dsize: if node.dsize > 0 {
            Some(node.dsize)
        } else {
            None
        },
        dev: if node.dev != 0 && parent_dev != Some(node.dev) {
            Some(node.dev)
        } else {
            None
        },
        ino: if node.nlink > 1 && node.ino != 0 {
            Some(node.ino)
        } else {
            None
        },
        nlink: if node.nlink > 1 {
            Some(node.nlink)
        } else {
            None
        },
        notreg: if is_not_reg { Some(true) } else { None },
        uid: node.extended.as_ref().map(|e| e.uid),
        gid: node.extended.as_ref().map(|e| e.gid),
        mode: node.extended.as_ref().map(|e| e.mode),
        mtime: node.extended.as_ref().map(|e| e.mtime),
        read_error: if is_read_error { Some(true) } else { None },
        excluded: None,
        othfs: if is_othfs { Some(true) } else { None },
        kernfs: if is_kernfs { Some(true) } else { None },
        hlnkc: if is_hlnkc { Some(true) } else { None },
    };

    if node.is_dir() {
        out.push(b'[');
        serde_json::to_writer(&mut *out, &item)?;
        let next_parent_dev = if node.dev != 0 {
            Some(node.dev)
        } else {
            parent_dev
        };
        for &child_id in &node.children {
            out.extend_from_slice(b",\n");
            write_node(arena, child_id, next_parent_dev, out)?;
        }
        out.push(b']');
    } else {
        serde_json::to_writer(&mut *out, &item)?;
    }

    Ok(())
}
