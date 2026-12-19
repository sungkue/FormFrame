// Copyright (C) 2022 Maxim Gumin, The MIT License (MIT)
// Port of MarkovJunior Field.cs.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy)]
pub(crate) struct Field {
    pub(crate) recompute: bool,
    pub(crate) essential: bool,
    inversed: bool,
    zero: u32,
    substrate: u32,
}

pub(crate) fn load(x: &Xml, g: &Grid) -> R<Vec<Option<Field>>> {
    let mut fields = Vec::new();
    for f in x.children.iter().filter(|n| n.name == "field") {
        let symbol = f
            .req("for")?
            .parse::<char>()
            .map_err(|_| "field.for must be one character")?;
        let color = g.value(symbol)? as usize;
        let from = f.attr("from");
        if fields.is_empty() {
            fields.resize(g.chars.len(), None);
        }
        fields[color] = Some(Field {
            recompute: f.flag("recompute", false)?,
            essential: f.flag("essential", false)?,
            inversed: from.is_some(),
            zero: g.wave(match from {
                Some(s) => s,
                None => f.req("to")?,
            })?,
            substrate: g.wave(f.req("on")?)?,
        });
    }
    Ok(fields)
}

impl Field {
    // All sources start together. The queue holds one 32-bit cell index per
    // frontier entry; the distance is already in the output array.
    pub(crate) fn compute(&self, p: &mut [i32], g: &Grid) -> bool {
        let [width, height, _] = g.dim;
        let plane = width * height;
        let mut queue = VecDeque::new();
        for (i, (&v, pot)) in g.state.iter().zip(p.iter_mut()).enumerate() {
            if self.zero & (1 << v) != 0 {
                *pot = 0;
                queue.push_back(i as u32);
            } else {
                *pot = -1;
            }
        }
        if queue.is_empty() {
            return false;
        }
        if queue.len() == g.len() || self.substrate & !self.zero == 0 {
            return true;
        }
        while let Some(i) = queue.pop_front() {
            let i = i as usize;
            let d = p[i] + 1;
            let mut visit = |j: usize| {
                if p[j] == -1 && self.substrate & (1 << g.state[j]) != 0 {
                    p[j] = d;
                    queue.push_back(j as u32);
                }
            };
            let xy = i % plane;
            let x = xy % width;
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < width {
                visit(i + 1);
            }
            if xy >= width {
                visit(i - width);
            }
            if xy + width < plane {
                visit(i + width);
            }
            if i >= plane {
                visit(i - plane);
            }
            if i + plane < g.len() {
                visit(i + plane);
            }
        }
        true
    }
}

pub(crate) fn delta(
    g: &Grid,
    r: &Rule,
    [x, y, z]: [usize; 3],
    fields: &[Option<Field>],
    potentials: &[Vec<i32>],
) -> Option<i32> {
    let signed = |c: usize, p: i32| {
        if fields.get(c).is_some_and(|f| f.is_some_and(|v| v.inversed)) {
            -p
        } else {
            p
        }
    };
    let mut sum = 0i32;
    let [w, h, _] = r.im;
    let mut i = g.index(x, y, z);
    let mut dx = 0;
    let mut dy = 0;
    for (&mask, &out) in r.input.iter().zip(&r.output) {
        // Upstream tests the entire input mask, including unions.
        if out != 255 && mask & (1 << out) == 0 {
            let new = out as usize;
            let np = potentials[new][i];
            if np == -1 {
                return None;
            }
            let old = g.state[i] as usize;
            sum = sum.wrapping_add(signed(new, np) - signed(old, potentials[old][i]));
        }
        dx += 1;
        i += 1;
        if dx == w {
            i += g.dim[0] - w;
            dx = 0;
            dy += 1;
            if dy == h {
                i += g.dim[0] * (g.dim[1] - h);
                dy = 0;
            }
        }
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_crosses_layers_but_not_row_edges() -> R<()> {
        let x = xml::parse(
            r#"<one values="BWO"><field for="B" from="W" on="B" essential="True"/></one>"#,
        )?;
        let mut g = Grid::load(&x, [3, 2, 2])?;
        let f = load(&x, &g)?[0].unwrap();
        assert!(f.essential && f.inversed && !f.recompute);
        let mut p = [42; 12];
        assert!(!f.compute(&mut p, &g));
        assert_eq!(p, [-1; 12]);
        g.state
            .copy_from_slice(&[0, 2, 1, 0, 2, 0, 0, 0, 0, 0, 2, 0]);
        assert!(f.compute(&mut p, &g));
        assert_eq!(p, [4, -1, 0, 5, -1, 1, 3, 2, 1, 4, -1, 2]);
        Ok(())
    }
}
