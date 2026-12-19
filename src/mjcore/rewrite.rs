// Adapted from MarkovJunior, Maxim Gumin (2022), MIT.
use super::*;

#[derive(PartialEq, Eq, Copy, Clone)]
enum Mode {
    One,
    All,
    Parallel,
}

#[derive(Default)]
struct Matches {
    // A compressed (rule id, start cell) and one occupancy bit per possible pair.
    pairs: Vec<u32>,
    mask: Vec<u64>,
    pending: Vec<u8>,
    parallel_count: usize,
    max_pairs: usize,
}

struct Rewrite {
    mode: Mode,
    rules: Vec<Rule>,
    outputs: Vec<Vec<(usize, u8)>>,
    tests: Vec<Vec<(usize, u32)>>,
    fields: Vec<Option<field::Field>>,
    observations: Vec<Option<observation::Observation>>,
    potentials: Vec<Vec<i32>>,
    future: Vec<u32>,
    future_computed: bool,
    search: bool,
    limit: i32,
    depth: f64,
    trajectory: Option<Vec<Vec<u8>>>,
    temperature: f64,
    steps: i32,
    counter: usize,
    last_turn: Option<usize>,
    matches: Matches,
    occupied: Vec<u8>,
}

pub(crate) fn load(x: &Xml, g: &Grid, parent: Sym, a: &Assets) -> R<Box<dyn Action>> {
    let sym = symmetry::get(g.dim[2] == 1, x.attr("symmetry"), parent)?;
    let mode = match x.name.as_str() {
        "one" => Mode::One,
        "all" => Mode::All,
        "prl" => Mode::Parallel,
        _ => return Err("expected one, all or prl".into()),
    };
    let mut rules = vec![];
    let mut children = x.children.iter().filter(|r| r.name == "rule").peekable();
    if children.peek().is_none() {
        rules = rule::load(x, g, g, sym, a)?;
    } else {
        for child in children {
            rules.extend(rule::load(child, g, g, sym, a)?);
        }
    }
    let mut outputs = vec![];
    let mut tests = vec![];
    let any = g.waves[&'*'];
    for rule in &rules {
        if rule.im != rule.om || rule.im.contains(&0) {
            return Err("nonmatching rewrite dimensions".into());
        }
        let [nx, ny, _] = rule.om;
        // Precompile contiguous-grid offsets for non-wildcard tests only.
        #[allow(clippy::filter_map_bool_then)]
        tests.push(
            rule.input
                .iter()
                .enumerate()
                .filter_map(|(i, &mask)| {
                    (mask != any).then(|| (g.index(i % nx, i / nx % ny, i / nx / ny), mask))
                })
                .collect(),
        );
        #[allow(clippy::filter_map_bool_then)]
        outputs.push(
            rule.output
                .iter()
                .enumerate()
                .filter_map(|(i, &v)| {
                    (v != 255).then(|| (g.index(i % nx, i / nx % ny, i / nx / ny), v))
                })
                .collect(),
        );
    }
    let fields = field::load(x, g)?;
    let observations = observation::load(x, g)?;
    let search = !observations.is_empty() && x.flag("search", false)?;
    if search && g.dim[2] != 1 {
        return Err("rewrite search requires a 2D grid".into());
    }
    let with_potentials = !fields.is_empty() || (!observations.is_empty() && !search);
    let bits = if mode == Mode::Parallel {
        0
    } else {
        rules
            .len()
            .checked_mul(g.len())
            .ok_or("match mask overflow")?
    };
    if bits > u32::MAX as usize {
        return Err("rewrite mask exceeds 32-bit pair index".into());
    }
    let fixed = bits.div_ceil(64) * 8
        + g.len()
            * (usize::from(mode != Mode::One)
                + usize::from(!observations.is_empty()) * 4
                + usize::from(with_potentials) * 4 * g.chars.len());
    let remaining = (512usize << 20)
        .checked_sub(fixed)
        .ok_or("rewrite buffers exceed 512 MiB")?;
    let mut matches = Matches::default();
    // Weighted All also sorts a stable list of (match, score) pairs.
    let cost = if mode == Mode::All && with_potentials {
        4 + 2 * std::mem::size_of::<(u32, f64)>()
    } else {
        4
    };
    matches.max_pairs = remaining / cost;
    if mode == Mode::Parallel {
        matches.pending.resize(g.len(), 0);
    } else {
        matches.mask.resize(bits.div_ceil(64), 0);
    }
    let mut potentials = vec![];
    if with_potentials {
        potentials = vec![vec![0; g.len()]; g.chars.len()];
    }
    let future = if observations.is_empty() {
        vec![]
    } else {
        vec![0; g.len()]
    };
    Ok(Box::new(Rewrite {
        mode,
        rules,
        outputs,
        tests,
        fields,
        observations,
        potentials,
        future,
        search,
        limit: x.get("limit", -1)?,
        depth: x.get("depthCoefficient", 0.5)?,
        temperature: x.get("temperature", 0.)?,
        steps: x.get("steps", 0)?,
        counter: 0,
        last_turn: None,
        trajectory: None,
        future_computed: false,
        matches,
        occupied: if mode == Mode::All {
            vec![0; g.len()]
        } else {
            vec![]
        },
    }))
}

