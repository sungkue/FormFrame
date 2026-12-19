// Adapted from MarkovJunior Convolution.cs and ConvChain.cs.
// Copyright (C) 2022 Maxim Gumin, MIT license.
use super::*;

pub(crate) fn load(x: &Xml, g: &Grid, sym: Sym, a: &Assets) -> R<Box<dyn Action>> {
    if volume(g.dim)? != g.state.len() || g.chars.len() > 32 {
        return Err("invalid convolution grid".into());
    }
    let steps = x.get("steps", -1i32)?.max(0) as usize;
    if x.name == "convchain" {
        return Ok(Box::new(Chain::load(x, g, sym, a, steps)?));
    }
    let dims = if g.dim[2] == 1 { 2 } else { 3 };
    let order = match (dims, x.req("neighborhood")?) {
        (_, "VonNeumann") => 1,
        (2, "Moore") | (3, "NoCorners") => 2,
        _ => return Err("invalid convolution neighborhood for grid".into()),
    };
    let [w, h, _] = g.dim;
    let mut kernel = Vec::new();
    for z in -1isize..=1 {
        if dims == 2 && z != 0 {
            continue;
        }
        for y in -1isize..=1 {
            for dx in -1isize..=1 {
                if (1..=order).contains(&(dx.abs() + y.abs() + z.abs())) {
                    let offset = dx + w as isize * (y + h as isize * z);
                    kernel.push(([dx, y, z], offset));
                }
            }
        }
    }
    let mut rules: Vec<Vec<Transition>> = (0..g.chars.len()).map(|_| Vec::new()).collect();
    let mut children = x.children.iter().filter(|v| v.name == "rule").peekable();
    let single = children.peek().is_none().then_some(x);
    for r in children.chain(single) {
        let input = g.value(r.get("in", '\0')?)?;
        let output = g.value(r.get("out", '\0')?)?;
        let p = r.get("p", 1f64)?;
        if !p.is_finite() {
            return Err("nonfinite convolution probability".into());
        }
        let (values, mask) = match (r.attr("values"), r.attr("sum")) {
            (None, None) => (vec![], 1),
            (Some(v), Some(s)) => (
                v.chars().map(|c| g.value(c)).collect::<R<Vec<_>>>()?,
                sum_mask(s)?,
            ),
            _ => return Err("convolution values and sum must occur together".into()),
        };
        if input != output {
            rules[input as usize].push(Transition {
                output,
                p,
                values,
                mask,
            });
        }
    }
    Ok(Box::new(Convolution {
        kernel,
        rules,
        steps,
        periodic: x.flag("periodic", false)?,
        counter: 0,
        old: vec![],
    }))
}

fn sum_mask(s: &str) -> R<u32> {
    let mut mask = 0;
    for part in s.split(',') {
        let (a, b) = part.split_once("..").unwrap_or((part, part));
        let parse = |v: &str| {
            v.trim()
                .parse::<u32>()
                .map_err(|_| "invalid convolution sum")
        };
        let (a, b) = (parse(a)?, parse(b)?);
        if b > 27 || a > b {
            return Err("invalid convolution sum interval".into());
        }
        for i in a..=b {
            mask |= 1 << i;
        }
    }
    Ok(mask)
}

struct Transition {
    output: u8,
    p: f64,
    values: Vec<u8>,
    mask: u32,
}
struct Convolution {
    rules: Vec<Vec<Transition>>,
    kernel: Vec<([isize; 3], isize)>,
    periodic: bool,
    steps: usize,
    counter: usize,
    old: Vec<u8>,
}

impl Action for Convolution {
    fn reset(&mut self) {
        self.counter = 0;
        self.old = Vec::new();
    }
    fn go(&mut self, ctx: &mut Ctx) -> R<bool> {
        if self.steps > 0 && self.counter >= self.steps {
            return Ok(false);
        }
        // Read a single byte per cell from the previous generation. A local
        // histogram avoids an entire grid of per-colour count arrays.
        let dims = ctx.grid.dim;
        let [w, h, d] = dims;
        self.old.clone_from(&ctx.grid.state);
        let mut changed = false;
        for i in 0..self.old.len() {
            if i & 0x3fff == 0 {
                ctx.check()?;
            }
            let rules = &self.rules[self.old[i] as usize];
            if rules.is_empty() {
                continue;
            }
            let mut sums = [0u8; 32];
            let mut counted = false;
            for rule in rules {
                if rule.p != 1. && ctx.rng.int() as f64 >= rule.p * (i32::MAX as f64) {
                    continue;
                }
                if !rule.values.is_empty() && !counted {
                    let pos = ctx.grid.xyz(i);
                    let [x, y, z] = pos;
                    if x > 0 && x + 1 < w && y > 0 && y + 1 < h && (d == 1 || (z > 0 && z + 1 < d))
                    {
                        for &(_, offset) in &self.kernel {
                            sums[self.old[i.wrapping_add_signed(offset)] as usize] += 1;
                        }
                    } else {
                        'neighbor: for &(delta, _) in &self.kernel {
                            let mut q = [0; 3];
                            for k in 0..3 {
                                let v = pos[k].wrapping_add_signed(delta[k]);
                                q[k] = if v < dims[k] {
                                    v
                                } else if !self.periodic {
                                    continue 'neighbor;
                                } else if v == dims[k] {
                                    0
                                } else {
                                    dims[k] - 1
                                };
                            }
                            sums[self.old[ctx.grid.index(q[0], q[1], q[2])] as usize] += 1;
                        }
                    }
                    counted = true;
                }
                let total = rule
                    .values
                    .iter()
                    .map(|&v| sums[v as usize] as usize)
                    .sum::<usize>();
                if total < 28 && rule.mask & (1 << total) != 0 {
                    ctx.grid.state[i] = rule.output;
                    changed = true;
                    break;
                }
            }
        }
        self.counter += 1;
        Ok(changed)
    }
}

