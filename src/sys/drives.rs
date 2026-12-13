// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! The drives this PC has right now: built in, external, USB sticks and memory cards.
//! Network and CD drives are left out. A sleeping hard disk takes seconds to answer, so the
//! window never asks on its own thread: see `Watch`.

use super::ffi::*;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Internal,
    /// A disk on a USB cable. Windows treats it like a built-in one, Recycle Bin included.
    External,
    /// A USB stick or memory card: no Recycle Bin, gone without warning.
    Stick,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// "C:"
    pub root: String,
    pub label: String,
    /// Changes when the drive is formatted; tells two drives under one letter apart.
    pub serial: u32,
    /// "NTFS", "exFAT"...
    pub fs: String,
    pub kind: Kind,
    /// A spinning disk: reading it from many threads only makes the head jump.
    pub spins: bool,
    pub free: u64,
    pub total: u64,
}

impl Drive {
    /// "Data (D:)", the way Explorer says it.
    pub fn title(&self) -> String {
        let name = match (self.label.as_str(), self.kind) {
            ("", Kind::Internal) => "Local disk",
            ("", Kind::External) => "External drive",
            ("", Kind::Stick) => "USB drive",
            (l, _) => l,
        };
        format!("{name} ({})", self.root)
    }

    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    pub fn threads(&self) -> usize {
        match (self.kind, self.spins) {
            (_, true) => 1,
            (Kind::Stick, _) => 2,
            _ => std::thread::available_parallelism()
                .map_or(4, |n| n.get())
                .clamp(2, 16),
        }
    }
}

fn text(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Ask the disk behind `root` about itself: (on a USB cable, it spins). No rights needed.
fn hardware(root: &str) -> (bool, bool) {
    const QUERY_PROPERTY: u32 = 0x002D_1400;
    const BUS_USB: u8 = 7;
    let w = wide(&format!(r"\\.\{root}"));
    let h = Handle(unsafe {
        CreateFileW(
            w.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        )
    });
    if !h.is_valid() {
        return (false, false);
    }
    let ask = |property: u32, out: &mut [u8]| {
        // STORAGE_PROPERTY_QUERY: property id, standard query, one unused byte
        let query = [property, 0, 0];
        let mut got = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                h.0,
                QUERY_PROPERTY,
                query.as_ptr().cast(),
                12,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 { got as usize } else { 0 }
    };
    // STORAGE_DEVICE_DESCRIPTOR.BusType sits at byte 28
    let mut dev = [0u8; 1024];
    let usb = ask(0, &mut dev) > 28 && dev[28] == BUS_USB;
    // DEVICE_SEEK_PENALTY_DESCRIPTOR: version, size, then the answer
    let mut seek = [0u8; 12];
    let spins = ask(7, &mut seek) > 8 && seek[8] != 0;
    (usb, spins)
}

fn read(root: String) -> Option<Drive> {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let w = wide(&format!(r"{root}\"));
    let removable = match unsafe { GetDriveTypeW(w.as_ptr()) } {
        REMOVABLE => true,
        FIXED => false,
        _ => return None,
    };
    let (mut free, mut total, mut all_free) = (0u64, 0u64, 0u64);
    let (mut label, mut fs) = ([0u16; 261], [0u16; 64]);
    let (mut serial, mut max, mut flags) = (0u32, 0u32, 0u32);
    // an empty card reader or a locked drive fails here and is left out
    let ok = unsafe {
        GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut all_free) != 0
            && GetVolumeInformationW(
                w.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                &mut serial,
                &mut max,
                &mut flags,
                fs.as_mut_ptr(),
                fs.len() as u32,
            ) != 0
    };
    if !ok || total == 0 {
        return None;
    }
    let (usb, spins) = hardware(&root);
    Some(Drive {
        label: text(&label),
        serial,
        fs: text(&fs),
        kind: match (removable, usb) {
            (true, _) => Kind::Stick,
            (_, true) => Kind::External,
            _ => Kind::Internal,
        },
        spins,
        free: all_free,
        total,
        root,
    })
}

/// Every drive that can be read, by letter. May block while a hard disk spins up.
pub fn list() -> Vec<Drive> {
    const FAIL_CRITICAL_ERRORS: u32 = 1;
    // no "There is no disk in the drive" box from an empty card reader
    unsafe { SetThreadErrorMode(FAIL_CRITICAL_ERRORS, std::ptr::null_mut()) };
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| read(format!("{}:", (b'A' + i) as char)))
        .collect()
}

/// The drives as of a moment ago, read again every 2 s while someone looks.
#[derive(Default)]
pub struct Watch {
    pub drives: Vec<Drive>,
    rx: Option<Receiver<Vec<Drive>>>,
    asked: Option<Instant>,
}

const EVERY: Duration = Duration::from_secs(2);

impl Watch {
    /// Call every frame a page shows drives. True when a new reading came in.
    pub fn poll(&mut self, ctx: &eframe::egui::Context) -> bool {
        let new = self.rx.as_ref().and_then(|rx| rx.try_recv().ok());
        let fresh = new.is_some();
        if let Some(d) = new {
            self.drives = d;
            self.rx = None;
        }
        if self.rx.is_none() && self.asked.is_none_or(|t| t.elapsed() >= EVERY) {
            let (tx, rx) = channel();
            let c = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(list());
                c.request_repaint();
            });
            self.rx = Some(rx);
            self.asked = Some(Instant::now());
        }
        ctx.request_repaint_after(EVERY);
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_drive_is_listed() {
        let root = std::env::var("SystemDrive").unwrap();
        let all = list();
        let d = all.iter().find(|d| d.root == root).expect("system drive");
        assert!(d.total > d.free && d.serial != 0);
        assert_eq!(d.fs, "NTFS");
        assert_ne!(d.kind, Kind::Stick);
        println!("{all:?}");
    }

    #[test]
    fn titles_read_like_explorer() {
        let mut d = Drive {
            root: "E:".into(),
            label: String::new(),
            serial: 1,
            fs: "exFAT".into(),
            kind: Kind::Stick,
            spins: false,
            free: 1,
            total: 4,
        };
        assert_eq!(d.title(), "USB drive (E:)");
        assert_eq!(d.threads(), 2);
        d.label = "KINGSTON".into();
        assert_eq!(d.title(), "KINGSTON (E:)");
        d.spins = true;
        assert_eq!(d.threads(), 1);
    }
}