impl Matches {
    fn clear(&mut self, pair: u32) {
        self.mask[pair as usize >> 6] &= !(1u64 << (pair & 63));
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn probe(
        &mut self,
        ctx: &mut Ctx,
        rule: &Rule,
        id: usize,
        outputs: &[(usize, u8)],
        tests: &[(usize, u32)],
        pos: [usize; 3],
        incremental: bool,
    ) -> R<()> {
        let [x, y, z] = pos;
        let [mx, my, mz] = ctx.grid.dim;
        let [nx, ny, nz] = rule.im;
        let value = ctx.grid.state[ctx.grid.index(x, y, z)] as usize;
        for &[dx, dy, dz] in &rule.ishifts[value] {
            if x < dx || y < dy || z < dz {
                continue;
            }
            let (u, v, w) = (x - dx, y - dy, z - dz);
            if u + nx > mx || v + ny > my || w + nz > mz {
                continue;
            }
            let start = ctx.grid.index(u, v, w);
            let pair = id * ctx.grid.len() + start;
            if incremental && self.mask[pair >> 6] & (1u64 << (pair & 63)) != 0 {
                continue;
            }
            if rule.input.len() > 1
                && tests
                    .iter()
                    .any(|&(off, mask)| mask & (1u32 << ctx.grid.state[start + off]) == 0)
            {
                continue;
            }
            self.add(ctx, rule, outputs, start, pair)?;
        }
        Ok(())
    }

    #[inline]
    fn add(
        &mut self,
        ctx: &mut Ctx,
        rule: &Rule,
        outputs: &[(usize, u8)],
        start: usize,
        pair: usize,
    ) -> R<()> {
        if self.pending.is_empty() {
            self.mask[pair >> 6] |= 1u64 << (pair & 63);
            if self.pairs.len() == self.pairs.capacity() {
                let n = self.pairs.len();
                if n >= self.max_pairs {
                    return Err("rewrite match list exceeds 512 MiB".into());
                }
                self.pairs
                    .try_reserve_exact(n.max(8).min(self.max_pairs - n))
                    .map_err(|_| "rewrite match overflow")?;
            }
            self.pairs.push(pair as u32);
        } else if ctx.rng.double() <= rule.p {
            for &(off, val) in outputs {
                let i = start + off;
                if ctx.grid.state[i] != val {
                    self.pending[i] = val;
                    ctx.changes.push(i);
                    if ctx.changes.len() & 65535 == 0 {
                        ctx.check()?;
                    }
                }
            }
            self.parallel_count += 1;
        }
        Ok(())
    }
}

impl Rewrite {
    fn prepare(&mut self, ctx: &mut Ctx) -> R<bool> {
        if !self.observations.is_empty() && !self.future_computed {
            if !observation::future_set_present(
                &mut self.future,
                &mut ctx.grid.state,
                &self.observations,
            ) {
                return Ok(false);
            }
            self.future_computed = true;
            if self.search {
                for _ in 0..if self.limit < 0 { 1 } else { 20 } {
                    let seed = ctx.rng.int();
                    self.trajectory = search::run(
                        ctx,
                        &self.future,
                        &self.rules,
                        self.mode == Mode::All,
                        self.limit,
                        self.depth,
                        seed,
                    )?;
                    if self.trajectory.is_some() {
                        break;
                    }
                }
                ctx.solver_failed |= self.trajectory.is_none();
            } else {
                observation::backward(
                    &mut self.potentials,
                    &self.future,
                    ctx.grid.dim,
                    &self.rules,
                )?;
            }
        }
        let m = &mut self.matches;
        if let Some(turn) = self.last_turn {
            for k in ctx.first[turn]..ctx.changes.len() {
                if k & 4095 == 0 {
                    ctx.check()?;
                }
                let pos = ctx.grid.xyz(ctx.changes[k]);
                for (id, r) in self.rules.iter().enumerate() {
                    m.probe(ctx, r, id, &self.outputs[id], &self.tests[id], pos, true)?;
                }
            }
        } else {
            m.pairs.clear();
            m.parallel_count = 0;
            let [mx, my, mz] = ctx.grid.dim;
            for (id, r) in self.rules.iter().enumerate() {
                let [nx, ny, nz] = r.im;
                let base = id * ctx.grid.len();
                let outputs = &self.outputs[id];
                // A full scan has a known order. For a domino anchored at
                // the odd cell, try the forward origin before the backward one.
                if let [mask] = r.input.as_slice() {
                    for i in 0..ctx.grid.len() {
                        if i & 65535 == 0 {
                            ctx.check()?;
                        }
                        if mask & (1u32 << ctx.grid.state[i]) != 0 {
                            m.add(ctx, r, outputs, i, base + i)?;
                        }
                    }
                    continue;
                }
                if let [a, b] = r.input.as_slice()
                    && nz == 1
                {
                    let stride = if nx == 2 { 1 } else { mx };
                    for z in 0..mz {
                        for y in (ny - 1..my).step_by(ny) {
                            ctx.check()?;
                            let row = ctx.grid.index(0, y, z);
                            for x in (nx - 1..mx).step_by(nx) {
                                let i = row + x;
                                let bit = 1u32 << ctx.grid.state[i];
                                if bit & a != 0
                                    && x + nx <= mx
                                    && y + ny <= my
                                    && b & (1u32 << ctx.grid.state[i + stride]) != 0
                                {
                                    m.add(ctx, r, outputs, i, base + i)?;
                                }
                                if bit & b != 0 && a & (1u32 << ctx.grid.state[i - stride]) != 0 {
                                    m.add(ctx, r, outputs, i - stride, base + i - stride)?;
                                }
                            }
                        }
                    }
                    continue;
                }
                for z in (nz - 1..mz).step_by(nz) {
                    for (row, y) in (ny - 1..my).step_by(ny).enumerate() {
                        if row & 63 == 0 {
                            ctx.check()?;
                        }
                        for x in (nx - 1..mx).step_by(nx) {
                            m.probe(
                                ctx,
                                r,
                                id,
                                &self.outputs[id],
                                &self.tests[id],
                                [x, y, z],
                                false,
                            )?;
                        }
                    }
                }
            }
        }
        let mut computed = false;
        let mut success = false;
        for (c, f) in self.fields.iter().enumerate() {
            if let Some(f) = f
                && (self.counter == 0 || f.recompute)
            {
                let ok = f.compute(&mut self.potentials[c], &ctx.grid);
                if !ok && f.essential {
                    return Ok(false);
                }
                computed = true;
                success |= ok;
            }
        }
        Ok(!computed || success)
    }

