// Adapted from MarkovJunior Path.cs, Copyright (C) 2022 Maxim Gumin, MIT.
use super::*;
use std::collections::VecDeque;

type Dir = [i32; 3];
struct PathNode {
    start: u32,
    finish: u32,
    substrate: u32,
    value: u8,
    inertia: bool,
    longest: bool,
    diagonal: bool,
    dirs: Vec<Dir>,
}

// Preserve upstream candidate order: seeded tie-breaking depends on it.
fn directions(depth: usize, edges: bool, vertices: bool) -> Vec<Dir> {
    let mut dirs = vec![[-1, 0, 0], [1, 0, 0], [0, -1, 0], [0, 1, 0]];
    if depth > 1 {
        dirs.extend([[0, 0, -1], [0, 0, 1]]);
    }
    if edges {
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            if b == 2 && depth == 1 {
                break;
            }
            for i in [-1, 1] {
                for j in [-1, 1] {
                    let mut d = [0; 3];
                    d[a] = i;
                    d[b] = j;
                    dirs.push(d);
                }
            }
        }
    }
    if vertices && depth > 1 {
        for x in [-1, 1] {
            for y in [-1, 1] {
                for z in [-1, 1] {
                    dirs.push([x, y, z]);
                }
            }
        }
    }
    dirs
}

pub(crate) fn load(x: &Xml, g: &Grid, _: Sym, _: &Assets) -> R<Box<dyn Action>> {
    let from = x.req("from")?;
    let first = from.chars().next().ok_or("path.from is empty")?;
    let edges = x.flag("edges", false)?;
    let vertices = x.flag("vertices", false)?;
    Ok(Box::new(PathNode {
        start: g.wave(from)?,
        finish: g.wave(x.req("to")?)?,
        substrate: g.wave(x.req("on")?)?,
        value: g.value(x.get("color", first)?)?,
        inertia: x.flag("inertia", false)?,
        longest: x.flag("longest", false)?,
        diagonal: edges || vertices,
        dirs: directions(g.dim[2], edges, vertices),
    }))
}

fn neighbors<'a>(
    g: &'a Grid,
    i: usize,
    dirs: &'a [Dir],
) -> impl Iterator<Item = (usize, Dir)> + 'a {
    let [x, y, z] = g.xyz(i);
    let [mx, my, mz] = g.dim;
    dirs.iter().filter_map(move |&d| {
        let nx = x.wrapping_add_signed(d[0] as isize);
        let ny = y.wrapping_add_signed(d[1] as isize);
        let nz = z.wrapping_add_signed(d[2] as isize);
        (nx < mx && ny < my && nz < mz).then(|| (g.index(nx, ny, nz), d))
    })
}

fn dot(a: Dir, b: Dir) -> i32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl PathNode {
    fn step(&self, g: &Grid, i: usize, prev: Dir, dist: &[i32], rng: &mut Rng) -> R<(usize, Dir)> {
        let steer = self.inertia && prev != [0; 3];
        let mut choices = [(0, [0; 3]); 26];
        let mut count = 0;
        let mut best = None;
        let mut score = -4.;
        for (j, d) in neighbors(g, i, &self.dirs) {
            if dist[j] != dist[i] - 1 {
                continue;
            }
            if steer && !self.diagonal && d == prev {
                return Ok((j, d));
            }
            if steer && self.diagonal {
                let cos = dot(d, prev) as f64 / ((dot(d, d) * dot(prev, prev)) as f64).sqrt();
                let s = cos + 0.1 * rng.double();
                if s > score {
                    score = s;
                    best = Some((j, d));
                }
            } else {
                choices[count] = (j, d);
                count += 1;
            }
        }
        if let Some(p) = best {
            Ok(p)
        } else if count > 0 {
            Ok(choices[rng.next(count)])
        } else {
            Err("path has no descending direction".into())
        }
    }
}

