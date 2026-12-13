// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Rustle's mark: a copper coin stamped with a leaf that holds a sleeping moon. It greens
//! with patina while apps rest and turns amber in game mode. Drawn in `assets/logo` (SVG,
//! `gen.py`) and rendered there by `render.ps1` to raw RGBA, embedded here; build.rs packs
//! the PNGs into the .exe icon. Up to 24 px the flat version is used.

/// What the tray shows: the same coin, only its metal changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Awake,
    Resting,
    Game,
}

macro_rules! rgba {
    ($name:literal) => {
        include_bytes!(concat!("../assets/logo/rgba/", $name, ".rgba"))
    };
}

/// Tray sizes: the small-icon size at 100, 125, 150 and 200 % scaling.
const TRAY_SIZES: [u32; 4] = [16, 20, 24, 32];

fn tray_pixels(look: Look) -> [&'static [u8]; 4] {
    match look {
        Look::Awake => [
            rgba!("awake-16"),
            rgba!("awake-20"),
            rgba!("awake-24"),
            rgba!("awake-32"),
        ],
        Look::Resting => [
            rgba!("resting-16"),
            rgba!("resting-20"),
            rgba!("resting-24"),
            rgba!("resting-32"),
        ],
        Look::Game => [
            rgba!("game-16"),
            rgba!("game-20"),
            rgba!("game-24"),
            rgba!("game-32"),
        ],
    }
}

/// The tray mark for a small-icon size `want`: the nearest rendered size at or above it
/// (Windows scales it the rest of the way), with its edge length.
pub fn tray_mark(look: Look, want: u32) -> (&'static [u8], u32) {
    let i = TRAY_SIZES
        .iter()
        .position(|&s| s >= want)
        .unwrap_or(TRAY_SIZES.len() - 1);
    (tray_pixels(look)[i], TRAY_SIZES[i])
}

/// The mark with a light dot in its top-right corner: a new version is ready. Light with a
/// graphite ring so it reads on the copper, patina and amber coins alike, even at 16 px.
pub fn with_update_dot(px: &[u8], size: u32) -> Vec<u8> {
    const FILL: [f32; 3] = [246.0, 239.0, 230.0]; // the window's light text colour
    const RING: [f32; 3] = [27.0, 26.0, 25.0]; // graphite
    let mut out = px.to_vec();
    let s = size as f32;
    let r = (s * 0.18).max(3.0); // 16 px: 3 px; 32 px: 5.8 px
    let (cx, cy) = (s - r - 0.5, r + 0.5);
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            // how much of this pixel the ring and the fill cover, for smooth edges
            let ring = (r + 0.5 - d).clamp(0.0, 1.0);
            let fill = (r - 0.5 - d).clamp(0.0, 1.0);
            if ring == 0.0 {
                continue;
            }
            let i = ((y * size + x) * 4) as usize;
            let a0 = out[i + 3] as f32 / 255.0;
            let mut rgb = [out[i] as f32, out[i + 1] as f32, out[i + 2] as f32];
            // ring over the coin, then the fill over the ring (straight alpha)
            let a1 = ring + a0 * (1.0 - ring);
            for (c, k) in rgb.iter_mut().zip(RING) {
                *c = (k * ring + *c * a0 * (1.0 - ring)) / a1.max(1e-6);
            }
            for (c, k) in rgb.iter_mut().zip(FILL) {
                *c = k * fill + *c * (1.0 - fill);
            }
            out[i..i + 4].copy_from_slice(&[
                rgb[0].round() as u8,
                rgb[1].round() as u8,
                rgb[2].round() as u8,
                (a1 * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// The everyday coin, RGBA with straight alpha: 64 px for window icons, 96 px for the sidebar.
pub fn render_icon(size: u32) -> Vec<u8> {
    match size {
        64 => rgba!("awake-64").to_vec(),
        _ => rgba!("awake-96").to_vec(),
    }
}

/// The patina coin at 96 px: the farewell window fades into it.
pub fn resting_96() -> Vec<u8> {
    rgba!("resting-96").to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_mark_is_square_rgba_of_its_size() {
        for look in [Look::Awake, Look::Resting, Look::Game] {
            for (px, s) in tray_pixels(look).iter().zip(TRAY_SIZES) {
                assert_eq!(px.len(), (s * s * 4) as usize, "{look:?} {s}");
                assert!(px.chunks(4).any(|p| p[3] == 255), "{look:?} {s} is drawn");
                assert_eq!(px[3], 0, "{look:?} {s}: corners stay transparent");
            }
        }
        assert_eq!(render_icon(64).len(), 64 * 64 * 4);
        assert_eq!(render_icon(96).len(), 96 * 96 * 4);
        assert_eq!(resting_96().len(), 96 * 96 * 4);
    }

    #[test]
    fn tray_picks_the_nearest_size_at_or_above() {
        assert_eq!(tray_mark(Look::Awake, 16).1, 16);
        assert_eq!(tray_mark(Look::Awake, 18).1, 20);
        assert_eq!(tray_mark(Look::Game, 24).1, 24);
        assert_eq!(
            tray_mark(Look::Resting, 40).1,
            32,
            "largest when bigger is asked"
        );
    }

    #[test]
    fn the_three_looks_differ() {
        for size in [16u32, 32] {
            let (px, n) = tray_mark(Look::Awake, size);
            let dotted = with_update_dot(px, n);
            assert_eq!(dotted.len(), px.len());
            let at = |x: u32, y: u32| &dotted[((y * n + x) * 4) as usize..][..4];
            // the dot's middle is light and opaque; the far corner is untouched
            let r = (n as f32 * 0.18).max(3.0);
            let (cx, cy) = ((n as f32 - r - 0.5) as u32, (r + 0.5) as u32);
            assert_eq!(at(cx, cy), &[0xF6, 0xEF, 0xE6, 0xFF], "{n} px");
            assert_eq!(at(0, n - 1), &px[((n - 1) * n * 4) as usize..][..4]);
        }
        let a = tray_mark(Look::Awake, 32).0;
        assert_ne!(a, tray_mark(Look::Resting, 32).0);
        assert_ne!(a, tray_mark(Look::Game, 32).0);
    }
}

#[cfg(test)]
mod dump {
    /// Manual: writes the dotted tray marks as raw RGBA to temp for a look.
    /// `cargo test dump_dotted_marks -- --ignored`
    #[test]
    #[ignore]
    fn dump_dotted_marks() {
        use super::*;
        for (name, look) in [
            ("awake", Look::Awake),
            ("resting", Look::Resting),
            ("game", Look::Game),
        ] {
            for size in [16u32, 24, 32] {
                let (px, n) = tray_mark(look, size);
                let p = std::env::temp_dir().join(format!("rustle-dot-{name}-{n}.rgba"));
                std::fs::write(p, with_update_dot(px, n)).unwrap();
            }
        }
    }
}
