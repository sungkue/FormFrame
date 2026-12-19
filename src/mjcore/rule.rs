// Port of MarkovJunior Rule.cs, Copyright (c) 2022 Maxim Gumin (MIT).
use super::*;

type Dim = [usize; 3];
type Pattern = (Vec<char>, Dim);

#[derive(Clone, Debug, Default)]
pub(crate) struct Rule {
    pub input: Vec<u32>,
    pub output: Vec<u8>,
    pub im: Dim,
    pub om: Dim,
    pub p: f64,
    #[allow(dead_code)]
    pub original: bool,
    pub ishifts: Vec<Vec<Dim>>,
    pub oshifts: Vec<Vec<Dim>>,
    pub binput: Vec<u8>,
}

fn parse(s: &str) -> R<Pattern> {
    let layer = s.split(' ').next().unwrap_or("");
    let w = layer.split('/').next().unwrap_or("").chars().count();
    let h = layer.split('/').count();
    let dim = [w, h, s.split(' ').count()];
    let mut data = Vec::with_capacity(volume(dim)?);
    for z in s.split(' ').rev() {
        let base = data.len();
        for y in z.split('/') {
            let start = data.len();
            data.extend(y.chars());
            if data.len() - start != w {
                return Err("non-rectangular rule row".into());
            }
        }
        if data.len() - base != w * h {
            return Err("non-rectangular rule layer".into());
        }
    }
    Ok((data, dim))
}

// Reflection reverses X. Both rotations additionally exchange X with Y or Z.
fn transform<T: Copy>(src: &[T], d: Dim, axis: usize) -> (Vec<T>, Dim) {
    let mut dim = d;
    dim.swap(0, axis);
    let mut dst = Vec::with_capacity(src.len());
    for z in 0..dim[2] {
        for y in 0..dim[1] {
            for x in 0..dim[0] {
                let mut a = [x, y, z];
                a.swap(0, axis);
                dst.push(src[d[0] - 1 - a[0] + d[0] * (a[1] + d[1] * a[2])]);
            }
        }
    }
    (dst, dim)
}

impl Rule {
    fn transformed(&self, axis: usize) -> Rule {
        let (input, im) = transform(&self.input, self.im, axis);
        let (output, om) = transform(&self.output, self.om, axis);
        Rule {
            input,
            output,
            im,
            om,
            p: self.p,
            ..Rule::default()
        }
    }

    fn index(&mut self, colors: usize) {
        let all = u32::MAX >> (32 - colors);
        let [w, h, _] = self.im;
        self.ishifts = vec![Vec::new(); colors];
        if self.im == self.om {
            self.oshifts = vec![Vec::new(); colors];
        }
        self.binput.reserve(self.input.len());
        for (i, &v) in self.input.iter().enumerate() {
            let xyz = [i % w, i / w % h, i / (w * h)];
            self.binput.push(if v == all {
                255
            } else {
                v.trailing_zeros() as u8
            });
            let mut bits = v;
            while bits != 0 {
                self.ishifts[bits.trailing_zeros() as usize].push(xyz);
                bits &= bits - 1;
            }
            if !self.oshifts.is_empty() {
                let o = self.output[i];
                if o == 255 {
                    for list in &mut self.oshifts {
                        list.push(xyz);
                    }
                } else {
                    self.oshifts[o as usize].push(xyz);
                }
            }
        }
    }

    #[inline]
    pub(crate) fn matches(&self, g: &Grid, [x, y, z]: Dim) -> bool {
        let [w, h, d] = self.im;
        let [mx, my, mz] = g.dim;
        if w > mx.saturating_sub(x) || h > my.saturating_sub(y) || d > mz.saturating_sub(z) {
            return false;
        }
        let mut i = 0;
        for dz in z..z + d {
            for dy in y..y + h {
                let start = x + mx * (dy + my * dz);
                for &v in &g.state[start..start + w] {
                    if self.input[i] & (1u32 << v) == 0 {
                        return false;
                    }
                    i += 1;
                }
            }
        }
        true
    }
}

