//! What fills a drive, as a tree small enough to keep in memory while the window is open.
//! Pure: the walk itself lives in `sys::scan`; this folds, ranks and lays out.

use super::treemap::Rect;

/// Folders smaller than this fold into their parent's "small files": they could never be seen
/// on a drive-sized map, and dropping them keeps a full C: scan to a few MB of memory.
pub const MIN_DIR: u64 = 1 << 20;
/// Files at least this big keep their own block; the rest are counted, not listed.
pub const MIN_FILE: u64 = 16 << 20;
/// Blocks drawn for one folder before the rest merge into one "more" block.
pub const MAX_BLOCKS: usize = 48;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dir {
    pub name: Box<str>,
    /// Bytes in this folder and everything under it.
    pub size: u64,
    /// Files in this folder and everything under it.
    pub files: u64,
    pub dirs: Vec<Dir>,
    pub big_files: Vec<(Box<str>, u64)>,
    /// Small files, plus folders too small to keep.
    pub loose: u64,
    pub loose_files: u64,
    /// Folders that could not be read (no access).
    pub denied: u32,
}

impl Dir {
    pub fn new(name: &str) -> Dir {
        Dir {
            name: name.into(),
            ..Dir::default()
        }
    }

    /// Count one file found directly in this folder.
    pub fn add_file(&mut self, name: &str, bytes: u64) {
        if bytes >= MIN_FILE {
            self.big_files.push((name.into(), bytes));
        } else {
            self.loose += bytes;
            self.loose_files += 1;
        }
    }

    /// Call once every child is in: totals up, folds the small folders, ranks the rest.
    pub fn finish(&mut self) {
        let mut kept = Vec::with_capacity(self.dirs.len());
        for d in std::mem::take(&mut self.dirs) {
            if d.size < MIN_DIR {
                self.loose += d.size;
                self.loose_files += d.files;
                self.denied += d.denied;
            } else {
                kept.push(d);
            }
        }
        kept.sort_by_key(|a| std::cmp::Reverse(a.size));
        self.big_files.sort_by_key(|a| std::cmp::Reverse(a.1));
        self.dirs = kept;
        self.size = self.loose
            + self.big_files.iter().map(|f| f.1).sum::<u64>()
            + self.dirs.iter().map(|d| d.size).sum::<u64>();
        self.files = self.loose_files
            + self.big_files.len() as u64
            + self.dirs.iter().map(|d| d.files).sum::<u64>();
    }

    /// The folder at `path` (child indices from here), if it is still there.
    pub fn at(&self, path: &[usize]) -> Option<&Dir> {
        let mut d = self;
        for &i in path {
            d = d.dirs.get(i)?;
        }
        Some(d)
    }
}

/// Folders that are almost all one subfolder (Users holding only your profile) say nothing on
/// their own: follow such chains down. Returns the child indices walked and the folder reached.
pub fn through_single(d: &Dir) -> (Vec<usize>, &Dir) {
    let mut path = Vec::new();
    let mut cur = d;
    while let Some(first) = cur.dirs.first() {
        if cur.size == 0 || first.size * 10 < cur.size * 9 || first.dirs.is_empty() {
            break;
        }
        path.push(0);
        cur = first;
    }
    (path, cur)
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    /// Index into `dirs`: can be opened.
    Dir(usize),
    File,
    /// Small files and folders, counted together.
    Loose,
    /// Many small blocks merged so the map stays readable.
    More,
    /// Used space the scan could not see: system files, other users, no access.
    System,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub label: String,
    pub bytes: u64,
    pub kind: BlockKind,
}

/// The blocks for one folder, biggest first. `system` is added as its own block (the drive
/// level passes the used space the scan could not account for).
pub fn blocks(d: &Dir, system: u64) -> Vec<Block> {
    let mut out: Vec<Block> = d
        .dirs
        .iter()
        .enumerate()
        .map(|(i, c)| Block {
            label: c.name.to_string(),
            bytes: c.size,
            kind: BlockKind::Dir(i),
        })
        .chain(d.big_files.iter().map(|(n, b)| Block {
            label: n.to_string(),
            bytes: *b,
            kind: BlockKind::File,
        }))
        .collect();
    if d.loose > 0 {
        out.push(Block {
            label: format!("{} small files", group_digits(d.loose_files)),
            bytes: d.loose,
            kind: BlockKind::Loose,
        });
    }
    if system > 0 {
        out.push(Block {
            label: "System files".into(),
            bytes: system,
            kind: BlockKind::System,
        });
    }
    out.retain(|b| b.bytes > 0);
    out.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    // anything under 0.3% of the folder is a sliver on screen: merge the tail
    let total: u64 = out.iter().map(|b| b.bytes).sum();
    let tiny = total / 330;
    let cut = out
        .iter()
        .position(|b| b.bytes < tiny)
        .unwrap_or(out.len())
        .min(MAX_BLOCKS);
    if out.len() - cut > 1 {
        let rest: Vec<Block> = out.split_off(cut);
        out.push(Block {
            label: format!("{} more", rest.len()),
            bytes: rest.iter().map(|b| b.bytes).sum(),
            kind: BlockKind::More,
        });
    }
    out
}

