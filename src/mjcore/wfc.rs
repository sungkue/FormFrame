// Port of MarkovJunior WaveFunctionCollapse.cs, Copyright (c) 2022 Maxim Gumin, MIT.
use super::*;

#[allow(clippy::type_complexity)]
pub(crate) struct Spec {
    pub grid: Grid,
    pub n: usize,
    pub periodic: bool,
    pub weights: Vec<f64>,
    pub propagator: Vec<Vec<Vec<usize>>>,
    pub map: std::collections::HashMap<u8, Vec<bool>>,
    pub update: Box<dyn Fn(&[bool], &mut Grid) -> R<()>>,
}

const OPPOSITE: [usize; 6] = [2, 3, 0, 1, 5, 4];
const LIMIT: usize = 1 << 24;

pub(crate) fn load(x: &Xml, g: &Grid, sym: Sym, a: &Assets) -> R<(Box<dyn Action>, Grid)> {
    let spec = if x.attr("sample").is_some() {
        overlap::load(x, g, sym, a)?
    } else {
        tile::load(x, g, sym, a)?
    };
    build(x, g, spec)
}

fn build(x: &Xml, g: &Grid, spec: Spec) -> R<(Box<dyn Action>, Grid)> {
    let p = spec.weights.len();
    let d = spec.propagator.len();
    let shannon = x.flag("shannon", false)?;
    if !(1..=u16::MAX as usize).contains(&p)
        || g.len() > LIMIT / p
        || g.len() == 0
        || !matches!(d, 4 | 6)
        || spec.n == 0
        || spec.n > LIMIT
        || spec.weights.iter().any(|&w| !w.is_finite() || w < 0.)
        || spec.map.values().any(|v| v.len() != p)
        || spec.propagator.iter().any(|row| row.len() != p)
    {
        return Err("invalid WFC dimensions, weights or constraints".into());
    }
    let mut entries = 0usize;
    let mut template = Vec::with_capacity(p * d);
    #[allow(clippy::needless_range_loop)]
    for t in 0..p {
        for &opp in &OPPOSITE[..d] {
            let neighbors = &spec.propagator[opp][t];
            entries = entries.saturating_add(neighbors.len());
            if entries > LIMIT || neighbors.len() > p || neighbors.iter().any(|&n| n >= p) {
                return Err("invalid or oversized WFC adjacency".into());
            }
            template.push(neighbors.len() as u16);
        }
    }
    let mut weights_log = Vec::new();
    let mut initial = Entropy::default();
    if shannon {
        for &w in &spec.weights {
            let log = w * w.ln();
            initial.sum += w;
            initial.weight_log += log;
            weights_log.push(log);
        }
        initial.value = initial.sum.ln() - initial.weight_log / initial.sum;
    }
    let output = spec.grid.clone();
    let tries = x.get("tries", 1000usize)?;
    let action = Collapse {
        spec,
        template,
        weights_log,
        initial,
        tries,
        dim: g.dim,
        phase: Phase::Start,
    };
    Ok((Box::new(action), output))
}

#[derive(Clone, Copy, Default)]
struct Entropy {
    sum: f64,
    weight_log: f64,
    value: f64,
}

#[derive(Default, Clone)]
struct Wave {
    data: Vec<bool>,
    compatible: Vec<u16>,
    remaining: Vec<u16>,
    entropy: Vec<Entropy>,
    stack: Vec<u32>,
}

enum Phase {
    Start,
    Failed,
    Frames(Box<(Wave, Rng)>),
    Solved(Vec<bool>, usize),
    Done,
}

struct Collapse {
    spec: Spec,
    template: Vec<u16>,
    weights_log: Vec<f64>,
    initial: Entropy,
    tries: usize,
    dim: [usize; 3],
    phase: Phase,
}

impl Collapse {
    fn initialize(&self, w: &mut Wave, ctx: &Ctx) -> R<bool> {
        let p = self.spec.weights.len();
        let cells = ctx.grid.len();
        w.stack.clear();
        w.data.clear();
        w.data.resize(cells * p, true);
        w.remaining.clear();
        w.remaining.resize(cells, p as u16);
        w.compatible.clear();
        w.compatible.reserve(cells * self.template.len());
        if !self.weights_log.is_empty() {
            w.entropy.clear();
            w.entropy.resize(cells, self.initial);
        }
        for (i, &v) in ctx.grid.state.iter().enumerate() {
            if i % 4096 == 0 {
                ctx.check()?;
            }
            w.compatible.extend_from_slice(&self.template);
            if let Some(start) = self.spec.map.get(&v) {
                for (t, &allowed) in start.iter().enumerate() {
                    if !allowed {
                        self.ban(w, i, t);
                    }
                }
            }
        }
        self.propagate(w, ctx)
    }