pub(crate) fn load(x: &Xml, gin: &Grid, gout: &Grid, sym: Sym, assets: &Assets) -> R<Vec<Rule>> {
    let d2 = gin.dim[2] == 1;
    let same = std::ptr::eq(gin, gout);
    let sym = if same {
        symmetry::get(d2, x.attr("symmetry"), sym)?
    } else {
        sym
    };
    let resource = |name: &str| -> R<Pattern> {
        let legend: Vec<_> = x.req("legend")?.chars().collect();
        let ext = if d2 { "png" } else { "vox" };
        let folder = &gout.folder;
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let (pixels, dim) = assets.bitmap(&format!("resources/rules/{prefix}{name}.{ext}"))?;
        if volume(dim)? != pixels.len() {
            return Err("inconsistent rule bitmap dimensions".into());
        }
        let mut ords = std::collections::HashMap::new();
        let mut codes = Vec::with_capacity(pixels.len());
        for pixel in pixels {
            let next = ords.len();
            let k = *ords.entry(pixel).or_insert(next);
            codes.push(
                *legend
                    .get(k)
                    .ok_or_else(|| format!("insufficient legend colors for {name}"))?,
            );
        }
        Ok((codes, dim))
    };
    let ((left, im), (right, om)) = if let Some(name) = x.attr("file") {
        if ["in", "out", "fin", "fout"]
            .iter()
            .any(|k| x.attr(k).is_some())
        {
            return Err("rule file conflicts with in/out attributes".into());
        }
        let (all, [w, h, d]) = resource(name)?;
        if w % 2 != 0 {
            return Err(format!("odd width in {name}"));
        }
        let mut left = Vec::with_capacity(all.len() / 2);
        let mut right = Vec::with_capacity(all.len() / 2);
        for row in all.chunks_exact(w) {
            left.extend_from_slice(&row[..w / 2]);
            right.extend_from_slice(&row[w / 2..]);
        }
        ((left, [w / 2, h, d]), (right, [w / 2, h, d]))
    } else {
        let left = match x.attr("in") {
            Some(s) => parse(s)?,
            None => resource(x.req("fin")?)?,
        };
        let right = match x.attr("out") {
            Some(s) => parse(s)?,
            None => resource(x.req("fout")?)?,
        };
        (left, right)
    };
    if same && im != om {
        return Err("non-matching rule pattern sizes".into());
    }
    let colors = gin.chars.len();
    if !(1..=32).contains(&colors) {
        return Err("expected 1..32 rule input colors".into());
    }
    let input = left
        .into_iter()
        .map(|c| {
            gin.waves
                .get(&c)
                .copied()
                .filter(|&v| v != 0 && v <= (u32::MAX >> (32 - colors)))
                .ok_or_else(|| format!("unknown rule input {c}"))
        })
        .collect::<R<Vec<_>>>()?;
    let output = right
        .into_iter()
        .map(|c| if c == '*' { Ok(255) } else { gout.value(c) })
        .collect::<R<Vec<_>>>()?;
    let p = x.get("p", 1.0_f64)?;
    if !p.is_finite() {
        return Err("nonfinite rule probability".into());
    }
    // Bound memory before constructing rotated patterns, including intermediate rotations.
    let mask = sym & if d2 { 0xff } else { 0xffff_ffff_ffff };
    let group = (64 - mask.leading_zeros() as usize).div_ceil(2)
        + (mask & 0xaaaa_aaaa_aaaa).count_ones() as usize;
    if input.len() * 4 + output.len() > (128 * 1024 * 1024) / group.max(1) {
        return Err("rule symmetry expansion too large".into());
    }
    let rule = Rule {
        input,
        output,
        im,
        om,
        p,
        original: true,
        ..Rule::default()
    };
    let mut rules = symmetry::variants(
        rule,
        d2,
        sym,
        |r| r.transformed(1),
        |r| r.transformed(0),
        |r| r.transformed(2),
        |a, b| a.im == b.im && a.om == b.om && a.input == b.input && a.output == b.output,
    );
    // Map rules never use reverse indexes, and their output alphabet may differ.
    if same {
        if let Some(r) = rules.first() {
            let count = r
                .input
                .iter()
                .map(|v| v.count_ones() as usize)
                .sum::<usize>()
                + r.output
                    .iter()
                    .map(|&v| if v == 255 { colors } else { 1 })
                    .sum::<usize>();
            if count > (128 * 1024 * 1024 / size_of::<Dim>()) / rules.len() {
                return Err("rule shift index too large".into());
            }
        }
        for r in &mut rules {
            r.index(colors);
        }
    }
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layer_order_symmetry_and_shifts() {
        let (s, d) = parse("ab/cd ef/gh").unwrap();
        assert_eq!(s.iter().collect::<String>(), "efghabcd");
        assert_eq!(transform(&s, d, 1).0.iter().collect::<String>(), "fhegbdac");
        assert_eq!(transform(&s, d, 2).0.iter().collect::<String>(), "fbhdeagc");
        assert!(parse("ab/c").is_err());
        assert!(parse("ab/cd ef").is_err());
        let mut rule = Rule {
            im: [2, 1, 1],
            om: [2, 1, 1],
            input: vec![3, 1],
            output: vec![255, 1],
            ..Rule::default()
        };
        rule.index(2);
        assert_eq!(rule.binput, [255, 0]);
        assert_eq!(rule.ishifts[1], [[0, 0, 0]]);
        assert_eq!(rule.oshifts[1], [[0, 0, 0], [1, 0, 0]]);
    }
}
