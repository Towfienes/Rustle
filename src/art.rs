// SPDX-License-Identifier: MIT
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
        let a = tray_mark(Look::Awake, 32).0;
        assert_ne!(a, tray_mark(Look::Resting, 32).0);
        assert_ne!(a, tray_mark(Look::Game, 32).0);
    }
}
