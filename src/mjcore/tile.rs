// TileModel port. Copyright (c) 2022 Maxim Gumin, MIT.
use super::*;
use std::collections::HashMap;

const RX: usize = 0;
const RY: usize = 1;
const RZ: usize = 2;
const FX: usize = 3;
const FY: usize = 4;
const FZ: usize = 5;

fn transform(p: &[u8], s: usize, op: usize) -> Vec<u8> {
    let mut result = Vec::with_capacity(p.len());
    for z in 0..p.len() / (s * s) {
        for y in 0..s {
            for x in 0..s {
                let [a, b, c] = match op {
                    RX => [x, z, s - 1 - y],
                    RY => [z, y, s - 1 - x],
                    RZ => [y, s - 1 - x, z],
                    FX => [s - 1 - x, y, z],
                    FY => [x, s - 1 - y, z],
                    _ => [x, y, s - 1 - z],
                };
                result.push(p[a + s * (b + s * c)]);
            }
        }
    }
    result
}

fn extent(n: usize, s: usize, overlap: i32) -> R<(usize, usize)> {
    let stride =
        usize::try_from(s as i64 - i64::from(overlap)).map_err(|_| "overlap exceeds tile size")?;
    let len = n
        .checked_sub(1)
        .and_then(|v| v.checked_mul(stride))
        .and_then(|v| v.checked_add(s))
        .ok_or("tile dimension overflow")?;
    Ok((len, stride))
}

