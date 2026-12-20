// Native interpreter adapted from Maxim Gumin's MarkovJunior (MIT).
// See LICENSE-MarkovJunior for the original terms.
mod assets;
mod convolution;
mod field;
mod map;
mod observation;
mod overlap;
mod path;
mod rewrite;
mod rule;
mod search;
mod symmetry;
mod tile;
mod wfc;
mod xml;
pub use assets::Assets;
use rule::Rule;
use std::collections::HashMap;
pub use xml::Xml;
pub type R<T> = Result<T, String>;
type Sym = u64;
type Dim = [usize; 3];
fn volume(dim: Dim) -> R<usize> {
    dim.into_iter()
        .try_fold(1usize, usize::checked_mul)
        .filter(|n| (1..=16_777_216).contains(n))
        .ok_or_else(|| format!("invalid or oversized grid {dim:?}"))
}
#[derive(Clone, Debug)]
pub struct Grid {
    pub dim: Dim,
    pub state: Vec<u8>,
    pub chars: Vec<char>,
    pub waves: HashMap<char, u32>,
    pub transparent: u32,
    pub folder: String,
}
impl Grid {
    fn load(x: &Xml, dim: Dim) -> R<Self> {
        let chars: Vec<_> = x.req("values")?.chars().filter(|&c| c != ' ').collect();
        if !(1..=32).contains(&chars.len()) {
            return Err("values requires 1..32 symbols".into());
        }
        let mut waves = HashMap::from([('*', u32::MAX >> (32 - chars.len()))]);
        for (i, &c) in chars.iter().enumerate() {
            if waves.insert(c, 1 << i).is_some() {
                return Err(format!("duplicate symbol {c}"));
            }
        }
        let mut g = Self {
            dim,
            state: vec![0; volume(dim)?],
            chars,
            waves,
            transparent: 0,
            folder: x.attr("folder").unwrap_or("").to_string(),
        };
        g.transparent = g.wave(x.attr("transparent").unwrap_or(""))?;
        let mut q = std::collections::VecDeque::from([x]);
        while let Some(n) = q.pop_front() {
            for c in &n.children {
                match c.name.as_str() {
                    "markov" | "sequence" => q.push_back(c),
                    "union" => {
                        let k = c
                            .req("symbol")?
                            .parse::<char>()
                            .map_err(|_| "invalid union symbol")?;
                        let mask = g.wave(c.req("values")?)?;
                        if g.waves.insert(k, mask).is_some() {
                            return Err(format!("duplicate union {k}"));
                        }
                    }
                    _ => (),
                }
            }
        }
        Ok(g)
    }
    fn value(&self, c: char) -> R<u8> {
        self.chars
            .iter()
            .position(|&v| c == v)
            .map(|i| i as u8)
            .ok_or_else(|| format!("unknown symbol {c}"))
    }
    fn wave(&self, s: &str) -> R<u32> {
        s.chars().try_fold(0u32, |m, c| {
            self.waves
                .get(&c)
                .map(|v| m | *v)
                .ok_or_else(|| format!("unknown wave {c}"))
        })
    }
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.dim[0] * (y + self.dim[1] * z)
    }
    fn xyz(&self, i: usize) -> Dim {
        let [x, y, _] = self.dim;
        [i % x, i / x % y, i / x / y]
    }
    fn len(&self) -> usize {
        self.state.len()
    }
}
// Seeded System.Random uses the legacy subtractive generator.
#[derive(Clone)]
pub struct Rng {
    v: [i32; 56],
    i: usize,
    j: usize,
}
impl Rng {
    fn new(seed: i32) -> Self {
        let mut v = [0; 56];
        let mut a = 161803398 - seed.saturating_abs();
        v[55] = a;
        let mut b = 1;
        for i in 1..55 {
            let k = 21 * i % 55;
            v[k] = b;
            b = Self::diff(a, b);
            a = v[k]
        }
        for _ in 0..4 {
            for i in 1..56 {
                v[i] = Self::diff(v[i], v[1 + (i + 30) % 55])
            }
        }
        Self { v, i: 0, j: 21 }
    }
    fn diff(a: i32, b: i32) -> i32 {
        let x = a.wrapping_sub(b);
        if x < 0 { x + i32::MAX } else { x }
    }
    fn int(&mut self) -> i32 {
        self.i = self.i % 55 + 1;
        self.j = self.j % 55 + 1;
        let n = Self::diff(self.v[self.i], self.v[self.j]).min(i32::MAX - 1);
        self.v[self.i] = n;
        n
    }
    fn double(&mut self) -> f64 {
        self.int() as f64 * (1. / i32::MAX as f64)
    }
    fn next(&mut self, n: usize) -> usize {
        (self.double() * n as f64) as usize
    }
}
thread_local! {static DEADLINE:std::cell::Cell<Option<std::time::Instant>>=const{std::cell::Cell::new(None)};}
fn check() -> R<()> {
    if DEADLINE
        .get()
        .is_some_and(|t| std::time::Instant::now() >= t)
    {
        Err("generation deadline exceeded".into())
    } else {
        Ok(())
    }
}
pub struct Ctx {
    pub grid: Grid,
    pub rng: Rng,
    pub changes: Vec<usize>,
    pub first: Vec<usize>,
    pub counter: usize,
    pub gif: bool,
    pub solver_failed: bool,
}
impl Ctx {
    fn change(&mut self, i: usize, v: u8) {
        self.grid.state[i] = v;
        self.changes.push(i)
    }
    fn check(&self) -> R<()> {
        if self.changes.len() > 64 * 1024 * 1024 || self.counter >= 32 * 1024 * 1024 {
            return Err("interpreter history limit reached".into());
        }
        check()
    }
}
trait Action {
    fn aborted(&self) -> bool {
        false
    }
    fn go(&mut self, ctx: &mut Ctx) -> R<bool>;
    fn restart(&mut self) {}
    fn reset(&mut self);
}
enum Entry {
    Leaf(Box<dyn Action>),
    Branch(usize),
}
struct Branch {
    parent: Option<usize>,
    nodes: Vec<Entry>,
    cursor: usize,
    markov: bool,
}
pub struct Program {
    pub step_capped: bool,
    branches: Vec<Branch>,
    start: Grid,
    origin: bool,
    ctx: Ctx,
}
impl Program {
    pub fn load(src: &str, dim: Dim, assets: &Assets) -> R<Self> {
        let x = xml::parse(src)?;
        let start = Grid::load(&x, dim)?;
        let origin = x.flag("origin", false)?;
        if origin && start.chars.len() < 2 {
            return Err("origin requires two symbols".into());
        }
        let mut branches = vec![];
        Self::compile(&mut branches, &x, &start, !0, None, assets, dim[2] == 1)?;
        let ctx = Ctx {
            grid: start.clone(),
            rng: Rng::new(0),
            changes: vec![],
            first: vec![],
            counter: 0,
            gif: false,
            solver_failed: false,
        };
        Ok(Self {
            step_capped: false,
            branches,
            start,
            origin,
            ctx,
        })
    }
    fn compile(
        bs: &mut Vec<Branch>,
        x: &Xml,
        g: &Grid,
        parent_sym: Sym,
        parent: Option<usize>,
        a: &Assets,
        is2d: bool,
    ) -> R<usize> {
        let name = x.name.as_str();
        let id = bs.len();
        let detached = matches!(name, "map" | "wfc");
        bs.push(Branch {
            parent: if detached { None } else { parent },
            nodes: vec![],
            cursor: 0,
            markov: name == "markov",
        });
        let sym = symmetry::get(is2d, x.attr("symmetry"), parent_sym)?;
        let next;
        let grid = if detached {
            let (action, target) = if name == "map" {
                map::load(x, g, parent_sym, a)?
            } else {
                wfc::load(x, g, parent_sym, a)?
            };
            bs[id].nodes.push(Entry::Leaf(action));
            next = target;
            &next
        } else {
            g
        };
        let list = if matches!(name, "sequence" | "markov" | "map" | "wfc") {
            &x.children[..]
        } else {
            std::slice::from_ref(x)
        };
        for n in list {
            let entry = match n.name.as_str() {
                "markov" | "sequence" | "map" | "wfc" => {
                    Entry::Branch(Self::compile(bs, n, grid, sym, Some(id), a, is2d)?)
                }
                "one" | "all" | "prl" => Entry::Leaf(rewrite::load(n, grid, sym, a)?),
                "path" => Entry::Leaf(path::load(n, grid, sym, a)?),
                "convolution" | "convchain" => Entry::Leaf(convolution::load(n, grid, sym, a)?),
                "rule" | "field" | "observe" | "union" => continue,
                _ => return Err(format!("unknown node {}", n.name)),
            };
            bs[id].nodes.push(entry);
        }
        Ok(id)
    }
    fn reset(bs: &mut [Branch], i: usize) {
        bs[i].cursor = 0;
        for k in 0..bs[i].nodes.len() {
            match &mut bs[i].nodes[k] {
                Entry::Branch(j) => {
                    let j = *j;
                    Self::reset(bs, j)
                }
                Entry::Leaf(a) => a.reset(),
            }
        }
    }
    fn step(&mut self, i: usize, current: &mut Option<usize>) -> R<bool> {
        if self.branches[i].markov {
            self.branches[i].cursor = 0
        }
        loop {
            let k = self.branches[i].cursor;
            let ok = match self.branches[i].nodes.get_mut(k) {
                None => break,
                Some(Entry::Branch(j)) => {
                    let j = *j;
                    *current = Some(j);
                    self.step(j, current)?
                }
                Some(Entry::Leaf(a)) => {
                    let ok = a.go(&mut self.ctx)?;
                    if !ok && a.aborted() {
                        self.ctx.solver_failed = true;
                        return Ok(false);
                    }
                    ok
                }
            };
            if ok {
                return Ok(true);
            }
            self.branches[i].cursor += 1;
        }
        *current = current.and_then(|j| self.branches[j].parent);
        Self::reset(&mut self.branches, i);
        Ok(false)
    }
    pub fn run(&mut self, seed: i32, steps: usize, gif: bool) -> R<&Ctx> {
        self.run_until(seed, steps, gif, None)
    }
    pub fn run_until(
        &mut self,
        seed: i32,
        steps: usize,
        gif: bool,
        deadline: Option<std::time::Instant>,
    ) -> R<&Ctx> {
        let old = DEADLINE.replace(deadline);
        let result = self.execute(seed, steps, gif, |_| Ok(()));
        DEADLINE.set(old);
        result?;
        Ok(&self.ctx)
    }
    // The standalone mjcore harness exposes frame callbacks. FormFrame only needs the final grid.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn run_frames(
        &mut self,
        seed: i32,
        steps: usize,
        emit: impl FnMut(&Ctx) -> R<()>,
    ) -> R<()> {
        self.execute(seed, steps, true, emit)
    }
    fn execute(
        &mut self,
        seed: i32,
        steps: usize,
        gif: bool,
        mut emit: impl FnMut(&Ctx) -> R<()>,
    ) -> R<()> {
        for b in &mut self.branches {
            for e in &mut b.nodes {
                if let Entry::Leaf(a) = e {
                    a.restart();
                }
            }
        }
        Self::reset(&mut self.branches, 0);
        let ctx = &mut self.ctx;
        ctx.grid.clone_from(&self.start);
        ctx.rng = Rng::new(seed);
        ctx.gif = gif;
        ctx.solver_failed = false;
        ctx.changes.clear();
        ctx.first.clear();
        ctx.first.push(0);
        ctx.counter = 0;
        if self.origin {
            let [x, y, z] = ctx.grid.dim;
            let o = ctx.grid.index(x / 2, y / 2, z / 2);
            ctx.grid.state[o] = 1
        }
        self.step_capped = false;
        let mut current = Some(0);
        while let Some(i) = current {
            if steps > 0 && self.ctx.counter >= steps {
                self.step_capped = true;
                break;
            }
            if gif {
                emit(&self.ctx)?;
            }
            self.ctx.check()?;
            let advanced = self.step(i, &mut current)?;
            if steps == 0 && !advanced && current == Some(i) && self.ctx.solver_failed {
                return Err("unbounded solver cannot advance; give a positive step limit".into());
            }
            self.ctx.counter += 1;
            self.ctx.first.push(self.ctx.changes.len());
        }
        emit(&self.ctx)
    }
}
#[test]
fn system_random() {
    let mut r = Rng::new(42);
    assert_eq!(
        [r.int(), r.int(), r.int()],
        [1434747710, 302596119, 269548474]
    );
}

#[test]
fn repeated_runs_and_frames() -> R<()> {
    let x = r#"<sequence values="BW" origin="True"><all in="WB" out="WW"/></sequence>"#;
    let mut p = Program::load(x, [8, 8, 1], &Assets::new(std::path::Path::new(".")))?;
    let first = p.run(17, 0, false)?.grid.state.clone();
    p.run(21, 2, false)?;
    assert!(p.step_capped);
    let mut frames = 0;
    p.run_frames(17, 0, |_| {
        frames += 1;
        Ok(())
    })?;
    assert_eq!(frames, p.ctx.counter + 1);
    assert_eq!(first, p.ctx.grid.state);
    assert!(!p.step_capped);
    Ok(())
}
