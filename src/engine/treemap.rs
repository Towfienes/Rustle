// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Squarified treemap (Bruls, Huizing, van Wijk): every block's area matches its share and
//! blocks stay as square as possible. Pure, so Memory now and Disk later share it.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[cfg(test)]
impl Rect {
    pub fn area(&self) -> f32 {
        self.w * self.h
    }
}

/// Lay `values` (any order, kept) into `r`. Zero or negative values get an empty rect.
pub fn squarify(values: &[f64], r: Rect) -> Vec<Rect> {
    let mut out = vec![
        Rect {
            x: r.x,
            y: r.y,
            w: 0.0,
            h: 0.0
        };
        values.len()
    ];
    let total: f64 = values.iter().filter(|v| **v > 0.0).sum();
    if total <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
        return out;
    }
    let scale = (r.w as f64 * r.h as f64) / total;
    let items: Vec<(usize, f64)> = values
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0.0)
        .map(|(i, v)| (i, v * scale))
        .collect();

    let mut free = r;
    let mut row: Vec<(usize, f64)> = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let side = free.w.min(free.h) as f64;
        let mut trial = row.clone();
        trial.push(items[i]);
        if row.is_empty() || worst(&trial, side) <= worst(&row, side) {
            row = trial;
            i += 1;
        } else {
            free = place(&row, free, &mut out);
            row.clear();
        }
    }
    if !row.is_empty() {
        place(&row, free, &mut out);
    }
    out
}

/// Worst aspect ratio of a row laid along a side of length `side`.
fn worst(row: &[(usize, f64)], side: f64) -> f64 {
    let s: f64 = row.iter().map(|(_, a)| a).sum();
    let (mut lo, mut hi) = (f64::MAX, 0.0f64);
    for (_, a) in row {
        lo = lo.min(*a);
        hi = hi.max(*a);
    }
    let s2 = s * s;
    let w2 = side * side;
    (w2 * hi / s2).max(s2 / (w2 * lo))
}

/// Lay a row along the shorter side of `free`; return what is left.
fn place(row: &[(usize, f64)], free: Rect, out: &mut [Rect]) -> Rect {
    let s: f64 = row.iter().map(|(_, a)| a).sum();
    if free.w >= free.h {
        // column on the left
        let w = (s / free.h as f64) as f32;
        let mut y = free.y;
        for (idx, a) in row {
            let h = (*a / w as f64) as f32;
            out[*idx] = Rect { x: free.x, y, w, h };
            y += h;
        }
        Rect {
            x: free.x + w,
            y: free.y,
            w: (free.w - w).max(0.0),
            h: free.h,
        }
    } else {
        // row on top
        let h = (s / free.w as f64) as f32;
        let mut x = free.x;
        for (idx, a) in row {
            let w = (*a / h as f64) as f32;
            out[*idx] = Rect { x, y: free.y, w, h };
            x += w;
        }
        Rect {
            x: free.x,
            y: free.y + h,
            w: free.w,
            h: (free.h - h).max(0.0),
        }
    }
}

/// Keeps tiles and rows in place so they can be clicked. Nothing moves while `frozen` (the
/// pointer is over them). Otherwise an item only overtakes the one before it once it is more
/// than `threshold` (0.15 = 15%) bigger; items that come and go slot in without reshuffling
/// the rest.
#[derive(Default)]
pub struct StableOrder {
    keys: Vec<String>,
}

