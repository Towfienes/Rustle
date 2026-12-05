// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
// Renders the crescent mark into a multi-size .ico and embeds it, with the
// manifest and version info, into Rustle.exe.
include!("src/art.rs");

fn ico(sizes: &[u32]) -> Vec<u8> {
    // ICONDIR + ICONDIRENTRY[] + BMP (BITMAPINFOHEADER + BGRA bottom-up + AND mask) per size
    let mut images = Vec::new();
    for &s in sizes {
        let rgba = render_icon(s);
        let mut img = Vec::new();
        img.extend_from_slice(&40u32.to_le_bytes()); // header size
        img.extend_from_slice(&(s as i32).to_le_bytes());
        img.extend_from_slice(&((s * 2) as i32).to_le_bytes()); // XOR + AND heights
        img.extend_from_slice(&1u16.to_le_bytes());
        img.extend_from_slice(&32u16.to_le_bytes());
        img.extend_from_slice(&[0u8; 24]); // compression .. important colours
        for y in (0..s).rev() {
            for x in 0..s {
                let i = ((y * s + x) * 4) as usize;
                img.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        let mask_row = s.div_ceil(32) * 4;
        img.extend(std::iter::repeat_n(0u8, (mask_row * s) as usize));
        images.push((s, img));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (s, img) in &images {
        let dim = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for (_, img) in images {
        out.extend_from_slice(&img);
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=src/art.rs");
    println!("cargo:rerun-if-changed=assets/Rustle.manifest");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon = out.join("rustle.ico");
    std::fs::write(&icon, ico(&[16, 20, 24, 32, 40, 48, 64, 256])).unwrap();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon.to_str().unwrap());
        res.set_manifest_file("assets/Rustle.manifest");
        res.set("ProductName", "Rustle");
        res.set(
            "FileDescription",
            "Rustle - idle apps rest, your game gets the RAM",
        );
        res.set("CompanyName", "Lamng");
        res.set(
            "LegalCopyright",
            "Copyright (C) 2026 Lamng Ngo. GPL-3.0-or-later.",
        );
        res.compile().expect("embedding Windows resources");
    }
}
