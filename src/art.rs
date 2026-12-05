// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
// Rustle's mark: three stacked bars on a copper tile (amber in game mode), drawn in code
// so the tray, the window and the .exe icon (via build.rs, which `include!`s this file)
// all match. Keep it free of crate imports: build.rs compiles it on its own.

/// The everyday mark: copper tile.
pub fn render_icon(size: u32) -> Vec<u8> {
    render_mark(size, false)
}

/// RGBA pixels, row-major, top row first. `game` swaps copper for amber.
pub fn render_mark(size: u32, game: bool) -> Vec<u8> {
    const SS: u32 = 4; // supersampling per axis
    let mut px = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    for y in 0..size {
        for x in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let u = (x as f32 + (sx as f32 + 0.5) / SS as f32) / s;
                    let v = (y as f32 + (sy as f32 + 0.5) / SS as f32) / s;
                    let (cr, cg, cb, ca) = shade(u, v, game);
                    r += cr * ca;
                    g += cg * ca;
                    b += cb * ca;
                    a += ca;
                }
            }
            let n = (SS * SS) as f32;
            let i = ((y * size + x) * 4) as usize;
            if a > 0.0 {
                px[i] = (r / a * 255.0).round() as u8;
                px[i + 1] = (g / a * 255.0).round() as u8;
                px[i + 2] = (b / a * 255.0).round() as u8;
            }
            px[i + 3] = (a / n * 255.0).round() as u8;
        }
    }
    px
}

fn inside_rounded_rect(u: f32, v: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if u < x0 || u > x1 || v < y0 || v > y1 {
        return false;
    }
    // a pill's two clamp bounds can cross by a rounding error
    let span = |a: f32, b: f32, t: f32| if a < b { t.clamp(a, b) } else { (a + b) / 2.0 };
    let cx = span(x0 + r, x1 - r, u);
    let cy = span(y0 + r, y1 - r, v);
    (u - cx).powi(2) + (v - cy).powi(2) <= r * r
}

/// Colour at a point in unit space, straight alpha.
fn shade(u: f32, v: f32, game: bool) -> (f32, f32, f32, f32) {
    if !inside_rounded_rect(u, v, 0.0, 0.0, 1.0, 1.0, 0.26) {
        return (0.0, 0.0, 0.0, 0.0);
    }
    // three bars, shorter as they go down: apps settling to rest
    let bars = [(0.24, 0.76, 0.27), (0.24, 0.64, 0.45), (0.24, 0.52, 0.63)];
    let h = 0.10;
    for (x0, x1, y0) in bars {
        if inside_rounded_rect(u, v, x0, y0, x1, y0 + h, h / 2.0) {
            // graphite ink
            return (0.110, 0.102, 0.118, 1.0);
        }
    }
    let t = v * 0.08; // a touch deeper at the bottom
    if game {
        (0.922 - t, 0.729 - t, 0.416 - t, 1.0) // amber #EBBA6A
    } else {
        (0.898 - t, 0.541 - t, 0.376 - t, 1.0) // copper #E58A60
    }
}
