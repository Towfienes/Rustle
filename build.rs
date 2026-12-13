// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
// Packs the logo PNGs (assets/logo/png, rendered by assets/logo/render.ps1) into a multi-size
// .ico and embeds it, with the manifest and version info, into Rustle.exe. Windows reads PNG
// images inside an .ico directly, so nothing is decoded here.
const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

fn ico() -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&s| {
            let path = format!("assets/logo/png/awake-{s}.png");
            (
                s,
                std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}")),
            )
        })
        .collect();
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
    println!("cargo:rerun-if-changed=assets/logo/png");
    println!("cargo:rerun-if-changed=assets/Rustle.manifest");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon = out.join("rustle.ico");
    std::fs::write(&icon, ico()).unwrap();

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
            "Copyright (C) 2026 Lamng Ngo. All rights reserved.",
        );
        res.compile().expect("embedding Windows resources");
    }
}
