// Lullaram's mark: a moonlit crescent on a navy tile, drawn in code so the tray,
// the window and the .exe icon (via build.rs, which `include!`s this file) all match.
// Keep it free of crate imports: build.rs compiles it on its own.

/// RGBA pixels, row-major, top row first.
pub fn render_icon(size: u32) -> Vec<u8> {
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
                    let (cr, cg, cb, ca) = shade(u, v);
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

fn inside_rounded_square(u: f32, v: f32, radius: f32) -> bool {
    let cx = u.clamp(radius, 1.0 - radius);
    let cy = v.clamp(radius, 1.0 - radius);
    (u - cx).powi(2) + (v - cy).powi(2) <= radius * radius
}

fn in_disc(u: f32, v: f32, cx: f32, cy: f32, r: f32) -> bool {
    (u - cx).powi(2) + (v - cy).powi(2) <= r * r
}

/// Colour at a point in unit space, straight alpha.
fn shade(u: f32, v: f32) -> (f32, f32, f32, f32) {
    if !inside_rounded_square(u, v, 0.24) {
        return (0.0, 0.0, 0.0, 0.0);
    }
    // Crescent: a moon disc with a bite taken out of its upper right.
    let moon = in_disc(u, v, 0.46, 0.52, 0.28) && !in_disc(u, v, 0.585, 0.40, 0.235);
    let star = in_disc(u, v, 0.735, 0.70, 0.045);
    if moon || star {
        // moonlight teal, a touch brighter at the top
        let t = v * 0.25;
        return (0.53 - t * 0.2, 0.93 - t * 0.1, 0.86 - t * 0.1, 1.0);
    }
    // navy tile, deeper towards the bottom
    let t = v;
    (0.067 - 0.03 * t, 0.122 - 0.05 * t, 0.278 - 0.10 * t, 1.0)
}
