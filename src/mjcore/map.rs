// Port of MarkovJunior Map.cs, Copyright (C) 2022 Maxim Gumin, MIT.
use super::*;

struct Patch {
    input: Vec<([u32; 3], u32)>,
    output: Vec<([u32; 3], u8)>,
}

struct Map {
    target: Grid,
    scale: [(usize, usize); 3],
    rules: Vec<Patch>,
    done: bool,
}

#[allow(clippy::type_complexity)]
fn scales(s: &str, mut dim: [usize; 3]) -> R<([(usize, usize); 3], [usize; 3])> {
    let mut scale = [(1, 1); 3];
    let mut parts = s.split_whitespace();
    for axis in 0..3 {
        let part = parts.next().ok_or("expected 3 map scale values")?;
        let (a, b) = part.split_once('/').unwrap_or((part, "1"));
        let positive = |x: &str| {
            x.parse::<usize>()
                .ok()
                .filter(|&v| v > 0)
                .ok_or_else(|| format!("invalid map scale {part}"))
        };
        let (n, d) = (positive(a)?, positive(b)?);
        dim[axis] = dim[axis].checked_mul(n).ok_or("map scale overflow")? / d;
        scale[axis] = (n, d);
    }
    if parts.next().is_some() {
        return Err("expected 3 map scale values".into());
    }
    volume(dim)?;
    Ok((scale, dim))
}

// Compile offsets once. Both input and output wrap at the grid boundary.
fn offset(i: usize, [w, h, _]: Dim) -> [u32; 3] {
    [i % w, i / w % h, i / w / h].map(|v| v as u32)
}

pub(crate) fn load(x: &Xml, g: &Grid, sym: Sym, a: &Assets) -> R<(Box<dyn Action>, Grid)> {
    let (scale, dim) = scales(x.req("scale")?, g.dim)?;
    let mut target = Grid::load(x, dim)?;
    // Parent validated this name on the initial grid. A dimensional change
    // may make it undefined here; upstream interprets null as all symmetries.
    let sym = symmetry::get(g.dim[2] == 1, x.attr("symmetry"), sym).unwrap_or(!0);
    let mut budget = 128usize * 1024 * 1024;
    let wildcard = *g.waves.get(&'*').ok_or("missing wildcard")?;
    let mut rules = Vec::new();
    for node in x.children.iter().filter(|n| n.name == "rule") {
        for r in rule::load(node, g, &target, sym, a)? {
            let oversized = (0..3).any(|i| r.im[i] > g.dim[i]);
            let active = |v: u32| oversized || v != wildcard;
            let outputs = r.output.iter().filter(|&&v| v != 255).count();
            let inputs = r.input.iter().filter(|&&v| active(v)).count();
            let bytes = std::mem::size_of::<Patch>()
                + inputs * std::mem::size_of::<([u32; 3], u32)>()
                + outputs * std::mem::size_of::<([u32; 3], u8)>();
            budget = budget
                .checked_sub(bytes)
                .ok_or("map patches exceed 128 MiB")?;
            let mut output = Vec::with_capacity(outputs);
            output.extend(
                r.output
                    .iter()
                    .enumerate()
                    .filter(|&(_, &v)| v != 255)
                    .map(|(i, &v)| (offset(i, r.om), v)),
            );
            if output.is_empty() && !oversized {
                continue;
            }
            let mut input = Vec::with_capacity(inputs);
            input.extend(
                r.input
                    .iter()
                    .enumerate()
                    .filter(|&(_, &v)| active(v))
                    .map(|(i, &v)| (offset(i, r.im), v)),
            );
            rules.push(Patch { input, output });
        }
    }
    let cells = std::mem::take(&mut target.state);
    let meta = target.clone();
    target.state = cells;
    Ok((
        Box::new(Map {
            target: meta,
            scale,
            rules,
            done: false,
        }),
        target,
    ))
}

#[inline]
fn index([w, h, d]: [usize; 3], [x, y, z]: [usize; 3], [dx, dy, dz]: [u32; 3]) -> usize {
    // C# subtracts the extent once, even if this carries into the next row.
    let wrap = |t: usize, m: usize| (if t >= m { t - m } else { t }) as u64;
    let i = wrap(x + dx as usize, w)
        + w as u64 * (wrap(y + dy as usize, h) + h as u64 * wrap(z + dz as usize, d));
    usize::try_from(i).unwrap_or(usize::MAX)
}

impl Action for Map {
    fn reset(&mut self) {
        self.done = false;
    }
    fn go(&mut self, ctx: &mut Ctx) -> R<bool> {
        if self.done {
            return Ok(false);
        }
        let mut dst = self.target.clone();
        dst.state.resize(volume(dst.dim)?, 0);
        let src = &ctx.grid;
        let [w, h, d] = src.dim;
        let [(nx, dx), (ny, dy), (nz, dz)] = self.scale;
        for rule in &self.rules {
            for z in 0..d {
                let oz = z * nz / dz;
                for y in 0..h {
                    ctx.check()?;
                    let oy = y * ny / dy;
                    'cell: for x in 0..w {
                        if x & 16383 == 16383 {
                            ctx.check()?;
                        }
                        for &(o, bits) in &rule.input {
                            let i = index(src.dim, [x, y, z], o);
                            let c = *src.state.get(i).ok_or("map input outside grid")?;
                            if bits & (1 << c) == 0 {
                                continue 'cell;
                            }
                        }
                        let anchor = [x * nx / dx, oy, oz];
                        for &(o, value) in &rule.output {
                            let i = index(dst.dim, anchor, o);
                            *dst.state.get_mut(i).ok_or("map output outside grid")? = value;
                        }
                    }
                }
            }
        }
        ctx.grid = dst;
        self.done = true;
        Ok(true)
    }
}

#[test]
fn map_floor_and_wrap() {
    assert_eq!(scales("2 1/3 5/3", [7, 11, 3]).unwrap().1, [14, 3, 5]);
    assert!(scales("1 1/0 1", [1; 3]).is_err());
    assert!(scales("1 1/3 1", [1; 3]).is_err());
    assert_eq!(index([7, 5, 3], [6, 4, 2], [1, 1, 1]), 0);
}

#[test]
fn map_depth_oracle() {
    let mut program=Program::load(r#"<sequence values="BW" origin="True"><map scale="1 1 2" values="BW" symmetry="()"><rule in="W" out="W"/><map scale="1 1 1" values="BW" symmetry="(y)"><rule in="WB" out="*W"/></map></map></sequence>"#,[3,3,1],&Assets::new(std::path::Path::new("."))).unwrap();
    assert_eq!(
        program.run(42, 50, false).unwrap().grid.state,
        [0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]
    );
}

#[test]
fn map_wrap_oracle() {
    let mut program=Program::load(r#"<sequence values="BW" origin="True"><map scale="1 1 1" values="BW" symmetry="()"><rule in="BBBBW" out="W"/></map></sequence>"#,[2,2,1],&Assets::new(std::path::Path::new("."))).unwrap();
    assert_eq!(program.run(42, 50, false).unwrap().grid.state, [0, 1, 0, 0]);
}
