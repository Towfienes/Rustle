// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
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

    /// Names along `path`, so a place survives a rescan that reorders folders.
    pub fn names(&self, path: &[usize]) -> Vec<String> {
        let mut d = self;
        let mut out = Vec::with_capacity(path.len());
        for &i in path {
            let Some(c) = d.dirs.get(i) else { break };
            out.push(c.name.to_string());
            d = c;
        }
        out
    }

    /// Child indices for `names`, as deep as they still exist.
    pub fn find(&self, names: &[String]) -> Vec<usize> {
        let mut d = self;
        let mut out = Vec::with_capacity(names.len());
        for n in names {
            let Some(i) = d.dirs.iter().position(|c| *c.name == **n) else {
                break;
            };
            out.push(i);
            d = &d.dirs[i];
        }
        out
    }

    /// Take a deleted folder or big file out of the tree, fixing every total above it.
    /// `names` runs from here to the item. Returns the bytes taken out, if it was there.
    pub fn remove(&mut self, names: &[&str]) -> Option<u64> {
        let (last, parents) = names.split_last()?;
        let (bytes, files) = if parents.is_empty() {
            if let Some(i) = self.dirs.iter().position(|c| &*c.name == *last) {
                let d = self.dirs.remove(i);
                (d.size, d.files)
            } else {
                let i = self.big_files.iter().position(|f| &*f.0 == *last)?;
                (self.big_files.remove(i).1, 1)
            }
        } else {
            let i = self.dirs.iter().position(|c| &*c.name == parents[0])?;
            let child = &mut self.dirs[i];
            let before = child.files;
            let b = child.remove(&names[1..])?;
            let f = before - child.files;
            if child.size == 0 {
                self.dirs.remove(i);
            }
            (b, f)
        };
        self.size = self.size.saturating_sub(bytes);
        self.files = self.files.saturating_sub(files);
        Some(bytes)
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

/// One level up from `path`, skipping folders that were only passed through on the way down
/// (a folder that is almost all one child always opens straight into it).
pub fn up(root: &Dir, path: &[usize]) -> Vec<usize> {
    let mut p = path.to_vec();
    p.pop();
    while let Some(d) = root.at(&p)
        && !p.is_empty()
        && !through_single(d).0.is_empty()
    {
        p.pop();
    }
    p
}

/// A saved scan: the tree, which drive and when, so Disk opens at once next time.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub drive: String,
    /// Unix seconds.
    pub scanned_at: u64,
    pub took: f32,
    pub root: Dir,
}

const MAGIC: &[u8; 4] = b"RSD1";

