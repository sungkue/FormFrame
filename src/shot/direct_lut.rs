use crate::{R, fail};

pub(crate) struct Lut {
    n: usize,
    min: [f32; 3],
    mul: [f32; 3],
    colors: Vec<[f32; 3]>,
}

impl Lut {
    pub(crate) fn load(file: &str) -> R<Self> {
        if std::fs::metadata(file)?.len() > 32 << 20 {
            return fail("direct.lut exceeds 32 MiB");
        }
        let text = std::fs::read_to_string(file)?;
        let mut n = 0usize;
        let mut min = [0.; 3];
        let mut max = [1.; 3];
        let mut colors = vec![];
        for (i, line) in text.lines().enumerate() {
            let row = line.split('#').next().unwrap_or("").trim();
            if row.is_empty() || row.starts_with("TITLE ") {
                continue;
            }
            let err = || {
                format!(
                    "direct.lut line {}: expected 3D .cube directive or RGB triple",
                    i + 1
                )
            };
            if let Some(size) = row.strip_prefix("LUT_3D_SIZE") {
                if n != 0 {
                    return fail("duplicate LUT_3D_SIZE");
                }
                n = size.trim().parse()?;
                if !(2..=65).contains(&n) {
                    return fail("LUT_3D_SIZE must be 2..65");
                }
                continue;
            }
            let mut fields = row.split_ascii_whitespace();
            let tag = fields.clone().next().unwrap_or("");
            if matches!(tag, "DOMAIN_MIN" | "DOMAIN_MAX") {
                fields.next();
            }
            let mut rgb = [0f32; 3];
            for v in &mut rgb {
                *v = fields.next().ok_or_else(err)?.parse()?;
                if !v.is_finite() {
                    return fail("non-finite .cube component");
                }
            }
            if fields.next().is_some() {
                return fail(&err());
            }
            match tag {
                "DOMAIN_MIN" => min = rgb,
                "DOMAIN_MAX" => max = rgb,
                _ if colors.len() < n.pow(3) => colors.push(rgb),
                _ => return fail(&err()),
            }
        }
        if n == 0 || colors.len() != n.pow(3) || (0..3).any(|k| max[k] <= min[k]) {
            return fail("direct.lut needs N^3 samples and increasing RGB domain");
        }
        Ok(Self {
            n,
            min,
            mul: std::array::from_fn(|k| (n - 1) as f32 / (max[k] - min[k])),
            colors,
        })
    }
    pub(crate) fn apply(&self, img: &mut [u8]) {
        for px in img.as_chunks_mut::<3>().0 {
            let mut base = 0;
            let mut t = [0.; 3];
            for k in 0..3 {
                let x = ((px[k] as f32 / 255. - self.min[k]) * self.mul[k])
                    .clamp(0., (self.n - 1) as f32);
                let i = (x as usize).min(self.n - 2);
                t[k] = x - i as f32;
                base += i * self.n.pow(k as u32);
            }
            let lerp = |a: f32, b: f32, t: f32| a * (1. - t) + b * t;
            for (c, p) in px.iter_mut().enumerate() {
                let line = |i: usize| lerp(self.colors[i][c], self.colors[i + 1][c], t[0]);
                let plane = |i| lerp(line(i), line(i + self.n), t[1]);
                *p = (255. * lerp(plane(base), plane(base + self.n * self.n), t[2])).round() as u8;
            }
        }
    }
}