// Dense weights through n=4. A 5x5 sample has 2^25 possible patterns,
// so store only observed entries for that size.
enum Weights {
    Dense(Vec<f64>),
    Sparse(std::collections::HashMap<u32, f64>),
}
impl Weights {
    fn add(&mut self, k: u32) {
        let w = match self {
            Self::Dense(v) => &mut v[k as usize],
            Self::Sparse(m) => m.entry(k).or_default(),
        };
        *w += 1.;
    }
    fn get(&self, k: u32) -> f64 {
        match self {
            Self::Dense(v) => v[k as usize].max(0.1),
            Self::Sparse(m) => m.get(&k).copied().unwrap_or(0.1),
        }
    }
}
struct Chain {
    steps: usize,
    counter: usize,
    n: usize,
    temperature: f64,
    on: u8,
    colors: [u8; 2],
    weights: Weights,
    substrate: Vec<bool>,
    patterns: Vec<u32>,
}

impl Chain {
    fn load(x: &Xml, g: &Grid, sym: Sym, a: &Assets, steps: usize) -> R<Self> {
        let n = x.get("n", 3usize)?;
        let [w, h, d] = g.dim;
        if d != 1 || !(1..=5).contains(&n) || w < n || h < n {
            return Err("convchain requires a 2D grid at least n x n, n=1..5".into());
        }
        let temperature = x.get("temperature", 1f64)?;
        if !temperature.is_finite() {
            return Err("invalid convchain temperature".into());
        }
        let on = g.value(x.get("on", '\0')?)?;
        let colors = [
            g.value(x.get("black", '\0')?)?,
            g.value(x.get("white", '\0')?)?,
        ];
        let (pixels, [sw, sh, _]) =
            a.bitmap(&format!("resources/samples/{}.png", x.req("sample")?))?;
        if volume([sw, sh, 1])? != pixels.len() || sw == 0 || sh == 0 {
            return Err("invalid convchain bitmap".into());
        }
        let mut weights = if n <= 4 {
            Weights::Dense(vec![0.; 1 << (n * n)])
        } else {
            Weights::Sparse(Default::default())
        };
        // Transform bit positions once. Symmetric patterns intentionally count repeatedly.
        let permutations = symmetry::variants(
            (0..n * n).collect::<Vec<_>>(),
            true,
            sym,
            |p| (0..n * n).map(|i| p[n - 1 - i / n + i % n * n]).collect(),
            |p| (0..n * n).map(|i| p[n - 1 - i % n + i / n * n]).collect(),
            |p| p.clone(),
            |_, _| false,
        );
        for y in 0..sh {
            for x in 0..sw {
                let mut pattern = 0u32;
                for k in 0..n * n {
                    if pixels[(x + k % n) % sw + (y + k / n) % sh * sw] == -1 {
                        pattern |= 1 << k;
                    }
                }
                for perm in &permutations {
                    let mut id = 0;
                    for (i, &j) in perm.iter().enumerate() {
                        id |= ((pattern >> j) & 1) << i;
                    }
                    weights.add(id);
                }
            }
        }
        Ok(Self {
            steps,
            counter: 0,
            n,
            temperature,
            on,
            colors,
            weights,
            substrate: vec![],
            patterns: vec![],
        })
    }
}

