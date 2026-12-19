// Port of MarkovJunior Observation.cs, Copyright (c) 2022 Maxim Gumin, MIT.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy)]
pub(crate) struct Observation {
    from: u8,
    to: u32,
}

pub(crate) fn load(x: &Xml, g: &Grid) -> R<Vec<Option<Observation>>> {
    let mut out = vec![];
    for o in x.children.iter().filter(|o| o.name == "observe") {
        if out.is_empty() {
            out.resize(g.chars.len(), None);
        }
        let symbol = o
            .req("value")?
            .parse::<char>()
            .map_err(|_| "invalid observe value")?;
        out[g.value(symbol)? as usize] = Some(Observation {
            from: g.value(o.get("from", symbol)?)?,
            to: g.wave(o.req("to")?)?,
        });
    }
    Ok(out)
}

pub(crate) fn future_set_present(
    future: &mut [u32],
    state: &mut [u8],
    observations: &[Option<Observation>],
) -> bool {
    let mut present = 0u32;
    for (cell, mask) in state.iter_mut().zip(future) {
        let bit = 1u32 << *cell;
        present |= bit;
        if let Some(obs) = observations[*cell as usize] {
            *mask = obs.to;
            *cell = obs.from;
        } else {
            *mask = bit;
        }
    }
    observations
        .iter()
        .enumerate()
        .all(|(c, obs)| obs.is_none() || present & (1 << c) != 0)
}

pub(crate) fn backward(
    p: &mut [Vec<i32>],
    future: &[u32],
    dim: [usize; 3],
    rules: &[Rule],
) -> R<()> {
    for (c, row) in p.iter_mut().enumerate() {
        let bit = 1u32 << c;
        for (dst, &mask) in row.iter_mut().zip(future) {
            *dst = if mask & bit == 0 { -1 } else { 0 };
        }
    }
    Propagator::new(dim, p.len(), rules, true)?.propagate(p)
}

// Each anchor can fire once. Omit wildcards from tests and writes, but retain
// their triggers in the shifted candidate lists, matching the original BFS.
type Pattern = Vec<(usize, usize)>;
type Candidate<'a> = (usize, [usize; 3], &'a [[usize; 3]]);

pub(crate) struct Propagator<'a> {
    dim: [usize; 3],
    n: usize,
    seen: Vec<u64>,
    candidates: Vec<Vec<Candidate<'a>>>,
    patterns: Vec<(Pattern, Pattern)>,
    queue: VecDeque<u32>,
    dependents: Vec<Vec<u32>>,
    remaining: Vec<u8>,
}

impl<'a> Propagator<'a> {
    pub(crate) fn new(
        dim: [usize; 3],
        colors: usize,
        rules: &'a [Rule],
        backwards: bool,
    ) -> R<Self> {
        let [mx, my, mz] = dim;
        let n = volume(dim)?;
        let bits = n
            .checked_mul(rules.len())
            .ok_or("observation mask overflow")?;
        if bits > u32::MAX as usize {
            return Err("observation mask exceeds 32-bit pair index".into());
        }
        // Each (cell,value) enters the FIFO at most once. Account for geometric
        // capacity growth and for the per-rule relative input/output offsets.
        let mut scratch = bits.div_ceil(64) * 8 + (n * colors).next_power_of_two() * 4;
        for r in rules {
            let sizes = r.input.len() + r.output.len();
            scratch = scratch.saturating_add(
                sizes.saturating_mul(size_of::<(usize, usize)>())
                    + size_of::<(Pattern, Pattern)>()
                    + colors * 2 * size_of::<Candidate>(),
            );
        }
        if scratch > (512 << 20) {
            return Err("observation propagation exceeds 512 MiB".into());
        }
        let seen = vec![0u64; bits.div_ceil(64)];
        let mut candidates = vec![Vec::new(); colors];
        let mut patterns = Vec::with_capacity(rules.len());
        for (id, r) in rules.iter().enumerate() {
            let [rx, ry, rz] = r.im;
            if r.im != r.om || r.im.contains(&0) {
                return Err("observe requires equal rule dimensions".into());
            }
            let offsets = |values: &[u8]| {
                let mut offsets = Vec::with_capacity(values.len());
                for (i, &v) in values.iter().enumerate() {
                    if v != 255 {
                        offsets
                            .push((v as usize, i % rx + mx * (i / rx % ry + my * (i / rx / ry))));
                    }
                }
                offsets
            };
            let (test, write, shifts) = if backwards {
                (&r.output, &r.binput, &r.oshifts)
            } else {
                (&r.binput, &r.output, &r.ishifts)
            };
            patterns.push((offsets(test), offsets(write)));
            if rx <= mx && ry <= my && rz <= mz {
                for (list, offsets) in candidates.iter_mut().zip(shifts) {
                    if !offsets.is_empty() {
                        list.push((id, [mx - rx, my - ry, mz - rz], offsets.as_slice()));
                    }
                }
            }
        }

        // Search evaluates many nearby boards. Pre-index which rule anchors
        // depend on each (color, cell) so a satisfied premise costs one decrement.
        // Use the sparse shift path for large boards and wildcard-only tests.
        let mut dependents = vec![];
        let mut remaining = vec![];
        let cache_cost = (bits + n * colors * size_of::<Vec<u32>>()).saturating_add(
            n.saturating_mul(patterns.iter().map(|(a, _)| a.len()).sum::<usize>())
                .saturating_mul(16),
        );
        if !backwards
            && cache_cost <= (16 << 20)
            && scratch + cache_cost <= (512 << 20)
            && patterns.iter().all(|(a, _)| (1..=255).contains(&a.len()))
        {
            dependents.resize_with(n * colors, Vec::new);
            remaining.resize(bits, 0);
            for (id, r) in rules.iter().enumerate() {
                let [rx, ry, rz] = r.im;
                if rx > mx || ry > my || rz > mz {
                    continue;
                }
                crate::check()?;
                for z in 0..=mz - rz {
                    for y in 0..=my - ry {
                        for x in 0..=mx - rx {
                            let base = x + mx * (y + my * z);
                            for &(c, off) in &patterns[id].0 {
                                dependents[c * n + base + off].push((id * n + base) as u32);
                            }
                        }
                    }
                }
            }
        }
        Ok(Self {
            dependents,
            remaining,
            dim,
            n,
            seen,
            candidates,
            patterns,
            queue: VecDeque::new(),
        })
    }