pub(crate) fn load(x: &Xml, g: &Grid, _sym: Sym, a: &Assets) -> R<wfc::Spec> {
    let name = x.req("tileset")?;
    let folder = x.attr("tiles").unwrap_or(name);
    let root = a.xml(&format!("resources/tilesets/{name}.xml"))?;
    let full = root.flag("fullSymmetry", false)?;
    let group = |name: &str| {
        root.children
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("missing {name}"))
    };
    let mut colors = Vec::new();
    let mut ranges = HashMap::new();
    let mut tiles: Vec<Vec<u8>> = vec![];
    let mut weights = vec![];
    let mut shape = None;
    for tile in group("tiles")?.children.iter().filter(|t| t.name == "tile") {
        let id = tile.req("name")?;
        let weight = tile.get("weight", 1.0f64)?;
        if !weight.is_finite() || weight < 0. {
            return Err("invalid tile weight".into());
        }
        let (vox, dim) = a.bitmap(&format!("resources/tilesets/{folder}/{id}.vox"))?;
        let [s, y, h] = dim;
        if s != y
            || (full && s != h)
            || *shape.get_or_insert(dim) != dim
            || volume(dim)? != vox.len()
        {
            return Err(format!("invalid dimensions of tile {id}"));
        }
        // The VOX palette is shared in encounter order across all tile files.
        let mut data = Vec::with_capacity(vox.len());
        for color in vox {
            let ord = colors.iter().position(|&c| c == color).unwrap_or_else(|| {
                colors.push(color);
                colors.len() - 1
            });
            if ord >= 32 {
                return Err("tile set uses over 32 colors".into());
            }
            data.push(ord as u8);
        }
        if vox_budget_exceeded(data.len(), tiles.len(), full) {
            return Err("tiles exceed transform budget".into());
        }
        let start = tiles.len();
        let variants = symmetry::variants(
            data,
            !full,
            Sym::MAX,
            |p| transform(p, s, RZ),
            |p| transform(p, s, FX),
            |p| transform(p, s, RY),
            PartialEq::eq,
        );
        weights.extend(std::iter::repeat_n(weight, variants.len()));
        tiles.extend(variants);
        if tiles.len() > 128 {
            return Err("more than 128 oriented tiles".into());
        }
        if ranges.insert(id, start..tiles.len()).is_some() {
            return Err(format!("duplicate tile {id}"));
        }
    }
    let [s, _, h] = shape.ok_or("empty tile set")?;
    let [mx, my, mz] = g.dim;
    let ol = x.get("overlap", 0)?;
    let (nx, dx) = extent(mx, s, ol)?;
    let (ny, dy) = extent(my, s, ol)?;
    let (nz, dz) = extent(mz, h, x.get("overlapz", 0)?)?;
    let grid = Grid::load(x, [nx, ny, nz])?;
    if colors.len() > grid.chars.len() {
        return Err("more tile colors than grid values".into());
    }
    let p = tiles.len();
    if g.len().saturating_mul(p) > 16_777_216 {
        return Err("tile wave exceeds cell-pattern budget".into());
    }
    let mut map = HashMap::new();
    for rule in x.children.iter().filter(|r| r.name == "rule") {
        let c = g.value(
            rule.req("in")?
                .parse()
                .map_err(|_| "expected one input symbol")?,
        )?;
        let mut allowed = vec![false; p];
        for id in rule.req("out")?.split('|') {
            let range = ranges.get(id).ok_or_else(|| format!("unknown tile {id}"))?;
            allowed[range.clone()].fill(true);
        }
        if map.insert(c, allowed).is_some() {
            return Err("duplicate tile rule".into());
        }
    }
    map.entry(0).or_insert_with(|| vec![true; p]);

    // Lookup each transform once. Equal tiles under different names refer to the first index.
    let mut first = HashMap::new();
    for (i, t) in tiles.iter().enumerate() {
        first.entry(t.as_slice()).or_insert(i);
    }
    let mut lut = vec![[0usize; 6]; p];
    for (i, t) in tiles.iter().enumerate() {
        for op in if full { RX..=FZ } else { RZ..=FY } {
            let data = transform(t, s, op);
            lut[i][op] = *first.get(data.as_slice()).ok_or("unknown orientation")?;
        }
    }
    let parse = |attr: &str| -> R<usize> {
        let (action, id) = attr.split_once(' ').unwrap_or(("", attr));
        let mut i = ranges
            .get(id)
            .ok_or_else(|| format!("unknown tile {id}"))?
            .start;
        if !full && action.contains(['x', 'y']) {
            if s != h {
                return Err("non-cubic tile rotation".into());
            }
            let mut data = tiles[i].clone();
            for op in action.bytes().rev() {
                data = transform(&data, s, axis(op)?);
            }
            return first
                .get(data.as_slice())
                .copied()
                .ok_or("missing tile orientation".into());
        }
        for op in action.bytes().rev() {
            i = lut[i][axis(op)?];
        }
        Ok(first[tiles[i].as_slice()])
    };
    let mut edges = vec![vec![0u128; p]; 6];
    let mut add = |d: usize, l: usize, r: usize| {
        let opposite = [2, 3, 0, 1, 5, 4][d];
        edges[d][l] |= 1u128 << r;
        edges[opposite][r] |= 1u128 << l;
    };
    for n in group("neighbors")?
        .children
        .iter()
        .filter(|n| n.name == "neighbor")
    {
        let vertical = !full && n.attr("left").is_none();
        let (key1, key2) = if vertical {
            ("bottom", "top")
        } else {
            ("left", "right")
        };
        let l = parse(n.req(key1)?)?;
        let r = parse(n.req(key2)?)?;
        for (d, rot, mirror, reverse) in [(0, RX, FY, FX), (1, RY, FZ, FY), (4, RZ, FX, FZ)] {
            if !full && vertical != (d == 4) {
                continue;
            }
            let orient = |i: usize| match d {
                1 => lut[i][RZ],
                4 if full => lut[i][RY],
                _ => i,
            };
            let (mut u, mut v) = (orient(l), orient(r));
            let mirror = if !full && d == 1 { FX } else { mirror };
            for _ in 0..if full || vertical { 4 } else { 1 } {
                for (a, b) in [(u, v), (lut[u][mirror], lut[v][mirror])] {
                    add(d, a, b);
                    if !vertical {
                        add(d, lut[b][reverse], lut[a][reverse]);
                    }
                }
                if full || vertical {
                    u = lut[u][rot];
                    v = lut[v][rot];
                }
            }
        }
    }
    let propagator = edges
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|bits| (0..p).filter(|&i| bits & (1u128 << i) != 0).collect())
                .collect()
        })
        .collect();
    let update = move |wave: &[bool], out: &mut Grid| -> R<()> {
        if wave.len() != mx * my * mz * p || out.dim != [nx, ny, nz] {
            return Err("tile wave dimension mismatch".into());
        }
        // Final waves have a single winner. Only partial animation frames need voting.
        let mut rng = Rng::new(0);
        let mut active = Vec::with_capacity(p);
        for (i, w) in wave.chunks_exact(p).enumerate() {
            active.clear();
            active.extend((0..p).filter(|&j| w[j]));
            let base = i % mx * dx + (i / mx % my * dy + i / (mx * my) * dz * ny) * nx;
            for z in 0..h {
                for y in 0..s {
                    let dst = base + nx * (y + ny * z);
                    let src = s * (y + s * z);
                    let row = &mut out.state[dst..dst + s];
                    if let &[j] = active.as_slice() {
                        row.copy_from_slice(&tiles[j][src..src + s]);
                    } else {
                        for (x, voxel) in row.iter_mut().enumerate() {
                            let mut votes = [0u8; 32];
                            for &t in &active {
                                votes[tiles[t][src + x] as usize] += 1;
                            }
                            let mut best = -1.;
                            for (c, &vote) in votes[..out.chars.len()].iter().enumerate() {
                                let score = f64::from(vote) + 0.1 * rng.double();
                                if score > best {
                                    *voxel = c as u8;
                                    best = score;
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    };
    Ok(wfc::Spec {
        grid,
        n: 1,
        periodic: x.flag("periodic", false)?,
        weights,
        propagator,
        map,
        update: Box::new(update),
    })
}
fn axis(c: u8) -> R<usize> {
    match c {
        b'x' => Ok(RX),
        b'y' => Ok(RY),
        b'z' => Ok(RZ),
        _ => Err("invalid tile rotation".into()),
    }
}
fn vox_budget_exceeded(len: usize, count: usize, full: bool) -> bool {
    len.saturating_mul(count + if full { 96 } else { 16 }) > 128 * 1024 * 1024
}

#[test]
fn tile_rotations_and_signed_overlap() {
    let p = (0..8).collect::<Vec<u8>>();
    for op in [RX, RY, RZ, FX, FY, FZ] {
        let mut data = p.clone();
        for _ in 0..if op >= FX { 2 } else { 4 } {
            data = transform(&data, 2, op);
        }
        assert_eq!(data, p);
    }
    assert_eq!(extent(9, 3, -3).unwrap(), (51, 6));
    assert_eq!(extent(9, 3, 1).unwrap(), (19, 2));
}
