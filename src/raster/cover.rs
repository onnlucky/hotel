// How much of each pixel a path covers. tiny-skia looks at 4 by 4 points in a pixel, which shows next to
// a browser, that has it about exact. So a path is filled 4 times as large and then made smaller:
// 16 by 16 points. Rectangles along the pixels, most of what is drawn, are worked out as they are.

use tiny_skia::{FillRule, IntRect, Mask, Path, PathSegment, Transform};

/// how many times as large a path is filled
const FINE: u32 = 4;
/// areas of more pixels are filled as they are: a mask of FINE by FINE times as many takes long
const LARGE: u32 = 1 << 20;

/// the pixels a path moved by `by` is on, in a canvas of width by height; None when it is on none
pub fn area(path: &Path, by: (f32, f32), width: u32, height: u32) -> Option<IntRect> {
    let b = path.bounds();
    let (l, r) = ((b.left() + by.0).floor().max(0.0), (b.right() + by.0).ceil().min(width as f32));
    let (t, b) = ((b.top() + by.1).floor().max(0.0), (b.bottom() + by.1).ceil().min(height as f32));
    if l >= r || t >= b {
        return None;
    }
    IntRect::from_ltrb(l as i32, t as i32, r as i32, b as i32)
}

/// left, top, right, bottom of a path that is one rectangle along the pixels
fn rectangle(path: &Path) -> Option<[f32; 4]> {
    let mut p = vec![];
    for s in path.segments() {
        match s {
            PathSegment::MoveTo(q) if p.is_empty() => p.push(q),
            PathSegment::LineTo(q) if !p.is_empty() && p.len() < 5 => p.push(q),
            PathSegment::Close => {}
            _ => return None,
        }
    }
    if p.len() == 5 && p[4] == p[0] {
        p.pop();
    }
    let &[a, b, c, d] = &p[..] else { return None };
    let across = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
    let down = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
    (across || down).then(|| [a.x.min(c.x), a.y.min(c.y), a.x.max(c.x), a.y.max(c.y)])
}

/// how much of the pixels of area the path moved by `by` covers; None when that is all of all
pub fn cover(path: &Path, rule: FillRule, by: (f32, f32), area: IntRect) -> Option<Mask> {
    let (w, h) = (area.width(), area.height());
    let (dx, dy) = (by.0 - area.x() as f32, by.1 - area.y() as f32);
    if let Some([l, t, r, b]) = rectangle(path) {
        let share = |from: f32, to: f32, n: u32| -> Vec<f32> {
            (0..n).map(|i| (to.min(i as f32 + 1.0) - from.max(i as f32)).clamp(0.0, 1.0)).collect()
        };
        let (x, y) = (share(l + dx, r + dx, w), share(t + dy, b + dy, h));
        if x.iter().chain(&y).all(|s| *s == 1.0) {
            return None;
        }
        let mut m = Mask::new(w, h)?;
        for (row, y) in m.data_mut().chunks_exact_mut(w as usize).zip(y) {
            row.iter_mut().zip(&x).for_each(|(to, x)| *to = (x * y * 255.0).round() as u8);
        }
        return Some(m);
    }
    let mut out = Mask::new(w, h)?;
    if w * h > LARGE {
        out.fill_path(path, rule, true, Transform::from_translate(dx, dy));
        return Some(out);
    }
    let n = FINE as usize;
    let mut fine = Mask::new(w * FINE, h * FINE)?;
    let scale = FINE as f32;
    fine.fill_path(path, rule, true, Transform::from_row(scale, 0.0, 0.0, scale, dx * scale, dy * scale));
    let wide = w as usize * n;
    let mut sums = vec![0u16; w as usize];
    for (to, rows) in out.data_mut().chunks_exact_mut(w as usize).zip(fine.data().chunks_exact(wide * n)) {
        // most of the area of a long line is empty: only from the first to the last pixel it is on
        let (mut from, mut upto) = (w as usize, 0);
        for row in rows.chunks_exact(wide) {
            if let Some((l, r)) = ends(row) {
                (from, upto) = (from.min(l / n), upto.max(r / n + 1));
            }
        }
        if from >= upto {
            continue;
        }
        let sums = &mut sums[from..upto];
        sums.fill(0);
        for row in rows.chunks_exact(wide) {
            for (s, c) in sums.iter_mut().zip(row[from * n..upto * n].chunks_exact(n)) {
                *s += c.iter().map(|c| *c as u16).sum::<u16>();
            }
        }
        to[from..upto].iter_mut().zip(sums).for_each(|(to, s)| *to = ((*s as u32 + 8) / (FINE * FINE)) as u8);
    }
    Some(out)
}

/// where the first and the last byte of row that is not 0 are
pub fn ends(row: &[u8]) -> Option<(usize, usize)> {
    const STEP: usize = 64;
    let some = |part: &[u8]| part.iter().fold(0, |a, b| a | b) != 0;
    let first = row.chunks(STEP).position(some)? * STEP;
    let first = first + row[first..].iter().position(|b| *b != 0)?;
    let last = row.chunks(STEP).rposition(some)? * STEP;
    let last = last + row[last..row.len().min(last + STEP)].iter().rposition(|b| *b != 0)?;
    Some((first, last))
}

/// mask, of area (None for all of it), where clip, of the canvas, lets it
pub fn clipped(mask: Option<Mask>, area: IntRect, clip: &Mask) -> Option<Mask> {
    let (w, wide) = (area.width() as usize, clip.width() as usize);
    let mut out = match mask {
        Some(m) => m,
        None => Mask::from_vec(vec![255; w * area.height() as usize], area.size())?,
    };
    for (y, row) in out.data_mut().chunks_exact_mut(w).enumerate() {
        let from = &clip.data()[(area.y() as usize + y) * wide + area.x() as usize..][..w];
        row.iter_mut().zip(from).for_each(|(a, b)| *a = ((*a as u32 * *b as u32 + 127) / 255) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{PathBuilder, Rect};

    fn sum(path: &Path) -> f64 {
        let area = area(path, (0.0, 0.0), 100, 100).unwrap();
        let mask = cover(path, FillRule::Winding, (0.0, 0.0), area).unwrap();
        mask.data().iter().map(|c| *c as f64 / 255.0).sum()
    }

    #[test]
    fn covers_as_much_as_the_shape_is_large() {
        let circle = PathBuilder::from_circle(50.3, 49.6, 20.0).unwrap();
        assert!((sum(&circle) - std::f64::consts::PI * 400.0).abs() < 3.0);
        let rect = PathBuilder::from_rect(Rect::from_xywh(10.25, 10.0, 5.5, 3.5).unwrap());
        assert!((sum(&rect) - 5.5 * 3.5).abs() < 0.05);
    }

    #[test]
    fn finds_the_ends_of_a_row() {
        let mut row = vec![0u8; 200];
        assert_eq!(ends(&row), None);
        row[70] = 1;
        assert_eq!(ends(&row), Some((70, 70)));
        row[199] = 9;
        row[0] = 2;
        assert_eq!(ends(&row), Some((0, 199)));
    }
}