fn put_u(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn put_s(out: &mut Vec<u8>, s: &str) {
    put_u(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn put_dir(out: &mut Vec<u8>, d: &Dir) {
    put_s(out, &d.name);
    put_u(out, d.size);
    put_u(out, d.files);
    put_u(out, d.loose);
    put_u(out, d.loose_files);
    put_u(out, d.denied as u64);
    put_u(out, d.big_files.len() as u64);
    for (n, b) in &d.big_files {
        put_s(out, n);
        put_u(out, *b);
    }
    put_u(out, d.dirs.len() as u64);
    for c in &d.dirs {
        put_dir(out, c);
    }
}

/// Compact bytes for a snapshot: varints and strings, a few MB for a full C:.
pub fn encode(s: &Snapshot) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 << 20);
    out.extend_from_slice(MAGIC);
    put_s(&mut out, &s.drive);
    put_u(&mut out, s.scanned_at);
    put_u(&mut out, (s.took * 1000.0) as u64);
    put_dir(&mut out, &s.root);
    out
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn u(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.b.get(self.i)?;
            self.i += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn s(&mut self) -> Option<String> {
        let n = usize::try_from(self.u()?).ok()?;
        let end = self.i.checked_add(n)?;
        let s = std::str::from_utf8(self.b.get(self.i..end)?).ok()?;
        self.i = end;
        Some(s.to_string())
    }

    /// Counts are bounded by the bytes left, so a damaged file cannot ask for huge vectors.
    fn count(&mut self) -> Option<usize> {
        let n = usize::try_from(self.u()?).ok()?;
        (n <= self.b.len() - self.i).then_some(n)
    }

    fn dir(&mut self, depth: u32) -> Option<Dir> {
        if depth > 512 {
            return None;
        }
        let mut d = Dir::new(&self.s()?);
        d.size = self.u()?;
        d.files = self.u()?;
        d.loose = self.u()?;
        d.loose_files = self.u()?;
        d.denied = u32::try_from(self.u()?).ok()?;
        let n = self.count()?;
        d.big_files.reserve(n);
        for _ in 0..n {
            let name = self.s()?;
            d.big_files.push((name.into(), self.u()?));
        }
        let n = self.count()?;
        d.dirs.reserve(n);
        for _ in 0..n {
            d.dirs.push(self.dir(depth + 1)?);
        }
        Some(d)
    }
}

/// Read a snapshot back; None for anything damaged or from another format.
pub fn decode(b: &[u8]) -> Option<Snapshot> {
    let rest = b.strip_prefix(MAGIC)?;
    let mut r = Reader { b: rest, i: 0 };
    let drive = r.s()?;
    let scanned_at = r.u()?;
    let took = r.u()? as f32 / 1000.0;
    let root = r.dir(0)?;
    (r.i == rest.len()).then_some(Snapshot {
        drive,
        scanned_at,
        took,
        root,
    })
}

/// "just now", "12 min ago", "3 h ago", "2 days ago".
pub fn ago(secs: u64) -> String {
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        86_400..172_800 => "yesterday".into(),
        _ => format!("{} days ago", secs / 86_400),
    }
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
    // anything under 0.5% of the folder is a sliver on screen: merge the tail
    let total: u64 = out.iter().map(|b| b.bytes).sum();
    let tiny = total / 200;
    let cut = out
        .iter()
        .position(|b| b.bytes < tiny)
        .unwrap_or(out.len())
        .min(MAX_BLOCKS);
    if out.len() - cut > 1 {
        let rest: Vec<Block> = out.split_off(cut);
        out.push(Block {
            label: format!("{} small items", rest.len()),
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
        assert_eq!(b[1].label, "10 small items");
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

    fn sample() -> Dir {
        let code = dir("code", &[300 * MB, 20 * MB], vec![]);
        let games = dir("games", &[200 * MB], vec![]);
        let me = dir("me", &[MB / 2], vec![code, games]);
        let users = dir("Users", &[MB / 2], vec![me]);
        let win = dir("Windows", &[90 * MB], vec![]);
        dir("C:", &[3 * MB], vec![users, win])
    }

    #[test]
    fn snapshots_round_trip() {
        let s = Snapshot {
            drive: "C:".into(),
            scanned_at: 1_796_000_000,
            took: 7.25,
            root: sample(),
        };
        let b = encode(&s);
        assert_eq!(decode(&b), Some(s));
    }

    #[test]
    fn damaged_snapshots_are_refused() {
        let s = Snapshot {
            drive: "C:".into(),
            scanned_at: 1,
            took: 1.0,
            root: sample(),
        };
        let b = encode(&s);
        assert_eq!(decode(&b[..b.len() - 3]), None, "cut short");
        assert_eq!(decode(b"RSD0junk"), None, "other format");
        let mut extra = b.clone();
        extra.push(0);
        assert_eq!(decode(&extra), None, "trailing bytes");
        // a count far bigger than the file must not allocate it
        let mut huge = MAGIC.to_vec();
        put_s(&mut huge, "C:");
        put_u(&mut huge, 1);
        put_u(&mut huge, 1);
        put_s(&mut huge, "root");
        for _ in 0..5 {
            put_u(&mut huge, 0);
        }
        put_u(&mut huge, u64::MAX >> 1);
        assert_eq!(decode(&huge), None);
    }

    #[test]
    fn removing_fixes_every_total_above() {
        let mut root = sample();
        let before = root.size;
        let got = root.remove(&["Users", "me", "code", "f0"]);
        assert_eq!(got, Some(300 * MB));
        assert_eq!(root.size, before - 300 * MB);
        let me = root.at(&root.find(&["Users".into(), "me".into()])).unwrap();
        assert_eq!(me.size, 20 * MB + 200 * MB + MB / 2);
        // a whole folder, and the files count follows
        let files = root.files;
        assert_eq!(root.remove(&["Windows"]), Some(90 * MB));
        assert_eq!(root.files, files - 1);
        assert_eq!(root.remove(&["Windows"]), None, "already gone");
        assert_eq!(root.remove(&[]), None);
    }

    #[test]
    fn places_survive_by_name() {
        let root = sample();
        let path = root.find(&["Users".into(), "me".into(), "games".into()]);
        assert_eq!(root.at(&path).unwrap().name.as_ref(), "games");
        assert_eq!(root.names(&path), ["Users", "me", "games"]);
        // a missing part stops where the tree ends
        assert_eq!(root.find(&["Users".into(), "nope".into()]), vec![0]);
    }

    #[test]
    fn up_skips_folders_only_passed_through() {
        let root = sample();
        // C: > Users > me > code: Users only holds me, so it opened straight into me
        let code = root.find(&["Users".into(), "me".into(), "code".into()]);
        let me = up(&root, &code);
        assert_eq!(root.names(&me), ["Users", "me"]);
        assert!(
            up(&root, &me).is_empty(),
            "Users was passed through: back to C:"
        );
        assert!(up(&root, &[]).is_empty());
    }

    #[test]
    fn ago_reads_short() {
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(720), "12 min ago");
        assert_eq!(ago(3 * 3600 + 5), "3 h ago");
        assert_eq!(ago(100_000), "yesterday");
        assert_eq!(ago(4 * 86_400), "4 days ago");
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