    fn score(&self, ctx: &mut Ctx, pair: u32, first: &mut Option<f64>) -> Option<f64> {
        let count = ctx.grid.len();
        let h = field::delta(
            &ctx.grid,
            &self.rules[pair as usize / count],
            ctx.grid.xyz(pair as usize % count),
            &self.fields,
            &self.potentials,
        )? as f64;
        let baseline = *first.get_or_insert(h);
        let u = ctx.rng.double();
        Some(if self.temperature > 0. {
            u.powf(((h - baseline) / self.temperature).exp())
        } else {
            -h + 0.001 * u
        })
    }

    fn one(&mut self, ctx: &mut Ctx) -> Option<u32> {
        let n = ctx.grid.len();
        if self.potentials.is_empty() {
            let m = &mut self.matches;
            while !m.pairs.is_empty() {
                let i = ctx.rng.next(m.pairs.len());
                let p = m.pairs.swap_remove(i);
                m.clear(p);
                if self.rules[p as usize / n].matches(&ctx.grid, ctx.grid.xyz(p as usize % n)) {
                    return Some(p);
                }
            }
            return None;
        }
        if !self.observations.is_empty() && observation::goal(&ctx.grid.state, &self.future) {
            self.future_computed = false;
            return None;
        }
        let mut best = None;
        let mut max = -1000.;
        let mut first = None;
        let mut k = 0;
        while k < self.matches.pairs.len() {
            let p = self.matches.pairs[k];
            if !self.rules[p as usize / n].matches(&ctx.grid, ctx.grid.xyz(p as usize % n)) {
                self.matches.clear(p);
                self.matches.pairs.swap_remove(k);
                continue;
            }
            if let Some(key) = self.score(ctx, p, &mut first)
                && key > max
            {
                max = key;
                best = Some(p);
            }
            k += 1;
        }
        best
    }

