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

/// Keeps tiles in place: the order only changes when some tile's size moved more than
/// `threshold` (0.15 = 15%) since the last reorder, or tiles came or went.
#[derive(Default)]
pub struct StableOrder {
    keys: Vec<String>,
    at_reorder: Vec<f64>,
}

impl StableOrder {
    /// `items` are (key, value). Returns the keys in display order.
    pub fn update(&mut self, items: &[(String, f64)], threshold: f64) -> &[String] {
        let same_set =
            items.len() == self.keys.len() && items.iter().all(|(k, _)| self.keys.contains(k));
        let moved = same_set
            && self.keys.iter().zip(&self.at_reorder).any(|(k, old)| {
                let now = items.iter().find(|(x, _)| x == k).map_or(0.0, |(_, v)| *v);
                let base = old.abs().max(1e-9);
                (now - old).abs() / base > threshold
            });
        if !same_set || moved {
            let mut sorted = items.to_vec();
            sorted.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            self.keys = sorted.iter().map(|(k, _)| k.clone()).collect();
            self.at_reorder = sorted.iter().map(|(_, v)| *v).collect();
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

    #[test]
    fn zeros_get_nothing() {
        let rs = squarify(&[0.0, 5.0, -1.0], BOX);
        assert_eq!(rs[0].area(), 0.0);
        assert_eq!(rs[2].area(), 0.0);
        assert!((rs[1].area() - BOX.area()).abs() < 1.0);
    }

    fn items(v: &[(&str, f64)]) -> Vec<(String, f64)> {
        v.iter().map(|(k, x)| (k.to_string(), *x)).collect()
    }

    #[test]
    fn order_holds_until_a_change_over_threshold() {
        let mut o = StableOrder::default();
        assert_eq!(
            o.update(&items(&[("a", 10.0), ("b", 9.0)]), 0.15),
            ["a", "b"]
        );
        // b grows 10%: b is now bigger, but the tiles stay put
        assert_eq!(
            o.update(&items(&[("a", 10.0), ("b", 9.9)]), 0.15),
            ["a", "b"]
        );
        // b grows 20% over its last reorder size: re-sort
        assert_eq!(
            o.update(&items(&[("a", 10.0), ("b", 10.9)]), 0.15),
            ["b", "a"]
        );
        // a tile appears: re-sort
        assert_eq!(
            o.update(&items(&[("a", 10.0), ("b", 10.9), ("c", 20.0)]), 0.15),
            ["c", "b", "a"]
        );
    }
}
