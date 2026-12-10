use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub struct Filter {
    exclude_patterns: GlobSet,
    exclude_caches: bool,
    exclude_kernfs: bool,
}

impl Filter {
    pub fn new(
        exclude_strs: &[String],
        exclude_from: Option<&Path>,
        exclude_caches: bool,
        exclude_kernfs: bool,
    ) -> Result<Self> {
        let mut builder = GlobSetBuilder::new();

        // Compile CLI patterns. Invalid globs used to be dropped with
        // `if let Ok(..)`, so a typo silently excluded nothing. Report it.
        for pat_str in exclude_strs {
            let glob = Glob::new(pat_str)
                .with_context(|| format!("invalid exclude pattern: {pat_str:?}"))?;
            builder.add(glob);
        }

        // Compile patterns from file
        if let Some(file_path) = exclude_from {
            match File::open(file_path) {
                Ok(file) => {
                    let reader = std::io::BufReader::new(file);
                    for line in std::io::BufRead::lines(reader) {
                        // A single non-UTF-8 byte in an `-X` pattern file used
                        // to abort the entire scan via `?`. Skip it instead.
                        let line = match line {
                            Ok(l) => l,
                            Err(err) => {
                                eprintln!(
                                    "Warning: skipping undecodable line in {}: {}",
                                    file_path.display(),
                                    err
                                );
                                break;
                            }
                        };
                        let trimmed = line.trim();
                        if !trimmed.is_empty() && !trimmed.starts_with('#') {
                            match Glob::new(trimmed) {
                                Ok(glob) => {
                                    builder.add(glob);
                                }
                                Err(err) => {
                                    eprintln!(
                                        "Warning: invalid exclude pattern {trimmed:?}: {err}"
                                    );
                                }
                            }
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }

        // Propagate the error: a failed `build()` used to fall back to an empty
        // GlobSet, silently discarding every exclusion for the whole run.
        let exclude_patterns = builder
            .build()
            .context("failed to compile exclude patterns")?;

        Ok(Self {
            exclude_patterns,
            exclude_caches,
            exclude_kernfs,
        })
    }

    pub fn is_kernfs_path(&self, path: &Path) -> bool {
        if !self.exclude_kernfs {
            return false;
        }

        #[cfg(target_os = "linux")]
        {
            if is_linux_kernfs_mount(path) {
                return true;
            }
        }

        if let Some(path_str) = path.to_str() {
            let kernfs_prefixes = &[
                "/proc",
                "/sys",
                "/sys/fs",
                "/dev/pts",
                "/sys/kernel/debug",
                "/sys/fs/cgroup",
                "/sys/fs/bpf",
            ];
            for prefix in kernfs_prefixes {
                if path_str == *prefix
                    || path_str
                        .strip_prefix(prefix)
                        .is_some_and(|rest| rest.starts_with('/'))
                {
                    return true;
                }
            }
        }
        false
    }

    pub fn is_glob_match(&self, path: &Path) -> bool {
        self.is_glob_match_relative(path, None)
    }

    /// Test `path` against the exclusion patterns.
    ///
    /// Patterns are matched against the base name, the full path, and -- when
    /// `root` is supplied -- the path relative to the scan root. globset
    /// anchors patterns, so without the relative form a multi-component pattern
    /// like `src/main.rs` never matched and `-X` files (which conventionally
    /// hold root-relative paths) silently did nothing.
    pub fn is_glob_match_relative(&self, path: &Path, root: Option<&Path>) -> bool {
        if self.exclude_patterns.is_empty() {
            return false;
        }
        if let Some(file_name) = path.file_name() {
            if self.exclude_patterns.is_match(file_name) {
                return true;
            }
        }
        if let Some(root) = root {
            if let Ok(rel) = path.strip_prefix(root) {
                if self.exclude_patterns.is_match(rel) {
                    return true;
                }
                if let Some(rel_str) = rel.to_str() {
                    // Also try forward slashes so one pattern file works on
                    // Windows regardless of native separator.
                    if rel_str.contains('\\') {
                        let unix = rel_str.replace('\\', "/");
                        if self.exclude_patterns.is_match(unix.as_str()) {
                            return true;
                        }
                    }
                }
            }
        }
        self.exclude_patterns.is_match(path)
    }

    pub fn should_exclude_path(&self, path: &Path) -> bool {
        self.is_glob_match(path) || self.is_kernfs_path(path)
    }

    pub fn verify_cachedir_tag(&self, tag_file_path: &Path) -> bool {
        if !self.exclude_caches {
            return false;
        }

        // Check if tag file signature is correct: Signature: 8a477f597d28d172789f06886806bc55
        if let Ok(mut file) = File::open(tag_file_path) {
            let mut buf = [0u8; 43];
            if file.read_exact(&mut buf).is_ok() {
                if let Ok(contents) = std::str::from_utf8(&buf) {
                    return contents.starts_with("Signature: 8a477f597d28d172789f06886806bc55");
                }
            }
        }

        false
    }

    pub fn has_cachedir_tag(&self, dir_path: &Path) -> bool {
        if !self.exclude_caches {
            return false;
        }

        let tag_file_path = dir_path.join("CACHEDIR.TAG");
        if !tag_file_path.exists() {
            return false;
        }

        self.verify_cachedir_tag(&tag_file_path)
    }
}

#[cfg(target_os = "linux")]
fn is_linux_kernfs_mount(path: &Path) -> bool {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static MOUNTS: OnceLock<Vec<(PathBuf, bool)>> = OnceLock::new();
    let mounts = MOUNTS.get_or_init(|| {
        let contents = std::fs::read_to_string("/proc/self/mounts")
            .or_else(|_| std::fs::read_to_string("/proc/mounts"))
            .unwrap_or_default();
        parse_proc_mounts(&contents)
    });

    let abs = if path.is_absolute() {
        std::borrow::Cow::Borrowed(path)
    } else if let Ok(p) = std::path::absolute(path) {
        std::borrow::Cow::Owned(p)
    } else {
        return false;
    };

    is_kernfs_in_mounts(mounts, &abs)
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_mounts(contents: &str) -> Vec<(std::path::PathBuf, bool)> {
    let mut entries = Vec::new();
    for line in contents.lines() {
        let mut parts = line.split_whitespace();
        let (_dev, Some(raw_mp), Some(fstype)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let mp = unescape_proc_mount_path(raw_mp);
        let is_kernfs = matches!(
            fstype,
            "proc"
                | "sysfs"
                | "devpts"
                | "cgroup"
                | "cgroup2"
                | "securityfs"
                | "debugfs"
                | "tracefs"
                | "bpf"
                | "ramfs"
        );
        entries.push((std::path::PathBuf::from(mp), is_kernfs));
    }
    // Longest mount point first so nested mounts shadow parent mounts.
    entries.sort_by_key(|a| std::cmp::Reverse(a.0.as_os_str().len()));
    entries
}

#[cfg(any(target_os = "linux", test))]
fn is_kernfs_in_mounts(mounts: &[(std::path::PathBuf, bool)], abs_path: &Path) -> bool {
    mounts
        .iter()
        .find(|(mp, _)| abs_path.starts_with(mp))
        .is_some_and(|(_, is_kernfs)| *is_kernfs)
}

#[cfg(any(target_os = "linux", test))]
fn unescape_proc_mount_path(raw: &str) -> String {
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_glob_exclusions() -> Result<()> {
        let patterns = vec!["*.tmp".to_string(), "node_modules".to_string()];
        let filter = Filter::new(&patterns, None, false, false)?;

        assert!(filter.should_exclude_path(Path::new("test.tmp")));
        assert!(filter.should_exclude_path(Path::new("node_modules")));
        assert!(!filter.should_exclude_path(Path::new("main.rs")));
        Ok(())
    }

    #[test]
    fn test_kernfs_exclusions() -> Result<()> {
        let filter = Filter::new(&[], None, false, true)?;

        assert!(filter.should_exclude_path(Path::new("/proc/cpuinfo")));
        assert!(filter.should_exclude_path(Path::new("/sys/class")));
        assert!(!filter.should_exclude_path(Path::new("/home/user/doc")));
        Ok(())
    }

    #[test]
    fn test_verify_cachedir_tag() -> Result<()> {
        let filter = Filter::new(&[], None, true, false)?;

        let temp_dir = std::env::temp_dir();
        let valid_path = temp_dir.join("test_valid_cachedir.tag");
        {
            let mut file = File::create(&valid_path)?;
            write!(
                file,
                "Signature: 8a477f597d28d172789f06886806bc55\nHeader info"
            )?;
        }
        assert!(filter.verify_cachedir_tag(&valid_path));
        let _ = std::fs::remove_file(&valid_path);

        let invalid_path = temp_dir.join("test_invalid_cachedir.tag");
        {
            let mut file = File::create(&invalid_path)?;
            write!(file, "Invalid signature header")?;
        }
        assert!(!filter.verify_cachedir_tag(&invalid_path));
        let _ = std::fs::remove_file(&invalid_path);

        Ok(())
    }

    #[test]
    fn test_proc_mounts_parsing_and_longest_prefix_match() {
        let sample = "\
/dev/sda1 / ext4 rw,relatime 0 0
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
sysfs /sys sysfs rw,nosuid,nodev,noexec,relatime 0 0
cgroup2 /sys/fs/cgroup cgroup2 rw,nosuid,nodev,noexec,relatime 0 0
/dev/sdb1 /mnt/my\\040drive ext4 rw 0 0
";
        let mounts = parse_proc_mounts(sample);
        assert!(is_kernfs_in_mounts(&mounts, Path::new("/proc/cpuinfo")));
        assert!(is_kernfs_in_mounts(&mounts, Path::new("/sys/class/net")));
        assert!(is_kernfs_in_mounts(
            &mounts,
            Path::new("/sys/fs/cgroup/user.slice")
        ));
        assert!(!is_kernfs_in_mounts(&mounts, Path::new("/home/user")));
        assert!(!is_kernfs_in_mounts(
            &mounts,
            Path::new("/mnt/my drive/file.txt")
        ));
    }
}
