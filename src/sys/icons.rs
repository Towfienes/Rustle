// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! The real icon of an exe, as straight-alpha RGBA, for the process table.
use super::ffi::*;

pub const SIZE: u32 = 32;

pub fn exe_icon(path: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut icon: HICON = 0;
        let n = PrivateExtractIconsW(
            wide(path).as_ptr(),
            0,
            SIZE as i32,
            SIZE as i32,
            &mut icon,
            std::ptr::null_mut(),
            1,
            0,
        );
        if n == 0 || n == u32::MAX || icon == 0 {
            return None;
        }
        let out = icon_rgba(icon);
        DestroyIcon(icon);
        out
    }
}

unsafe fn bits(dc: isize, bmp: isize) -> Option<Vec<u8>> {
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = SIZE as i32;
    bi.bmiHeader.biHeight = -(SIZE as i32); // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut buf = vec![0u8; (SIZE * SIZE * 4) as usize];
    let lines = unsafe { GetDIBits(dc, bmp, 0, SIZE, buf.as_mut_ptr(), &mut bi, 0) };
    (lines == SIZE as i32).then_some(buf)
}

unsafe fn icon_rgba(icon: HICON) -> Option<Vec<u8>> {
    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(icon, &mut info) == 0 {
            return None;
        }
        let dc = CreateCompatibleDC(0);
        let color = if info.hbmColor != 0 {
            bits(dc, info.hbmColor)
        } else {
            None
        };
        let mask = if info.hbmMask != 0 {
            bits(dc, info.hbmMask)
        } else {
            None
        };
        DeleteDC(dc);
        if info.hbmColor != 0 {
            DeleteObject(info.hbmColor);
        }
        if info.hbmMask != 0 {
            DeleteObject(info.hbmMask);
        }
        let mut px = color?;
        // old icons have no alpha channel: take it from the mask (black = opaque)
        let has_alpha = px.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            p.swap(0, 2); // BGRA -> RGBA
            if !has_alpha {
                let opaque = mask.as_ref().is_none_or(|m| m[i * 4] == 0);
                p[3] = if opaque { 255 } else { 0 };
            }
        }
        Some(px)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_explorer_icon() {
        let px = super::exe_icon(r"C:\Windows\explorer.exe").expect("icon");
        assert_eq!(px.len(), (super::SIZE * super::SIZE * 4) as usize);
        assert!(px.chunks(4).any(|p| p[3] > 0), "icon is fully transparent");
    }
}