    pub(crate) fn forward(&mut self, p: &mut [Vec<i32>], state: &[u8]) -> R<()> {
        for row in p.iter_mut() {
            row.fill(-1);
        }
        for (i, &c) in state.iter().enumerate() {
            p[c as usize][i] = 0;
        }
        if self.dependents.is_empty() {
            return self.propagate(p);
        }
        let n = self.n;
        for (counts, (test, _)) in self.remaining.chunks_exact_mut(n).zip(&self.patterns) {
            counts.fill(test.len() as u8);
        }
        self.queue.clear();
        self.queue.extend(
            state
                .iter()
                .enumerate()
                .map(|(i, &c)| (i as u32) << 5 | c as u32),
        );
        let mut work = 0;
        while let Some(key) = self.queue.pop_front() {
            let c = (key & 31) as usize;
            let i = (key >> 5) as usize;
            let list = &self.dependents[c * n + i];
            work += list.len();
            if work >= 65536 {
                crate::check()?;
                work = 0;
            }
            for &dest in list {
                let dest = dest as usize;
                self.remaining[dest] -= 1;
                if self.remaining[dest] == 0 {
                    let t = p[c][i] + 1;
                    let base = dest % n;
                    for &(v, offset) in &self.patterns[dest / n].1 {
                        let j = base + offset;
                        if p[v][j] == -1 {
                            p[v][j] = t;
                            if !self.dependents[v * n + j].is_empty() {
                                self.queue.push_back(((j as u32) << 5) | v as u32);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn propagate(&mut self, p: &mut [Vec<i32>]) -> R<()> {
        let [mx, my, _] = self.dim;
        let n = self.n;
        let candidates = &self.candidates;
        let patterns = &self.patterns;
        let seen = &mut self.seen;
        seen.fill(0);
        // Process time zero directly to avoid queuing every initial possibility.
        // Later entries fit in one word (24 cell bits + 5 color bits).
        let queue = &mut self.queue;
        queue.clear();
        let mut work = 0usize;
        let mut visit =
            |p: &mut [Vec<i32>], c: usize, i: usize, queue: &mut VecDeque<u32>| -> R<()> {
                let t = p[c][i];
                let (x, y, z) = (i % mx, i / mx % my, i / mx / my);
                for &(id, [xmax, ymax, zmax], shifts) in &candidates[c] {
                    work += shifts.len();
                    if work >= 65536 {
                        crate::check()?;
                        work = 0;
                    }
                    for &[dx, dy, dz] in shifts {
                        let sx = x.wrapping_sub(dx);
                        let sy = y.wrapping_sub(dy);
                        let sz = z.wrapping_sub(dz);
                        if sx > xmax || sy > ymax || sz > zmax {
                            continue;
                        }
                        let base = sx + mx * (sy + my * sz);
                        let key = id * n + base;
                        let bit = 1u64 << (key % 64);
                        let word = &mut seen[key / 64];
                        if *word & bit != 0 {
                            continue;
                        }
                        let (test, write) = &patterns[id];
                        if test
                            .iter()
                            .any(|&(v, offset)| p[v][base + offset] as u32 > t as u32)
                        {
                            continue;
                        }
                        *word |= bit;
                        for &(v, offset) in write {
                            let j = base + offset;
                            if p[v][j] == -1 {
                                p[v][j] = t + 1;
                                if !candidates[v].is_empty() {
                                    queue.push_back(((j as u32) << 5) | v as u32);
                                }
                            }
                        }
                    }
                }
                Ok(())
            };
        for c in 0..p.len() {
            if candidates[c].is_empty() {
                continue;
            }
            for i in 0..n {
                if p[c][i] == 0 {
                    visit(p, c, i, queue)?;
                }
            }
        }
        while let Some(key) = queue.pop_front() {
            visit(p, (key & 31) as usize, (key >> 5) as usize, queue)?;
        }
        Ok(())
    }
}

pub(crate) fn goal(present: &[u8], future: &[u32]) -> bool {
    present
        .iter()
        .zip(future)
        .all(|(&v, &mask)| mask & (1u32 << v) != 0)
}

pub(crate) fn forward_pointwise(p: &[Vec<i32>], future: &[u32]) -> i32 {
    let mut sum = 0i32;
    for (i, &mask) in future.iter().enumerate() {
        // Preserve the original search cutoff of 1000, even for reachable cells.
        let mut min = 1000u32;
        let mut bits = mask;
        while bits != 0 {
            let c = bits.trailing_zeros() as usize;
            if c >= p.len() {
                break;
            }
            min = min.min(p[c][i] as u32);
            if min == 0 {
                break;
            }
            bits &= bits - 1;
        }
        if min == 1000 {
            return -1;
        }
        sum = sum.wrapping_add(min as i32);
    }
    sum
}

pub(crate) fn backward_pointwise(p: &[Vec<i32>], present: &[u8]) -> i32 {
    let mut sum = 0i32;
    for (i, &c) in present.iter().enumerate() {
        let t = p[c as usize][i];
        if t < 0 {
            return -1;
        }
        sum = sum.wrapping_add(t);
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_and_sparse_forward_agree() -> R<()> {
        let x = xml::parse(r#"<one values="BWR" in="*WB/R*B" out="***/*RR"/>"#)?;
        let g = Grid::load(&x, [4, 3, 1])?;
        let rules = rule::load(&x, &g, &g, 255, &Assets::new(std::path::Path::new(".")))?;
        let mut fast = Propagator::new(g.dim, 3, &rules, false)?;
        let mut reference = Propagator::new(g.dim, 3, &rules, false)?;
        assert!(!fast.dependents.is_empty());
        reference.dependents.clear();
        let mut a = vec![vec![0; 12]; 3];
        let mut b = a.clone();
        for mask in 0..256 {
            let mut state = [0; 12];
            state[0] = 2;
            for i in 0..8 {
                state[i + 1] = ((mask >> i) & 1) as u8;
            }
            fast.forward(&mut a, &state)?;
            reference.forward(&mut b, &state)?;
            assert_eq!(a, b);
        }
        Ok(())
    }

    #[test]
    fn observed_growth_matches_both_directions() -> R<()> {
        let x = xml::parse(
            r#"<one values="BW" in="WB" out="WW" symmetry="()"><observe value="B" to="W"/></one>"#,
        )?;
        let g = Grid::load(&x, [4, 1, 1])?;
        let rules = rule::load(&x, &g, &g, 1, &Assets::new(std::path::Path::new(".")))?;
        let mut p = vec![vec![0; 4]; 2];
        let mut state = [1, 0, 0, 0];
        let mut future = [0; 4];
        let obs = load(&x, &g)?;
        assert!(future_set_present(&mut future, &mut state, &obs));
        assert_eq!(future, [2; 4]);
        assert!(!goal(&state, &future));
        let mut prop = Propagator::new(g.dim, p.len(), &rules, false)?;
        prop.forward(&mut p, &state)?;
        assert_eq!(p[1], [0, 1, 2, 3]);
        assert_eq!(forward_pointwise(&p, &future), 6);
        prop.forward(&mut p, &[0, 1, 0, 0])?;
        assert_eq!(p[1], [-1, 0, 1, 2]);
        backward(&mut p, &future, g.dim, &rules)?;
        assert_eq!(p[0], [-1, 1, 1, 1]);
        assert_eq!(backward_pointwise(&p, &state), 3);
        assert!(!future_set_present(&mut future, &mut [1; 4], &obs));
        assert_eq!(forward_pointwise(&[vec![1000]], &[1]), -1);
        Ok(())
    }
}