/// Used space at the top left, free space wrapping it as an L. The used block keeps the
/// container's shape, so its area is exactly `used` of the whole.
pub fn used_area(area: Rect, used: f64) -> Rect {
    let s = used.clamp(0.0, 1.0).sqrt() as f32;
    Rect {
        x: area.x,
        y: area.y,
        w: area.w * s,
        h: area.h * s,
    }
}

/// 1234567 as "1,234,567".
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Bytes the way File Explorer shows them (1 GB = 1024^3 bytes), one decimal.
pub fn fmt_bytes(b: u64) -> String {
    const K: f64 = 1024.0;
    let b = b as f64;
    if b >= K * K * K * K {
        format!("{:.1} TB", b / (K * K * K * K))
    } else if b >= K * K * K {
        format!("{:.1} GB", b / (K * K * K))
    } else if b >= K * K {
        format!("{:.0} MB", b / (K * K))
    } else if b >= K {
        format!("{:.0} KB", b / K)
    } else {
        format!("{b:.0} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    fn dir(name: &str, files: &[u64], dirs: Vec<Dir>) -> Dir {
        let mut d = Dir::new(name);
        for (i, f) in files.iter().enumerate() {
            d.add_file(&format!("f{i}"), *f);
        }
        d.dirs = dirs;
        d.finish();
        d
    }

    #[test]
    fn small_folders_fold_into_their_parent() {
        let tiny = dir("cache", &[100_000, 200_000], vec![]);
        let big = dir("game", &[900 * MB], vec![]);
        let root = dir("C:", &[5 * MB], vec![tiny, big]);
        assert_eq!(root.dirs.len(), 1, "the 300 KB folder should fold");
        assert_eq!(root.dirs[0].name.as_ref(), "game");
        assert_eq!(root.size, 900 * MB + 5 * MB + 300_000);
        assert_eq!(root.files, 4);
        assert_eq!(root.loose, 5 * MB + 300_000);
    }

    #[test]
    fn big_files_keep_their_own_block() {
        let d = dir("Videos", &[40 * MB, 2 * MB, 3 * MB], vec![]);
        let b = blocks(&d, 0);
        assert_eq!(b[0].kind, BlockKind::File);
        assert_eq!(b[0].bytes, 40 * MB);
        assert_eq!(b[1].kind, BlockKind::Loose);
        assert_eq!(b[1].label, "2 small files");
    }

    #[test]
    fn slivers_merge_into_one_more_block() {
        let mut kids = vec![dir("big", &[1000 * MB], vec![])];
        for i in 0..10 {
            kids.push(dir(&format!("s{i}"), &[MB + i], vec![]));
        }
        let d = dir("root", &[], kids);
        let b = blocks(&d, 0);
        assert_eq!(b.len(), 2, "{b:?}");
        assert_eq!(b[1].kind, BlockKind::More);
        assert_eq!(b[1].label, "10 more");
        assert_eq!(b.iter().map(|x| x.bytes).sum::<u64>(), d.size);
    }

    #[test]
    fn system_space_is_its_own_block() {
        let d = dir("C:", &[50 * MB], vec![]);
        let b = blocks(&d, 30 * MB);
        assert!(
            b.iter()
                .any(|x| x.kind == BlockKind::System && x.bytes == 30 * MB)
        );
    }

    #[test]
    fn used_block_area_matches_the_used_share() {
        let area = Rect {
            x: 0.0,
            y: 0.0,
            w: 800.0,
            h: 500.0,
        };
        let u = used_area(area, 0.57);
        assert!((u.w * u.h / (800.0 * 500.0) - 0.57).abs() < 0.001);
        assert!(
            (u.w / u.h - 1.6).abs() < 0.001,
            "keeps the container's shape"
        );
        assert_eq!(used_area(area, 1.0), area);
    }

    #[test]
    fn paths_find_nested_folders() {
        let inner = dir("Projects", &[2 * MB], vec![]);
        let users = dir("Users", &[], vec![inner]);
        let root = dir("C:", &[], vec![users]);
        assert_eq!(root.at(&[0, 0]).unwrap().name.as_ref(), "Projects");
        assert!(root.at(&[3]).is_none());
    }

    #[test]
    fn sizes_read_like_explorer() {
        assert_eq!(fmt_bytes(412 * 1024 * 1024 * 1024), "412.0 GB");
        assert_eq!(fmt_bytes(31 * MB + MB / 2), "32 MB");
        assert_eq!(group_digits(1204), "1,204");
        assert_eq!(group_digits(12), "12");
    }

    #[test]
    fn single_child_chains_are_followed() {
        let code = dir("code", &[300 * MB], vec![]);
        let games = dir("games", &[200 * MB], vec![]);
        let me = dir("me", &[], vec![code, games]);
        let users = dir("Users", &[MB / 2], vec![me]);
        let (path, d) = through_single(&users);
        assert_eq!(path, vec![0]);
        assert_eq!(d.name.as_ref(), "me");
        // a folder with two real halves is shown as it is
        let (path, d) = through_single(d);
        assert!(path.is_empty());
        assert_eq!(d.name.as_ref(), "me");
    }
}
