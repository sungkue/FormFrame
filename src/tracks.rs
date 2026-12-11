use crate::{R, fail, json::*, math::*};
use std::collections::BTreeMap;
pub type Tracks = BTreeMap<String, Vec<V>>;
pub fn numpy(bytes: &[u8]) -> R<(Vec<usize>, usize, &[u8])> {
    if bytes.get(..6) != Some(b"\x93NUMPY") {
        return fail("invalid NPY magic");
    }
    let h = match bytes.get(6) {
        Some(1) => 10,
        Some(2 | 3) => 12,
        _ => return fail("unsupported NPY version"),
    };
    let len = bytes
        .get(8..h)
        .ok_or("short NPY header")?
        .iter()
        .enumerate()
        .map(|(i, b)| (*b as usize) << (8 * i))
        .sum::<usize>();
    let hdr = std::str::from_utf8(bytes.get(h..h + len).ok_or("short NPY header")?)?
        .replace('"', "'")
        .replace(' ', "");
    if !hdr.contains("'fortran_order':False") {
        return fail("expected C-order NPY");
    }
    let size: usize = if hdr.contains("'descr':'<f4'") {
        4
    } else if hdr.contains("'descr':'<f8'") {
        8
    } else {
        return fail("expected little-endian float32/float64 NPY");
    };
    let shape = hdr
        .split("'shape':(")
        .nth(1)
        .and_then(|s| s.split(')').next())
        .ok_or("missing NPY shape")?
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::parse::<usize>)
        .collect::<Result<Vec<_>, _>>()?;
    let data = &bytes[h + len..];
    if shape.iter().try_fold(size, |n, k| n.checked_mul(*k)) != Some(data.len()) {
        return fail("NPY size mismatch");
    }
    Ok((shape, size, data))
}
pub(crate) fn npy(bytes: &[u8], names: &[J]) -> R<Tracks> {
    let (shape, size, data) = numpy(bytes)?;
    if shape.len() != 3
        || shape[1] != names.len()
        || shape[2] != 3
        || shape.iter().try_fold(size, |a, b| a.checked_mul(*b)) != Some(data.len())
    {
        return fail("expected NPY shape [frames, named joints, 3]");
    }
    let mut tracks = Tracks::new();
    for (j, name) in names.iter().enumerate() {
        let mut line = Vec::with_capacity(shape[0]);
        for t in 0..shape[0] {
            let n = |a| {
                let i = ((t * names.len() + j) * 3 + a) * size;
                let b = &data[i..i + size];
                if size == 4 {
                    f32::from_le_bytes(b.try_into().unwrap()) as f64
                } else {
                    f64::from_le_bytes(b.try_into().unwrap())
                }
            };
            line.push(V(n(0usize), n(1), n(2)))
        }
        tracks.insert(name.s()?.into(), line);
    }
    Ok(tracks)
}
/// Checks a JSON joint-track document where it is read, so a malformed file names the bad value:
/// `{"joints":{name:[point|null, ...]}, "fps"?, "meters_per_unit"?}` with `dims` numbers per point.
pub(crate) fn check(doc: &J, dims: std::ops::RangeInclusive<usize>) -> R<()> {
    let point = if dims == (3..=3) {
        "[x, y, z]"
    } else {
        "[u, v] or [u, v, confidence]"
    };
    let shape = format!("{{\"joints\":{{\"<name>\":[{point}, null, ...]}}}}");
    doc.obj()
        .map_err(|_| format!("expected an object like {shape}, got {}", doc.got()))?;
    let joints = doc["joints"].obj().map_err(|_| {
        format!(
            "joints: expected an object like {shape}, got {}",
            doc["joints"].got()
        )
    })?;
    for (name, line) in joints {
        let frames = line.items().map_err(|_| {
            format!(
                "joints.{name}: expected an array with one {point} or null per frame, got {}",
                line.got()
            )
        })?;
        for (i, p) in frames.iter().enumerate() {
            if *p != J::Null
                && !p
                    .items()
                    .is_ok_and(|a| dims.contains(&a.len()) && a.iter().all(|x| x.f().is_ok()))
            {
                let shown: String = p.dump().chars().take(48).collect();
                return fail(&format!(
                    "joints.{name}[{i}]: expected {point} or null, got {shown}"
                ));
            }
        }
    }
    for k in ["fps", "meters_per_unit"] {
        if doc[k] != J::Null {
            doc[k].f().map_err(|e| format!("{k}: {e}"))?;
        }
    }
    doc["frames"].opt_u(0).map_err(|e| format!("frames: {e}"))?;
    Ok(())
}
pub(crate) fn point(x: &J) -> R<V> {
    if *x == J::Null {
        return Ok(V(f64::NAN, 0., 0.));
    }
    Ok(x.numbers::<3>()?.into())
}
pub fn fill(v: &mut [V]) -> R<usize> {
    let mut i = 0;
    let mut count = 0;
    while i < v.len() {
        if v[i].len().is_finite() {
            i += 1;
            continue;
        }
        let start = i;
        while i < v.len() && !v[i].len().is_finite() {
            i += 1
        }
        let end = i;
        count += end - start;
        let l = if start > 0 {
            v[start - 1]
        } else {
            *v.get(end).ok_or("joint missing in every frame")?
        };
        let r = v.get(end).copied().unwrap_or(l);
        for (k, p) in v[start..end].iter_mut().enumerate() {
            *p = l.lerp(r, (k + 1) as f64 / (end - start + 1) as f64)
        }
    }
    Ok(count)
}
fn sample(l: &[V], f: f64) -> V {
    let i = (f.floor() as usize).min(l.len() - 1);
    if f.fract() == 0. {
        return l[i];
    }
    l[i].lerp(l[(i + 1).min(l.len() - 1)], f.fract())
}
pub(crate) fn track(t: &Tracks, name: &str, f: f64) -> R<V> {
    let mut sum = V::default();
    let mut n = 0;
    for part in name.split('+') {
        let line = t.get(part).ok_or_else(|| {
            format!(
                "missing keypoint {part}{}",
                crate::discovery::name_help(part, t.keys().map(String::as_str))
            )
        })?;
        sum = sum + sample(line, f);
        n += 1
    }
    Ok(sum * (1. / n as f64))
}
pub(crate) fn axes(cfg: &J, v: V) -> R<V> {
    if cfg["axes"] == J::Null {
        return Ok(v);
    }
    let rows = cfg["axes"].items()?;
    if rows.len() != 3 {
        return fail("axes must be 3x3");
    }
    let row = |i: usize| -> R<f64> { Ok(V::from(rows[i].numbers::<3>()?).dot(v)) };
    Ok(V(row(0)?, row(1)?, row(2)?))
}
pub fn rate(j: &J, d: f64) -> R<f64> {
    let f = j.opt_f(d)?;
    if !(1.0..=240.0).contains(&f) {
        return fail("fps must be 1..240");
    }
    Ok(f)
}
pub fn fix_swaps(tracks: &mut Tracks, groups: &J, n: usize) -> R<Vec<usize>> {
    let mut changes = vec![];
    for group in groups.list()? {
        let pairs = group
            .items()?
            .iter()
            .map(|a| {
                let p = a.items()?;
                if p.len() != 2 {
                    return fail("swap pair length");
                }
                let (l, r) = (p[0].s()?, p[1].s()?);
                if l == r || !tracks.contains_key(l) || !tracks.contains_key(r) {
                    return fail("invalid swap pair");
                }
                Ok((l, r))
            })
            .collect::<R<Vec<_>>>()?;
        for t in 1..n {
            let (mut keep, mut flip) = (0., 0.);
            for &(l, r) in &pairs {
                let (a, b) = (&tracks[l], &tracks[r]);
                keep += (a[t] - a[t - 1]).len() + (b[t] - b[t - 1]).len();
                flip += (a[t] - b[t - 1]).len() + (b[t] - a[t - 1]).len()
            }
            if flip < keep * 0.65 {
                for &(l, r) in &pairs {
                    let v = tracks[l][t];
                    tracks.get_mut(l).unwrap()[t] = tracks[r][t];
                    tracks.get_mut(r).unwrap()[t] = v
                }
                changes.push(t)
            }
        }
    }
    Ok(changes)
}
