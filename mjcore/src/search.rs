// Adapted from Search.cs, Copyright (C) 2022 Maxim Gumin, MIT.
use super::*;
use std::{collections::HashMap, rc::Rc};

// .NET PriorityQueue uses a quaternary min-heap, including first-child tie breaks.
#[derive(Default)]
struct Queue(Vec<(usize, f64)>);
impl Queue {
    fn push(&mut self, id: usize, rank: f64) {
        let mut i = self.0.len();
        self.0.push((id, rank));
        while i > 0 {
            let p = (i - 1) / 4;
            if self.0[p].1 <= rank {
                break;
            }
            self.0[i] = self.0[p];
            i = p;
        }
        self.0[i] = (id, rank);
    }
    fn pop(&mut self) -> Option<usize> {
        let id = self.0.first()?.0;
        let tail = self.0.pop()?;
        if self.0.is_empty() {
            return Some(id);
        }
        let mut i = 0;
        while 4 * i + 1 < self.0.len() {
            let first = 4 * i + 1;
            let mut best = first;
            for c in first + 1..(first + 4).min(self.0.len()) {
                if self.0[c].1 < self.0[best].1 {
                    best = c;
                }
            }
            if tail.1 <= self.0[best].1 {
                break;
            }
            self.0[i] = self.0[best];
            i = best;
        }
        self.0[i] = tail;
        Some(id)
    }
}

struct Board {
    state: Rc<[u8]>,
    parent: usize,
    depth: usize,
    estimate: i32,
}
impl Board {
    fn rank(&self, rng: &mut Rng, coefficient: f64) -> f64 {
        let base = if coefficient < 0. {
            1000. - self.depth as f64
        } else {
            self.estimate as f64 + 2. * coefficient * self.depth as f64
        };
        base + 0.0001 * rng.double()
    }
}

#[derive(Clone, Copy)]
struct Tile<'a> {
    rule: &'a Rule,
    x: usize,
    y: usize,
}
impl Tile<'_> {
    fn matches(self, state: &[u8], w: usize, h: usize) -> bool {
        let [rw, rh, _] = self.rule.im;
        self.x + rw <= w
            && self.y + rh <= h
            && self
                .rule
                .input
                .chunks_exact(rw)
                .enumerate()
                .all(|(dy, row)| {
                    let i = self.x + w * (self.y + dy);
                    row.iter()
                        .zip(&state[i..i + rw])
                        .all(|(&wave, &v)| wave & (1u32 << v) != 0)
                })
    }
    fn apply(self, state: &mut [u8], w: usize) {
        let rw = self.rule.om[0];
        for (dy, row) in self.rule.output.chunks_exact(rw).enumerate() {
            let i = self.x + w * (self.y + dy);
            for (dst, &v) in state[i..i + rw].iter_mut().zip(row) {
                if v != 255 {
                    *dst = v;
                }
            }
        }
    }
    fn covers(self, x: usize, y: usize) -> bool {
        self.x <= x && x < self.x + self.rule.im[0] && self.y <= y && y < self.y + self.rule.im[1]
    }
    fn intersects(self, other: Tile) -> bool {
        self.x < other.x + other.rule.im[0]
            && other.x < self.x + self.rule.im[0]
            && self.y < other.y + other.rule.im[1]
            && other.y < self.y + self.rule.im[1]
    }
    fn count(self, amounts: &mut [i32], w: usize, delta: i32) {
        for y in self.y..self.y + self.rule.im[1] {
            let i = y * w + self.x;
            for n in &mut amounts[i..i + self.rule.im[0]] {
                *n += delta;
            }
        }
    }
}

// Stream each child into the search in upstream enumeration order. Only one
// scratch grid is needed even when there are exponentially many placements.
fn children(
    dim: [usize; 3],
    state: &[u8],
    rules: &[Rule],
    all: bool,
    mut visit: impl FnMut(&[u8]) -> R<bool>,
) -> R<()> {
    let [w, h, _] = dim;
    let mut next = state.to_vec();
    if !all {
        for rule in rules {
            let [rw, rh, _] = rule.im;
            if rw > w || rh > h {
                continue;
            }
            // Reject the common background before walking a full pattern. The
            // scan order still matches Search.cs, including symmetric variants.
            let anchor = rule.input.iter().position(|m| m & 1 == 0).unwrap_or(0);
            let offset = anchor % rw + w * (anchor / rw);
            let mask = rule.input[anchor];
            for y in 0..=h - rh {
                if y % 64 == 0 {
                    crate::check()?;
                }
                for x in 0..=w - rw {
                    if mask & (1u32 << state[y * w + x + offset]) == 0 {
                        continue;
                    }
                    let tile = Tile { rule, x, y };
                    if tile.matches(state, w, h) {
                        next.copy_from_slice(state);
                        tile.apply(&mut next, w);
                        if visit(&next)? {
                            return Ok(());
                        }
                    }
                }
            }
        }
        return Ok(());
    }
    let mut tiles = Vec::new();
    let mut counts = vec![0i32; state.len()];
    for y in 0..h {
        crate::check()?;
        for x in 0..w {
            for rule in rules {
                let tile = Tile { rule, x, y };
                if rule.input[0] & (1u32 << state[y * w + x]) != 0 && tile.matches(state, w, h) {
                    if tiles.len() >= 2_000_000 {
                        return Err("search tile budget exceeded".into());
                    }
                    tile.count(&mut counts, w, 1);
                    tiles.push(tile);
                }
            }
        }
    }
    // Explicit DFS: undo only the tiles hidden by the current placement.
    let mut active = vec![true; tiles.len()];
    let mut hidden = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    loop {
        crate::check()?;
        let mut peak = 0;
        let mut at = 0;
        for (i, &n) in counts.iter().enumerate() {
            if n > peak {
                peak = n;
                at = i;
            }
        }
        if peak == 0 {
            next.copy_from_slice(state);
            for &(k, _) in &stack {
                tiles[k].apply(&mut next, w);
            }
            if visit(&next)? {
                break;
            }
        } else if let Some(k) =
            (start..tiles.len()).find(|&k| active[k] && tiles[k].covers(at % w, at / w))
        {
            stack.push((k, hidden.len()));
            for (l, &tile) in tiles.iter().enumerate() {
                if active[l] && tile.intersects(tiles[k]) {
                    hidden.push(l);
                    active[l] = false;
                    tile.count(&mut counts, w, -1);
                }
            }
            start = 0;
            continue;
        }
        let Some((k, undo)) = stack.pop() else {
            break;
        };
        for l in hidden.drain(undo..) {
            active[l] = true;
            tiles[l].count(&mut counts, w, 1);
        }
        start = k + 1;
    }
    Ok(())
}