    fn all(&mut self, ctx: &mut Ctx) {
        if self.potentials.is_empty() {
            // All consumes the whole list. Shuffle matches in place with the
            // same ascending draw order as the reference index permutation.
            for i in 0..self.matches.pairs.len() {
                self.matches.pairs.swap(i, ctx.rng.next(i + 1));
            }
        } else {
            let mut first = None;
            let mut ranked: Vec<_> = self
                .matches
                .pairs
                .iter()
                .filter_map(|&p| self.score(ctx, p, &mut first).map(|key| (p, key)))
                .collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            self.matches.pairs.clear();
            self.matches.pairs.extend(ranked.into_iter().map(|v| v.0));
        }
        let n = ctx.grid.len();
        let start = ctx.changes.len();
        for k in 0..self.matches.pairs.len() {
            let p = self.matches.pairs[k];
            self.matches.clear(p);
            let base = p as usize % n;
            let outputs = &self.outputs[p as usize / n];
            if outputs.iter().any(|&(o, _)| self.occupied[base + o] != 0) {
                continue;
            }
            for &(o, v) in outputs {
                self.occupied[base + o] = 1;
                ctx.change(base + o, v);
            }
        }
        for &i in &ctx.changes[start..] {
            self.occupied[i] = 0;
        }
        self.matches.pairs.clear();
    }
}

impl Action for Rewrite {
    fn restart(&mut self) {
        self.matches.pairs.clear();
        self.matches.mask.fill(0);
        self.matches.pending.fill(0);
        self.trajectory = None;
    }
    fn reset(&mut self) {
        self.last_turn = None;
        self.counter = 0;
        self.future_computed = false;
        // A failed field computation can discard the previous candidate list
        // without clearing its bits. Reset the entire mask as in OneNode.
        if self.mode == Mode::One && !self.matches.pairs.is_empty() {
            self.matches.pairs.clear();
            self.matches.mask.fill(0);
        }
    }
    fn go(&mut self, ctx: &mut Ctx) -> R<bool> {
        if self.steps > 0 && self.counter >= self.steps as usize {
            return Ok(false);
        }
        if !self.prepare(ctx)? {
            return Ok(false);
        }
        if self.mode == Mode::Parallel {
            for &i in &ctx.changes[ctx.first[ctx.counter]..] {
                ctx.grid.state[i] = self.matches.pending[i];
            }
            self.counter += 1;
            return Ok(self.matches.parallel_count > 0);
        }
        self.last_turn = Some(ctx.counter);
        if let Some(path) = &self.trajectory {
            let Some(frame) = path.get(self.counter) else {
                return Ok(false);
            };
            ctx.grid.state.copy_from_slice(frame);
        } else if self.mode == Mode::One {
            let Some(p) = self.one(ctx) else {
                return Ok(false);
            };
            let n = ctx.grid.len();
            for &(off, v) in &self.outputs[p as usize / n] {
                let i = p as usize % n + off;
                if ctx.grid.state[i] != v {
                    ctx.change(i, v);
                }
            }
        } else if self.matches.pairs.is_empty() {
            return Ok(false);
        } else {
            self.all(ctx);
        }
        self.counter += 1;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_growth_matches_reference() -> R<()> {
        // Upstream Growth.xml, grid after seven successful applications.
        let assets = Assets::new(std::path::Path::new("."));
        let mut p = Program::load(
            r#"<one values="BW" origin="True" in="WB" out="WW"/>"#,
            [5, 5, 1],
            &assets,
        )?;
        for _ in 0..2 {
            let ctx = p.run(42, 7, false)?;
            assert_eq!(
                ctx.grid.state,
                [
                    0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0
                ]
            );
        }
        Ok(())
    }

    #[test]
    fn parallel_reads_old_state_and_all_rejects_overlap() -> R<()> {
        let assets = Assets::new(std::path::Path::new("."));
        let mut p = Program::load(
            r#"<prl values="BW" origin="True" in="WB" out="WW"/>"#,
            [5, 1, 1],
            &assets,
        )?;
        assert_eq!(p.run(1, 1, false)?.grid.state, [0, 1, 1, 1, 0]);
        let mut a = Program::load(r#"<all values="BW" in="BB" out="WW"/>"#, [3, 1, 1], &assets)?;
        assert_eq!(
            a.run(1, 1, false)?
                .grid
                .state
                .iter()
                .filter(|&&v| v == 1)
                .count(),
            2
        );
        Ok(())
    }

    #[test]
    fn failed_fields_do_not_leave_matches_across_reset() -> R<()> {
        let x = xml::parse(
            r#"<one values="BRWG" in="B" out="R"><field for="R" to="W" on="BR" recompute="True"/></one>"#,
        )?;
        let g = Grid::load(&x, [3, 1, 1])?;
        let mut action = load(&x, &g, !0, &Assets::new(std::path::Path::new(".")))?;
        let mut ctx = Ctx {
            grid: g,
            rng: Rng::new(0),
            changes: vec![],
            first: vec![0],
            counter: 0,
            gif: false,
            solver_failed: false,
        };
        for state in [[0, 0, 3], [3, 0, 3]] {
            ctx.grid.state.copy_from_slice(&state);
            assert!(!action.go(&mut ctx)?);
        }
        action.reset();
        ctx.grid.state.copy_from_slice(&[3, 0, 2]);
        assert!(action.go(&mut ctx)?);
        ctx.change(0, 0);
        assert!(action.go(&mut ctx)?);
        assert_eq!(ctx.grid.state, [1, 1, 2]);
        Ok(())
    }

    #[test]
    fn failed_parallel_field_cannot_leak_into_next_run() -> R<()> {
        let assets = Assets::new(std::path::Path::new("."));
        let make = || {
            Program::load(
                r#"<sequence values="BWR">
          <prl in="B" out="W"><field for="W" to="R" on="B" essential="True"/></prl>
          <prl in="B" out="W" p="0.5"/>
        </sequence>"#,
                [8, 8, 1],
                &assets,
            )
        };
        let mut p = make()?;
        p.run(1, 1, false)?;
        assert_eq!(
            p.run(2, 1, false)?.grid.state,
            make()?.run(2, 1, false)?.grid.state
        );
        Ok(())
    }
}
