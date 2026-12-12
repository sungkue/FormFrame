use super::*;

struct Edge {
    x: f64,
    y: f64,
    end: f64,
    slope: f64,
    sign: i32,
}
impl Edge {
    fn at(&self, y: f64) -> f64 {
        self.x + (y - self.y) * self.slope
    }
}

// Integral of the moving edge's coverage on its right, stored as horizontal differences.
// The mean of a linear ramp on each crossed pixel is its value at the midpoint.
fn edge_area(row: &mut [f64], a: f64, b: f64, dy: f64) {
    let l = a.min(b);
    let r = a.max(b);
    let width = (row.len() - 1) as f64;
    if l >= width {
        return;
    }
    if r <= 0. {
        row[0] += dy;
        return;
    }
    if l.floor() == r.floor() {
        let i = l as usize;
        let f = (l + r) * 0.5 - i as f64;
        row[i] += dy * (1. - f);
        row[i + 1] += dy * f;
        return;
    }
    let ratio = dy / (r - l);
    if l < 0. {
        row[0] -= ratio * l;
    }
    for i in l.max(0.) as usize..r.ceil().min(width) as usize {
        let a = (l - i as f64).max(0.);
        let b = (r - i as f64).min(1.);
        let h = (b - a) * ratio;
        let f = (a + b) * 0.5;
        row[i] += h * (1. - f);
        row[i + 1] += h * f;
    }
}

// Split at vertices, pixel rows and edge crossings. Winding is constant between adjacent
// edges within each slab, so even holes and overlapping contours get one coverage per pixel.
fn scan(
    paths: &Paths,
    map: impl Fn(P) -> P,
    clip: [i32; 4],
    even_odd: bool,
    mut draw: impl FnMut(i32, i32, f64),
) {
    let [left, top, right, bottom] = clip;
    if right <= left || bottom <= top {
        return;
    }
    let mut edges = vec![];
    let mut xmin = right as f64;
    let mut xmax = left as f64;
    for p in paths.iter().filter(|p| p.len() >= 3) {
        let first = map(p[0]);
        let mut prev = first;
        for next in p[1..].iter().copied().map(&map).chain([first]) {
            let ([x, y], [x1, y1], sign) = if prev[1] < next[1] {
                (prev, next, 1)
            } else {
                (next, prev, -1)
            };
            prev = next;
            if y1 <= top as f64 || y >= bottom as f64 || y1 - y < 1e-10 {
                continue;
            }
            let slope = (x1 - x) / (y1 - y);
            if !slope.is_finite() {
                continue;
            }
            edges.push(Edge {
                x,
                y,
                end: y1,
                slope,
                sign,
            });
            xmin = xmin.min(x.min(x1));
            xmax = xmax.max(x.max(x1));
        }
    }
    let start = left.max(xmin.floor() as i32);
    let end = right.min(xmax.ceil() as i32);
    if edges.is_empty() || start >= end {
        return;
    }
    let mut row = vec![0.; (end - start) as usize + 1];
    edges.sort_unstable_by(|a, b| a.y.total_cmp(&b.y));
    let mut next = 0;
    let mut active: Vec<&Edge> = vec![];
    let mut y = edges[0].y.max(top as f64);
    while y < bottom as f64 {
        let line = y.floor() as i32;
        let stop = (line + 1) as f64;
        row.fill(0.);
        while y < stop {
            active.retain(|e| e.end > y);
            while next < edges.len() && edges[next].y <= y {
                if edges[next].end > y {
                    active.push(&edges[next]);
                }
                next += 1;
            }
            let mut to = edges.get(next).map_or(stop, |e| e.y.min(stop));
            for e in &active {
                to = to.min(e.end);
            }
            if to - y < 1e-10 {
                y = to;
                continue;
            }
            let probe = y + 1e-10;
            active.sort_unstable_by(|a, b| a.at(probe).total_cmp(&b.at(probe)));
            for ab in active.windows(2) {
                let [a, b] = [ab[0], ab[1]];
                if a.slope > b.slope {
                    let meet = y + (b.at(y) - a.at(y)) / (a.slope - b.slope);
                    if meet > probe {
                        to = to.min(meet);
                    }
                }
            }
            let inside = |w: i32| if even_odd { w & 1 != 0 } else { w != 0 };
            let mut w = 0;
            for e in &active {
                let before = inside(w);
                w += e.sign;
                if before != inside(w) {
                    edge_area(
                        &mut row,
                        e.at(y) - start as f64,
                        e.at(to) - start as f64,
                        if before { y - to } else { to - y },
                    );
                }
            }
            y = to;
        }
        let mut alpha = 0.;
        for (x, d) in (start..end).zip(&row) {
            alpha += d;
            if alpha > 1e-10 {
                draw(x, line, alpha.min(1.));
            }
        }
        if active.is_empty() {
            let Some(e) = edges.get(next) else {
                break;
            };
            y = y.max(e.y);
        }
    }
}

pub(super) fn paint(s: &mut Surface, m: Affine, paths: &Paths, fill: &Fill, even_odd: bool) {
    let Some(inv) = m.inverse() else {
        return;
    };
    scan(
        paths,
        |p| m.apply(p),
        s.bounds(),
        even_odd,
        |x, y, a| {
            let color = match fill {
                Fill::Solid(c) => *c,
                Fill::Gradient(g) => g.color(inv.apply([x as f64 + 0.5, y as f64 + 0.5])),
            };
            s.over(x, y, color, a);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_clips_integrates_and_obeys_fill_rule() {
        let area = |p: &Paths, even: bool| {
            let mut sum = 0.;
            scan(p, |p| p, [0, 0, 48, 48], even, |_, _, a| sum += a);
            sum
        };
        let mut p = vec![[40.2, 24.6]];
        path::ellipse(&mut p, [24.2, 24.6], [16.; 2], 0., 0., TAU, 0.01);
        assert!((area(&vec![p], false) / (PI * 256.) - 1.).abs() < 0.001);
        let p = vec![
            vec![[-2., 2.], [8., 2.], [8., 6.], [-2., 6.]],
            vec![[6., 3.], [10., 3.], [10., 5.], [6., 5.]],
        ];
        assert_eq!(area(&p, false), 36.);
        assert_eq!(area(&p, true), 32.);
        let bow = vec![vec![[0., 0.], [4., 1.], [0., 1.], [4., 0.]]];
        assert!((area(&bow, true) - 2.).abs() < 1e-10);
    }
}
