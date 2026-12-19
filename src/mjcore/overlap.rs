// Adapted from MarkovJunior OverlapModel.cs, Copyright (C) 2022 Maxim Gumin, MIT.
use super::*;
use std::collections::HashMap;

// Strip signatures avoid four quadratic comparisons of all pattern pairs.
// Direction order is +X, +Y, -X, -Y. Keep neighbor IDs in insertion order.
fn adjacency(patterns: &[Vec<u8>], n: usize) -> R<Vec<Vec<Vec<usize>>>> {
    let mut graph = Vec::with_capacity(4);
    let mut remaining = 1 << 24;
    for d in 0..4 {
        let strip = |p: &[u8], side| -> Vec<u8> {
            match side {
                0 => p.chunks_exact(n).flat_map(|r| &r[1..]).copied().collect(),
                1 => p[n..].to_vec(),
                2 => p
                    .chunks_exact(n)
                    .flat_map(|r| &r[..n - 1])
                    .copied()
                    .collect(),
                _ => p[..p.len() - n].to_vec(),
            }
        };
        let mut index = HashMap::<Vec<u8>, Vec<usize>>::new();
        for (id, p) in patterns.iter().enumerate() {
            index.entry(strip(p, d ^ 2)).or_default().push(id);
        }
        let mut rows = Vec::with_capacity(patterns.len());
        for p in patterns {
            let ids = index.get(&strip(p, d)).map_or(&[][..], Vec::as_slice);
            if ids.len() > remaining {
                return Err("overlap adjacency budget exceeded".into());
            }
            remaining -= ids.len();
            rows.push(ids.to_vec());
        }
        graph.push(rows);
    }
    Ok(graph)
}

// Vote into one histogram per output cell in turn. A complete wave needs just
// the winning ID per position, a partial wave also votes for every alternative.
fn update(wave: &[bool], out: &mut Grid, patterns: &[Vec<u8>], n: usize) -> R<()> {
    let count = patterns.len();
    let [w, h, _] = out.dim;
    if wave.len() != out.len() * count {
        return Err("bad overlap wave dimensions".into());
    }
    let mut winners = Vec::with_capacity(out.len());
    for row in wave.chunks_exact(count) {
        let mut ids = row.iter().enumerate().filter(|(_, v)| **v);
        let first = ids.next();
        if let Some((id, _)) = first
            && ids.next().is_none()
        {
            winners.push(id as u16);
        } else {
            winners.push(u16::MAX);
        }
    }
    let mut rng = Rng::new(0);
    let mut hist = vec![0u32; out.chars.len()];
    #[allow(clippy::needless_range_loop)]
    for i in 0..out.len() {
        hist.fill(0);
        let (x, y) = (i % w, i / w);
        for dy in 0..n {
            let line = ((y + h - dy) % h) * w;
            for dx in 0..n {
                let base = line + (x + w - dx) % w;
                let k = dx + dy * n;
                if winners[base] != u16::MAX {
                    hist[patterns[winners[base] as usize][k] as usize] += 1;
                } else {
                    for (p, &active) in patterns.iter().zip(&wave[base * count..]) {
                        if active {
                            hist[p[k] as usize] += 1;
                        }
                    }
                }
            }
        }
        // C# breaks tied votes with an unseeded, independent Random(). Use
        // a local stream so previewing a partial wave never changes generation.
        let mut best = -1.;
        for (c, &v) in hist.iter().enumerate() {
            let score = v as f64 + 0.1 * rng.double();
            if score > best {
                best = score;
                out.state[i] = c as u8;
            }
        }
    }
    Ok(())
}