impl StableOrder {
    /// `items` are (key, value). Returns the keys in display order.
    pub fn update(&mut self, items: &[(&str, f64)], threshold: f64, frozen: bool) -> &[String] {
        // Index once per frame instead of scanning the entire process table for every row.
        let mut values: std::collections::HashMap<_, _> = items
            .iter()
            .map(|&(key, value)| (key, (value, false)))
            .collect();
        self.keys.retain(|k| {
            if let Some((_, present)) = values.get_mut(k.as_str()) {
                *present = true;
                true
            } else {
                false
            }
        });
        for &(k, v) in items {
            let (_, present) = values.get_mut(k).unwrap();
            if *present {
                continue;
            }
            *present = true;
            // newcomers go where their size puts them (at the end while frozen)
            let at = if frozen {
                self.keys.len()
            } else {
                self.keys
                    .iter()
                    .position(|x| values[x.as_str()].0 < v)
                    .unwrap_or(self.keys.len())
            };
            self.keys.insert(at, k.to_owned());
        }
        if frozen {
            return &self.keys;
        }
        // bubble only clear overtakes, one pass per update: calm, never a full reshuffle
        for i in 1..self.keys.len() {
            let (prev, cur) = (
                values[self.keys[i - 1].as_str()].0,
                values[self.keys[i].as_str()].0,
            );
            if cur > prev * (1.0 + threshold) {
                self.keys.swap(i - 1, i);
            }
        }
        &self.keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 600.0,
        h: 400.0,
    };

    #[test]
    fn areas_match_shares_and_fill_the_box() {
        let v = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let rs = squarify(&v, BOX);
        let total: f64 = v.iter().sum();
        let mut covered = 0.0;
        for (r, val) in rs.iter().zip(v) {
            let want = BOX.area() as f64 * val / total;
            assert!((r.area() as f64 - want).abs() < 1.0, "{r:?} vs {want}");
            covered += r.area();
            assert!(r.x >= -0.01 && r.y >= -0.01);
            assert!(r.x + r.w <= BOX.w + 0.5 && r.y + r.h <= BOX.h + 0.5);
        }
        assert!((covered - BOX.area()).abs() < 2.0);
    }

    #[test]
    fn blocks_stay_squarish() {
        let rs = squarify(&[6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0], BOX);
        for r in rs {
            let ratio = (r.w / r.h).max(r.h / r.w);
            assert!(ratio < 3.0, "{r:?}");
        }
    }

    /// Real-looking drift: five tiles whose sizes wobble a few percent every sample.
    #[test]
    fn zeros_get_nothing() {
        let rs = squarify(&[0.0, 5.0, -1.0], BOX);
        assert_eq!(rs[0].area(), 0.0);
        assert_eq!(rs[2].area(), 0.0);
        assert!((rs[1].area() - BOX.area()).abs() < 1.0);
    }

    #[test]
    fn order_holds_until_a_clear_overtake() {
        let mut o = StableOrder::default();
        let t = 0.15;
        assert_eq!(o.update(&[("a", 10.0), ("b", 9.0)], t, false), ["a", "b"]);
        // b is now a little bigger: stays put
        assert_eq!(o.update(&[("a", 10.0), ("b", 11.0)], t, false), ["a", "b"]);
        // b is 20% bigger: it overtakes
        assert_eq!(o.update(&[("a", 10.0), ("b", 12.0)], t, false), ["b", "a"]);
    }

    #[test]
    fn newcomers_slot_in_and_leavers_close_the_gap() {
        let mut o = StableOrder::default();
        let t = 0.15;
        o.update(&[("a", 30.0), ("b", 20.0), ("c", 10.0)], t, false);
        assert_eq!(
            o.update(
                &[("a", 30.0), ("b", 20.0), ("c", 10.0), ("n", 15.0)],
                t,
                false
            ),
            ["a", "b", "n", "c"]
        );
        assert_eq!(
            o.update(&[("a", 30.0), ("n", 15.0), ("c", 10.0)], t, false),
            ["a", "n", "c"]
        );
    }

    #[test]
    fn nothing_moves_while_frozen() {
        let mut o = StableOrder::default();
        o.update(&[("a", 10.0), ("b", 9.0)], 0.15, false);
        assert_eq!(
            o.update(&[("a", 1.0), ("b", 50.0), ("z", 99.0)], 0.15, true),
            ["a", "b", "z"]
        );
    }
}