impl Action for PathNode {
    fn reset(&mut self) {}
    fn go(&mut self, ctx: &mut Ctx) -> R<bool> {
        let g = &ctx.grid;
        let mut dist = vec![-1i32; g.len()];
        let mut frontier = VecDeque::<u32>::new();
        let mut any_start = false;
        for (i, &s) in g.state.iter().enumerate() {
            let bit = 1u32.wrapping_shl(s.into());
            any_start |= self.start & bit != 0;
            if self.finish & bit != 0 {
                dist[i] = 0;
                frontier.push_back(i as u32);
            }
        }
        if !any_start || frontier.is_empty() {
            return Ok(false);
        }
        let mut touched = false;
        let mut processed = 0usize;
        while let Some(i) = frontier.pop_front() {
            if processed & 4095 == 0 {
                ctx.check()?;
            }
            processed += 1;
            let i = i as usize;
            for (j, _) in neighbors(g, i, &self.dirs) {
                if dist[j] != -1 {
                    continue;
                }
                let bit = 1u32.wrapping_shl(g.state[j].into());
                if bit & (self.start | self.substrate) == 0 {
                    continue;
                }
                touched |= bit & self.start != 0;
                dist[j] = dist[i] + 1;
                if bit & self.substrate != 0 {
                    frontier.push_back(j as u32)
                }
            }
        }
        if !touched {
            return Ok(false);
        }
        // A successful search consumes precisely one global random draw.
        let mut rng = Rng::new(ctx.rng.int());
        let mut best = if self.longest { -2. } else { g.len() as f64 };
        let mut pos = 0;
        for (i, &s) in g.state.iter().enumerate() {
            if dist[i] < 0 || self.start & 1u32.wrapping_shl(s.into()) == 0 {
                continue;
            }
            let score = dist[i] as f64 + 0.1 * rng.double();
            if if self.longest {
                score > best
            } else {
                score < best
            } {
                best = score;
                pos = i;
            }
        }
        if dist[pos] == 0 {
            return Err("path selected overlapping start and finish".into());
        }
        let mut prev = [0; 3];
        loop {
            (pos, prev) = self.step(&ctx.grid, pos, prev, &dist, &mut rng)?;
            if dist[pos] == 0 {
                return Ok(true);
            }
            if dist[pos] & 4095 == 0 {
                ctx.check()?;
            }
            ctx.change(pos, self.value);
        }
    }
}

#[test]
fn path_direction_order() {
    let dirs = directions(2, true, true);
    assert_eq!(dirs.len(), 26);
    assert_eq!(dirs[10], [-1, 0, -1]);
    assert_eq!(dirs[18], [-1, -1, -1]);
    assert_eq!(dirs[25], [1, 1, 1]);
    assert_eq!(directions(1, false, true).len(), 4);
}

#[test]
fn seeded_3d_paths_match_dotnet() -> R<()> {
    // Path.cs, ordered by the inertia, edges, vertices and longest flag bits.
    let traces: &[&[usize]] = &[
        &[15, 22, 29, 36, 78, 120, 121, 122, 123, 124],
        &[15, 22, 29, 36, 37, 38, 39, 40, 41, 83],
        &[50, 58, 66, 74, 117],
        &[50, 93, 101, 109, 117],
        &[9, 59, 25, 75],
        &[9, 59, 109, 75],
        &[16, 24, 32, 75],
        &[16, 24, 32, 82],
        &[7, 14, 21, 28, 70, 77, 119, 120, 121, 122, 123, 124],
        &[7, 14, 21, 28, 35, 36, 37, 38, 39, 40, 41, 83],
        &[42, 50, 58, 66, 109, 117],
        &[42, 85, 93, 101, 109, 117],
        &[7, 43, 9, 59, 109, 75],
        &[7, 57, 107, 108, 109, 75],
        &[8, 16, 24, 32, 82],
        &[8, 16, 24, 32, 82],
    ];
    let assets = Assets::new(std::path::Path::new("."));
    for (mask, &expected) in traces.iter().enumerate() {
        let x = xml::parse(&format!(
            r#"<path values="BSFC" from="S" to="F" on="B" color="C" inertia="{}" edges="{}" vertices="{}" longest="{}"/>"#,
            mask & 1 != 0,
            mask & 2 != 0,
            mask & 4 != 0,
            mask & 8 != 0
        ))?;
        let grid = Grid::load(&x, [7, 6, 3])?;
        let mut node = load(&x, &grid, 0, &assets)?;
        let mut ctx = Ctx {
            grid,
            rng: Rng::new(42),
            changes: vec![],
            first: vec![0],
            counter: 0,
            gif: false,
            solver_failed: false,
        };
        ctx.grid.state[0] = 1;
        ctx.grid.state[8] = 1;
        assert!(!node.go(&mut ctx)?);
        ctx.grid.state[125] = 2;
        assert!(node.go(&mut ctx)?);
        assert_eq!(ctx.changes, expected, "mask {mask}");
    }
    Ok(())
}