pub(crate) fn load(x: &Xml, g: &Grid, sym: Sym, a: &Assets) -> R<wfc::Spec> {
    let [w, h, z] = g.dim;
    if z != 1 {
        return Err("overlapping model requires 2D".into());
    }
    let n = x.get("n", 3usize)?;
    if n == 0 || n > w.min(h) {
        return Err("overlap n must fit the output grid".into());
    }
    let area = n * n;
    let filter = symmetry::get(true, x.attr("symmetry"), sym)?;
    let grid = Grid::load(x, g.dim)?;
    let name = x.req("sample")?;
    let (pixels, [sw, sh, sz]) = a.bitmap(&format!("resources/samples/{name}.png"))?;
    if sz != 1 || pixels.len() != volume([sw, sh, sz])? {
        return Err("invalid overlap sample".into());
    }
    let mut colors = HashMap::new();
    let mut sample = Vec::with_capacity(pixels.len());
    for pixel in pixels {
        let next = colors.len();
        let ord = *colors.entry(pixel).or_insert(next);
        if ord >= grid.chars.len() {
            return Err("overlap sample has too many colors".into());
        }
        sample.push(ord as u8);
    }
    let cut = if x.flag("periodicInput", true)? {
        0
    } else {
        n - 1
    };
    // Upstream iterates destination dimensions and wraps through the sample.
    // Repeated origins have identical variants; count their multiplicity once.
    let (nx, ny) = (w - cut, h - cut);
    let (sx, sy) = (nx.min(sw), ny.min(sh));
    if sx * sy > (1 << 26) / area {
        return Err("overlap extraction budget exceeded".into());
    }
    let mut dict = HashMap::new();
    let mut patterns = Vec::new();
    let mut weights = Vec::new();
    for y in 0..sy {
        for x in 0..sx {
            let weight = ((ny - y).div_ceil(sh) * (nx - x).div_ceil(sw)) as f64;
            let pattern: Vec<u8> = (0..area)
                .map(|i| sample[(x + i % n) % sw + ((y + i / n) % sh) * sw])
                .collect();
            let variants = symmetry::variants(
                pattern,
                true,
                filter,
                |p| (0..area).map(|i| p[n - 1 - i / n + i % n * n]).collect(),
                |p| (0..area).map(|i| p[n - 1 - i % n + i / n * n]).collect(),
                Clone::clone,
                |_, _| false,
            );
            for p in variants {
                if let Some(&id) = dict.get(&p) {
                    weights[id] += weight;
                } else {
                    let id = patterns.len();
                    if id >= 65535 || id >= (1 << 24) / g.len() {
                        return Err("overlap wave budget exceeded".into());
                    }
                    dict.insert(p.clone(), id);
                    patterns.push(p);
                    weights.push(weight);
                }
            }
        }
    }
    drop(dict);
    if patterns.is_empty() {
        return Err("no overlap patterns".into());
    }
    let propagator = adjacency(&patterns, n)?;
    let mut map = HashMap::new();
    for rule in x.children.iter().filter(|r| r.name == "rule") {
        let input = g.value(
            rule.req("in")?
                .parse::<char>()
                .map_err(|_| "expected one input character")?,
        )?;
        let mut allowed = vec![false; grid.chars.len()];
        for s in rule.req("out")?.split('|') {
            allowed[grid.value(s.chars().next().ok_or("empty overlap output")?)? as usize] = true;
        }
        let entries = patterns.iter().map(|p| allowed[p[0] as usize]).collect();
        if map.insert(input, entries).is_some() {
            return Err("duplicate overlap rule input".into());
        }
    }
    map.entry(0).or_insert_with(|| vec![true; patterns.len()]);
    Ok(wfc::Spec {
        grid,
        n,
        periodic: true,
        weights,
        propagator,
        map,
        update: Box::new(move |wave, out| update(wave, out, &patterns, n)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_match_reference_in_each_direction() {
        let p: Vec<Vec<u8>> = (0..16)
            .map(|i| (0..4).map(|bit| (i >> bit) & 1).collect())
            .collect();
        let a = adjacency(&p, 2).unwrap();
        for (d, (dx, dy)) in [(1, 0), (0, 1), (-1, 0), (0, -1)].into_iter().enumerate() {
            for i in 0..16 {
                let expected: Vec<_> = (0..16)
                    .filter(|&j| {
                        (0..4).all(|k| {
                            let x = k % 2 - dx;
                            let y = k / 2 - dy;
                            !(0..2).contains(&x)
                                || !(0..2).contains(&y)
                                || p[i][k as usize] == p[j][(x + 2 * y) as usize]
                        })
                    })
                    .collect();
                assert_eq!(a[d][i], expected);
            }
        }
    }
}