impl Action for Chain {
    fn reset(&mut self) {
        self.counter = 0;
        self.substrate = vec![];
        self.patterns = vec![];
    }
    fn go(&mut self, ctx: &mut Ctx) -> R<bool> {
        if self.steps > 0 && self.counter >= self.steps {
            return Ok(false);
        }
        let [w, h, _] = ctx.grid.dim;
        let n = self.n;
        let len = ctx.grid.len();
        self.counter += 1;
        if self.counter == 1 {
            self.substrate.resize(len, false);
            let mut any = false;
            for i in 0..len {
                if i & 0x3fff == 0 {
                    ctx.check()?;
                }
                if ctx.grid.state[i] == self.on {
                    ctx.grid.state[i] = self.colors[ctx.rng.next(2)];
                    self.substrate[i] = true;
                    any = true;
                }
            }
            return Ok(any);
        }
        // Cache the bits for each periodic window. A flip only touches n*n windows.
        // A higher-priority Markov sibling can recolour the grid between steps.
        // Bit zero of each window already snapshots its own cell's whiteness.
        if self.patterns.len() != len
            || self
                .patterns
                .iter()
                .zip(&ctx.grid.state)
                .any(|(&bits, &color)| (bits & 1 != 0) != (color == self.colors[1]))
        {
            self.patterns.clear();
            self.patterns.resize(len, 0);
            for i in 0..len {
                if i & 0x3fff == 0 {
                    ctx.check()?;
                }
                let (x, y) = (i % w, i / w);
                for dy in 0..n {
                    let row = (y + dy) % h * w;
                    for dx in 0..n {
                        if ctx.grid.state[row + (x + dx) % w] == self.colors[1] {
                            self.patterns[i] |= 1 << (dy * n + dx);
                        }
                    }
                }
            }
        }
        let nx = if w < 2 * n - 1 { 2 * n - 1 } else { n };
        let ny = if h < 2 * n - 1 { 2 * n - 1 } else { n };
        for k in 0..len {
            if k & 0x3fff == 0 {
                ctx.check()?;
            }
            let r = ctx.rng.next(len);
            if !self.substrate[r] {
                continue;
            }
            let (x, y) = (r % w, r / w);
            let mut q = 1.;
            let mut windows = [(0usize, 0u32); 25];
            let mut count = 0;
            // Upstream visits a (2n-1) square. Skip windows not containing r,
            // preserving repeated visits when the torus is smaller than 2n-1.
            for sy in 0..ny {
                let dy = (n - 1 + h - sy) % h;
                if dy >= n {
                    continue;
                }
                let row = (y + h - dy) % h * w;
                for sx in 0..nx {
                    let dx = (n - 1 + w - sx) % w;
                    if dx >= n {
                        continue;
                    }
                    let i = row + (x + w - dx) % w;
                    let bit = 1 << (dy * n + dx);
                    if sy < n && sx < n {
                        windows[count] = (i, bit);
                        count += 1;
                    }
                    let id = self.patterns[i];
                    q *= self.weights.get(id ^ bit) / self.weights.get(id);
                }
            }
            if q < 1. {
                if self.temperature != 1. {
                    q = q.powf(1. / self.temperature);
                }
                if q <= ctx.rng.double() {
                    continue;
                }
            }
            let old = ctx.grid.state[r];
            let new = self.colors[usize::from(old == self.colors[0])];
            ctx.grid.state[r] = new;
            // Recolouring a third colour to black leaves the white bit clear.
            if (old == self.colors[1]) != (new == self.colors[1]) {
                for &(i, bit) in &windows[..count] {
                    self.patterns[i] ^= bit;
                }
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sibling_recolour_keeps_periodic_windows_in_sync() {
        let a = Assets::new(std::path::Path::new("."));
        let mut ctx = Program::load(r#"<sequence values="BDAW"/>"#, [8, 8, 1], &a)
            .unwrap()
            .ctx;
        let mut chain = Chain {
            steps: 0,
            counter: 0,
            n: 2,
            temperature: 0.5,
            on: 0,
            colors: [1, 2],
            weights: Weights::Dense(vec![1.; 16]),
            substrate: vec![],
            patterns: vec![],
        };
        chain.go(&mut ctx).unwrap();
        for fill in [1, 3, 2] {
            ctx.grid.state.fill(fill);
            chain.go(&mut ctx).unwrap();
            for (i, &bits) in chain.patterns.iter().enumerate() {
                for k in 0..4 {
                    let x = (i % 8 + k % 2) % 8;
                    let y = (i / 8 + k / 2) % 8;
                    assert_eq!(bits & (1 << k) != 0, ctx.grid.state[x + y * 8] == 2);
                }
            }
        }
    }
    #[test]
    fn stencil_reads_one_generation_in_2d_and_3d() {
        let assets = Assets::new(std::path::Path::new("."));
        for (hood, depth, count) in [
            ("VonNeumann", 1, 4),
            ("Moore", 1, 8),
            ("VonNeumann", 3, 6),
            ("NoCorners", 3, 18),
        ] {
            let text = format!(
                r#"<sequence values="BW" origin="True"><convolution neighborhood="{hood}" in="B" out="W" values="W" sum="1"/></sequence>"#
            );
            let mut p = Program::load(&text, [3, 3, depth], &assets).unwrap();
            let ctx = p.run(42, 1, false).unwrap();
            assert_eq!(
                ctx.grid.state.iter().filter(|&&v| v == 1).count(),
                count + 1
            );
        }
    }
    #[test]
    fn counts_include_both_interval_endpoints() {
        assert_eq!(sum_mask("0,2..4,7").unwrap(), 0b10011101);
        assert!(sum_mask("1..28").is_err());
        assert!(sum_mask("2..1").is_err());
    }
}