    fn ban(&self, w: &mut Wave, i: usize, t: usize) {
        let slot = i * self.spec.weights.len() + t;
        if !w.data[slot] {
            return;
        }
        w.data[slot] = false;
        w.stack.push(slot as u32);
        w.remaining[i] -= 1;
        if !self.weights_log.is_empty() {
            let e = &mut w.entropy[i];
            e.value += e.weight_log / e.sum - e.sum.ln();
            e.sum -= self.spec.weights[t];
            e.weight_log -= self.weights_log[t];
            e.value -= e.weight_log / e.sum - e.sum.ln();
        }
    }

    fn propagate(&self, w: &mut Wave, ctx: &Ctx) -> R<bool> {
        let p = self.spec.weights.len();
        let dirs = self.spec.propagator.len();
        let [mx, my, mz] = self.dim;
        let n = self.spec.n as isize;
        let mut checks = 0;
        while let Some(slot) = w.stack.pop() {
            checks += 1;
            if checks % 4096 == 0 {
                ctx.check()?;
            }
            let i = slot as usize / p;
            let t = slot as usize % p;
            let x = (i % mx) as isize;
            let y = (i / mx % my) as isize;
            let z = (i / (mx * my)) as isize;
            let adjacent = [
                (x + 1, y, z),
                (x, y + 1, z),
                (x - 1, y, z),
                (x, y - 1, z),
                (x, y, z + 1),
                (x, y, z - 1),
            ];
            for (d, &(x, y, z)) in adjacent[..dirs].iter().enumerate() {
                if !self.spec.periodic
                    && (x < 0
                        || y < 0
                        || z < 0
                        || x + n > mx as isize
                        || y + n > my as isize
                        || z >= mz as isize)
                {
                    continue;
                }
                let wrap = |u: isize, b: usize| {
                    if u < 0 {
                        b - 1
                    } else if u == b as isize {
                        0
                    } else {
                        u as usize
                    }
                };
                let j = wrap(x, mx) + mx * (wrap(y, my) + my * wrap(z, mz));
                for &other in &self.spec.propagator[d][t] {
                    let idx = j * p + other;
                    // Each support can be lost at most once. Previously banned
                    // entries are ignored by ban(), so no extra mask probe here.
                    let count = &mut w.compatible[idx * dirs + d];
                    *count = count.wrapping_sub(1);
                    if *count == 0 {
                        self.ban(w, j, other);
                    }
                }
            }
        }
        // Match the upstream contradiction test, which inspects cell zero.
        Ok(w.remaining[0] > 0)
    }

    fn next(&self, w: &Wave, r: &mut Rng) -> Option<usize> {
        let mut min = 1e4;
        let mut best = None;
        let [mx, my, _] = self.dim;
        for (i, &remaining) in w.remaining.iter().enumerate() {
            if remaining < 2 {
                continue;
            }
            if !self.spec.periodic
                && self.spec.n > 1
                && (i % mx + self.spec.n > mx || i / mx % my + self.spec.n > my)
            {
                continue;
            }
            let entropy = if w.entropy.is_empty() {
                remaining as f64
            } else {
                w.entropy[i].value
            };
            if entropy <= min {
                let noisy = entropy + 1e-6 * r.double();
                if noisy < min {
                    min = noisy;
                    best = Some(i);
                }
            }
        }
        best
    }

    fn observe(&self, w: &mut Wave, r: &mut Rng, i: usize) {
        let weights = &self.spec.weights;
        let p = weights.len();
        let possible = &w.data[i * p..(i + 1) * p];
        let total = weights
            .iter()
            .zip(possible)
            .filter(|&(_, ok)| *ok)
            .map(|(&v, _)| v)
            .sum::<f64>();
        let threshold = r.double() * total;
        let mut partial = 0.;
        let chosen = weights
            .iter()
            .enumerate()
            .position(|(t, &v)| {
                if possible[t] {
                    partial += v;
                }
                partial >= threshold
            })
            .unwrap_or(0);
        for t in 0..p {
            if t != chosen {
                self.ban(w, i, t);
            }
        }
    }