pub(crate) fn run(
    ctx: &Ctx,
    future: &[u32],
    rules: &[Rule],
    all: bool,
    limit: i32,
    depth_coefficient: f64,
    seed: i32,
) -> R<Option<Vec<Vec<u8>>>> {
    let g = &ctx.grid;
    let c = g.chars.len();
    if g.dim[2] != 1
        || rules
            .iter()
            .any(|r| r.im[2] != 1 || r.im != r.om || r.im.contains(&0))
    {
        return Err("search needs equal-sized 2D rule inputs and outputs".into());
    }
    if all && rules.iter().any(|r| r.output.contains(&255)) {
        return Err("all search requires explicit output colors".into());
    }
    if !depth_coefficient.is_finite() || future.len() != g.len() {
        return Err("invalid search parameters".into());
    }
    let per_cell = 8 * c + rules.len() + 8;
    const BUDGET: usize = 512 * 1024 * 1024;
    let remaining = BUDGET
        .checked_sub(g.len().saturating_mul(per_cell))
        .ok_or("search potential budget exceeded")?;
    let mut b = vec![vec![-1; g.len()]; c];
    let mut f = b.clone();
    observation::backward(&mut b, future, g.dim, rules)?;
    let back = observation::backward_pointwise(&b, &g.state);
    let mut prop = observation::Propagator::new(g.dim, c, rules, false)?;
    prop.forward(&mut f, &g.state)?;
    let forward = observation::forward_pointwise(&f, future);
    if back < 0 || forward < 0 {
        return Ok(None);
    }
    if back == 0 {
        return Ok(Some(Vec::new()));
    }
    let mut rng = Rng::new(seed);
    let root = Board {
        state: Rc::from(g.state.as_slice()),
        parent: usize::MAX,
        depth: 0,
        estimate: back.wrapping_add(forward),
    };
    let mut queue = Queue::default();
    queue.push(0, root.rank(&mut rng, depth_coefficient));
    let mut seen = HashMap::new();
    seen.insert(root.state.clone(), 0usize);
    let mut db = vec![root];
    while limit < 0 || db.len() < limit as usize {
        let Some(parent) = queue.pop() else {
            break;
        };
        crate::check()?;
        let depth = db[parent].depth + 1;
        let state = db[parent].state.clone();
        let mut goal = None;
        children(g.dim, &state, rules, all, |child| {
            if let Some(&id) = seen.get(child) {
                if depth < db[id].depth {
                    db[id].depth = depth;
                    db[id].parent = parent;
                    queue.push(id, db[id].rank(&mut rng, depth_coefficient));
                }
                return Ok(false);
            }
            crate::check()?;
            let back = observation::backward_pointwise(&b, child);
            if back < 0 {
                return Ok(false);
            }
            prop.forward(&mut f, child)?;
            let forward = observation::forward_pointwise(&f, future);
            if forward < 0 {
                return Ok(false);
            }
            let id = db.len();
            if (id + 1).saturating_mul(2 * g.len() + 192) + queue.0.len() * 32 > remaining {
                return Err("search state budget exceeded".into());
            }
            let s = Rc::<[u8]>::from(child);
            seen.insert(s.clone(), id);
            db.push(Board {
                state: s,
                parent,
                depth,
                estimate: back.wrapping_add(forward),
            });
            if forward == 0 {
                goal = Some(id);
                return Ok(true);
            }
            queue.push(id, db[id].rank(&mut rng, depth_coefficient));
            Ok(false)
        })?;
        if let Some(mut id) = goal {
            let mut path = Vec::with_capacity(depth);
            while id != 0 {
                path.push(db[id].state.to_vec());
                id = db[id].parent;
            }
            path.reverse();
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intersecting_tiles_follow_first_most_covered_cell() -> R<()> {
        let domino = Rule {
            im: [2, 1, 1],
            om: [2, 1, 1],
            input: vec![1, 1],
            output: vec![1, 1],
            ..Rule::default()
        };
        let mut paths = Vec::new();
        children([4, 1, 1], &[0; 4], &[domino], true, |child| {
            paths.push(child.to_vec());
            Ok(false)
        })?;
        assert_eq!(paths, [[1, 1, 1, 1], [0, 1, 1, 0]]);
        Ok(())
    }

    #[test]
    fn queue_matches_dotnet_equal_ranks() {
        let mut q = Queue::default();
        for i in 0..7 {
            q.push(i, if i == 6 { 2. } else { 1. });
        }
        assert_eq!(
            std::iter::from_fn(|| q.pop()).collect::<Vec<_>>(),
            [0, 1, 5, 4, 3, 2, 6]
        );
    }
}
