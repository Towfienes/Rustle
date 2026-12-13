// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! The NTFS change journal: which folders changed since a scan, so a refresh reads only those.
//! Read-only. Windows keeps the journal by itself; a drive without one is scanned in full.

use super::ffi::*;
use crate::engine::disk::{JournalPos, Touched};
use std::collections::HashSet;

const QUERY_JOURNAL: u32 = 0x0009_00F4;
/// The form that needs no admin rights; it leaves out file names, which are not needed here.
const READ_JOURNAL: u32 = 0x0009_03AB;
/// Grew, shrank, created, deleted, renamed (from and to), attributes, hard link, reparse point.
const SIZE_REASONS: u32 =
    0x2 | 0x4 | 0x100 | 0x200 | 0x1000 | 0x2000 | 0x8000 | 0x1_0000 | 0x10_0000;
/// More changed folders than this: a full scan is about as quick, and surely right.
const TOO_MANY: usize = 40_000;

const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// The root folder of a drive ("C:"), opened just enough to ask about its volume.
fn open_root(drive: &str) -> Option<Handle> {
    const TRAVERSE_SYNC: u32 = 0x20 | 0x10_0000;
    let w = wide(&format!(r"\\?\{drive}\"));
    let h = Handle(unsafe {
        CreateFileW(
            w.as_ptr(),
            TRAVERSE_SYNC,
            SHARE_ALL,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            0,
        )
    });
    // a SUBST letter leads into another drive: its paths would not line up
    (h.is_valid() && final_path(&h)? == format!(r"\\?\{drive}\")).then_some(h)
}

fn final_path(h: &Handle) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    loop {
        let n = unsafe { GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, 0) };
        match n as usize {
            0 => return None,
            n if n <= buf.len() => return Some(String::from_utf16_lossy(&buf[..n])),
            n => buf.resize(n + 1, 0),
        }
    }
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn ioctl(h: &Handle, code: u32, input: &[u64], out: &mut [u64]) -> Option<usize> {
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            code,
            input.as_ptr().cast(),
            size_of_val(input) as u32,
            out.as_mut_ptr().cast(),
            size_of_val(out) as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(got as usize)
}

/// The journal as it stands: where it is now, and the oldest place it still remembers.
fn query(h: &Handle) -> Option<(JournalPos, u64)> {
    // USN_JOURNAL_DATA_V0: id, first usn, next usn, lowest valid usn, max usn, two sizes
    let mut d = [0u64; 10];
    ioctl(h, QUERY_JOURNAL, &[], &mut d)?;
    Some((
        JournalPos {
            id: d[0],
            usn: d[2],
        },
        d[1].max(d[3]),
    ))
}

/// Where `drive`'s journal stands now. Ask before a scan starts, so that nothing that changes
/// during the scan is missed by the next refresh.
pub fn position(drive: &str) -> Option<JournalPos> {
    query(&open_root(drive)?).map(|q| q.0)
}

/// Parent folder ids in one buffer of USN_RECORD_V2, after its leading "next usn".
fn parents(buf: &[u8], into: &mut HashSet<u64>) {
    let mut at = 8;
    while let Some(head) = buf.get(at..at + 8) {
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let major = u16::from_le_bytes([head[4], head[5]]);
        if len < 24 || at + len > buf.len() {
            break;
        }
        if major == 2
            && let Some(p) = u64_at(buf, at + 16)
        {
            into.insert(p);
        }
        at += len;
    }
}

/// Folders that changed on `drive` after `since`, and where the journal stands now. None when
/// the journal cannot tell: another journal, wrapped around, or too much changed.
pub fn changes(drive: &str, since: JournalPos) -> Option<(Touched, JournalPos)> {
    let h = open_root(drive)?;
    let (now, oldest) = query(&h)?;
    if now.id != since.id || since.usn < oldest || since.usn > now.usn {
        return None;
    }
    let mut ids = HashSet::new();
    let mut usn = since.usn;
    let mut buf = vec![0u64; 32 * 1024];
    while usn < now.usn {
        // READ_USN_JOURNAL_DATA_V0: start, reasons + only-on-close (0), timeout, wait, id
        let ask = [usn, u64::from(SIZE_REASONS), 0, 0, now.id];
        let got = ioctl(&h, READ_JOURNAL, &ask, &mut buf)?;
        // SAFETY: plain integers read as bytes; `got` never passes the buffer's size.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), got) };
        let next = u64_at(bytes, 0)?;
        parents(bytes, &mut ids);
        if ids.len() > TOO_MANY {
            return None;
        }
        if next <= usn {
            break;
        }
        usn = next;
    }
    let root = format!(r"\\?\{drive}\");
    let mut t = Touched::default();
    for id in ids {
        // a folder that is gone has its own parent in the list: that one is read again
        if let Some(path) = path_of(&h, id)
            && let Some(rest) = path.strip_prefix(&root)
        {
            t.add(rest.split('\\').filter(|s| !s.is_empty()));
        }
    }
    Some((t, now))
}

fn path_of(volume: &Handle, id: u64) -> Option<String> {
    let d = FILE_ID_DESCRIPTOR {
        size: size_of::<FILE_ID_DESCRIPTOR>() as u32,
        kind: 0,
        id,
        rest: 0,
    };
    let h = Handle(unsafe {
        OpenFileById(
            volume.0,
            &d,
            0,
            SHARE_ALL,
            std::ptr::null(),
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    });
    if h.is_valid() { final_path(&h) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_give_their_parents_and_damage_stops_the_walk() {
        let rec = |parent: u64, len: u32| {
            let mut r = vec![0u8; len as usize];
            r[..4].copy_from_slice(&len.to_le_bytes());
            r[4..6].copy_from_slice(&2u16.to_le_bytes());
            r[16..24].copy_from_slice(&parent.to_le_bytes());
            r
        };
        let mut b = vec![0u8; 8];
        b.extend(rec(7, 64));
        b.extend(rec(9, 72));
        let mut ids = HashSet::new();
        parents(&b, &mut ids);
        assert_eq!(ids, HashSet::from([7, 9]));
        // a record that claims more than there is, then one that claims nothing
        b.extend(400u32.to_le_bytes());
        b.extend([0u8; 12]);
        parents(&b, &mut ids);
        b.truncate(b.len() - 16);
        b.extend([0u8; 16]);
        parents(&b, &mut ids);
        assert_eq!(ids.len(), 2);
    }
}