    fn solve(&self, ctx: &mut Ctx) -> R<Phase> {
        let mut w = Wave::default();
        if ctx.grid.dim != self.dim {
            return Err("WFC expected its input grid".into());
        }
        if !self.initialize(&mut w, ctx)? {
            return Ok(Phase::Failed);
        }
        // Cache only on a retry. Large waves are rebuilt to avoid doubling peak memory.
        let mut snapshot: Option<Wave> = None;
        'retry: for attempt in 0..self.tries {
            ctx.check()?;
            if let Some(base) = snapshot.as_ref() {
                w.data.clone_from(&base.data);
                w.remaining.clone_from(&base.remaining);
                w.entropy.clone_from(&base.entropy);
                w.compatible.clone_from(&base.compatible);
                w.stack.clear();
            } else if attempt > 0 {
                self.initialize(&mut w, ctx)?;
                if w.data.len() <= 1 << 20 && attempt + 1 < self.tries {
                    snapshot = Some(w.clone());
                }
            }
            let seed = ctx.rng.int();
            let mut rng = Rng::new(seed);
            let mut steps = 0;
            while let Some(i) = self.next(&w, &mut rng) {
                ctx.check()?;
                self.observe(&mut w, &mut rng, i);
                steps += 1;
                if !self.propagate(&mut w, ctx)? {
                    continue 'retry;
                }
            }
            // The original replays the good seed. Without intermediate frames
            // only the number of steps and final wave are observable.
            if !ctx.gif {
                return Ok(Phase::Solved(w.data, steps));
            }
            self.initialize(&mut w, ctx)?;
            return Ok(Phase::Frames(Box::new((w, Rng::new(seed)))));
        }
        Ok(Phase::Failed)
    }
}

impl Action for Collapse {
    fn aborted(&self) -> bool {
        matches!(self.phase, Phase::Failed)
    }
    fn reset(&mut self) {
        self.phase = Phase::Start;
    }
    fn go(&mut self, ctx: &mut Ctx) -> R<bool> {
        self.phase = match std::mem::replace(&mut self.phase, Phase::Done) {
            Phase::Start | Phase::Failed => {
                let phase = self.solve(ctx)?;
                // Contradictions leave the input grid active and skip WFC children.
                if matches!(phase, Phase::Failed) {
                    self.phase = phase;
                    return Ok(false);
                }
                ctx.grid = self.spec.grid.clone();
                phase
            }
            Phase::Solved(data, 0) => {
                (self.spec.update)(&data, &mut ctx.grid)?;
                Phase::Done
            }
            Phase::Solved(data, left) => Phase::Solved(data, left - 1),
            Phase::Frames(mut replay) => {
                let (w, rng) = replay.as_mut();
                let i = self.next(w, rng);
                if let Some(i) = i {
                    self.observe(w, rng, i);
                    self.propagate(w, ctx)?;
                }
                (self.spec.update)(&w.data, &mut ctx.grid)?;
                if i.is_some() {
                    Phase::Frames(replay)
                } else {
                    Phase::Done
                }
            }
            Phase::Done => return Ok(false),
        };
        Ok(true)
    }
}
#[test]
fn alternating_tiles_replay_and_contradiction() -> R<()> {
    let assets = Assets::new(std::path::Path::new("."));
    let mut p = Program::load(r#"<sequence values="BW"/>"#, [3, 2, 1], &assets)?;
    for gif in [false, true] {
        p.run(42, 1, gif)?;
        let ctx = &mut p.ctx;
        let spec = Spec {
            grid: ctx.grid.clone(),
            n: 1,
            periodic: false,
            weights: vec![1., 1.],
            propagator: vec![vec![vec![1], vec![0]]; 4],
            map: [(1, vec![true, false])].into(),
            update: Box::new(|wave, g| {
                #[allow(clippy::chunks_exact_to_as_chunks)]
                for (v, row) in g.state.iter_mut().zip(wave.chunks_exact(2)) {
                    *v = row[1] as u8;
                }
                Ok(())
            }),
        };
        let mut xml = Xml::default();
        xml.attrs.insert("shannon".into(), "true".into());
        let (mut action, _) = build(&xml, &ctx.grid, spec)?;
        for _ in 0..3 {
            assert!(action.go(ctx)?);
        }
        assert!(!action.go(ctx)?);
        assert!(!action.aborted());
        assert!(ctx.grid.state.windows(2).all(|p| p[0] != p[1]));
        action.reset();
        ctx.grid.state.fill(0);
        ctx.grid.state[0] = 1;
        assert!(action.go(ctx)?);
        assert!(action.go(ctx)?);
        assert!(!action.go(ctx)?);
        assert_eq!(ctx.grid.state, [0, 1, 0, 1, 0, 1]);
        action.reset();
        ctx.grid.state.fill(1);
        assert!(!action.go(ctx)?);
        assert!(action.aborted());
        assert_eq!(ctx.grid.state, [1; 6]);
    }
    Ok(())
}
