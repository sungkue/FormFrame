//! Final display RGB differences, including screen passes which do not write the VFX mask.
use crate::{
    R, buffers, fail,
    img_decode::{DecodedImage, decode_png_rgba},
    json::{J, arr, num, obj, st},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn frames(dir: &Path) -> R<BTreeMap<usize, PathBuf>> {
    let mut files = BTreeMap::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        let Some(digits) = name
            .to_str()
            .and_then(|s| s.strip_prefix("rgb_"))
            .and_then(|s| s.strip_suffix(".png"))
        else {
            continue;
        };
        let f = digits
            .parse::<usize>()
            .map_err(|_| format!("invalid frame number: {name:?}"))?;
        if files.insert(f, item.path()).is_some() {
            return fail(&format!("duplicate frame {f} in {}", dir.display()));
        }
    }
    let mut keys = files.keys();
    let Some(mut prev) = keys.next() else {
        return fail(&format!("no rgb_NNNN.png frames in {}", dir.display()));
    };
    for f in keys {
        if f - prev != 1 {
            return fail(&format!("gap after frame {prev} in {}", dir.display()));
        }
        prev = f;
    }
    Ok(files)
}

fn png(path: &Path) -> R<DecodedImage> {
    let bytes = buffers::read_file(path, 256 << 20)?;
    let img = decode_png_rgba(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if img.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
        return fail(&format!(
            "{}: compare opaque RGB renders over the same backdrop",
            path.display()
        ));
    }
    Ok(img)
}

type Delta = [i16; 3];

fn step(a: &[Delta], b: &[Delta]) -> J {
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (0..3).map(|k| x[k].abs_diff(y[k])).max().unwrap() as u64)
        .sum();
    J::Num(sum as f64 / (a.len() as f64 * 255.))
}

pub(super) fn review(base: &Path, effect: &Path) -> R<J> {
    let shots = if effect.is_dir() {
        frames(effect)?
    } else {
        BTreeMap::from([(0, effect.to_owned())])
    };
    let plates = if base.is_dir() {
        let files = frames(base)?;
        if !effect.is_dir() || !shots.keys().eq(files.keys()) {
            return fail("base and effect sequences must have the same frame numbers");
        }
        Some(files)
    } else {
        None
    };
    let mut plate = if plates.is_none() {
        Some(png(base)?)
    } else {
        None
    };
    let mut rows = Vec::new();
    let (mut first, mut prev) = (Vec::new(), Vec::new());
    let (mut size, mut peak, mut max_sum, mut max_diff) = (None, J::Null, 0u64, 0u16);
    for (f, path) in shots {
        if let Some(files) = &plates {
            plate = Some(png(&files[&f])?);
        }
        let bg = plate.as_ref().unwrap();
        let fx = png(&path)?;
        let (w, h) = (fx.w, fx.h);
        if (w, h) != (bg.w, bg.h) || *size.get_or_insert((w, h)) != (w, h) {
            return fail(&format!(
                "base and effect dimensions must match across all frames (frame {f})"
            ));
        }
        let mut diff = Vec::with_capacity(w * h);
        let (mut sum, mut cover, mut strong, mut white) = (0u64, 0, 0, 0);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for (i, (a, b)) in bg
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(fx.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            let d: Delta = std::array::from_fn(|k| b[k] as i16 - a[k] as i16);
            diff.push(d);
            let v = d.map(i16::unsigned_abs).into_iter().max().unwrap();
            sum += v as u64;
            max_diff = max_diff.max(v);
            if v >= 12 {
                cover += 1;
                strong += usize::from(v >= 96);
                white += usize::from(b[..3].iter().all(|&c| c >= 250));
                x0 = x0.min(i % w);
                y0 = y0.min(i / w);
                x1 = x1.max(i % w + 1);
                y1 = y1.max(i / w + 1);
            }
        }
        if sum > max_sum {
            max_sum = sum;
            peak = num(f);
        }
        let share = |n: usize| {
            if cover == 0 {
                J::Null
            } else {
                J::Num(n as f64 / cover as f64)
            }
        };
        let motion = if prev.is_empty() {
            first = diff.clone();
            J::Null
        } else {
            step(&prev, &diff)
        };
        rows.push(arr([
            num(f),
            J::Num(sum as f64 / (w * h) as f64 / 255.),
            J::Num(cover as f64 / (w * h) as f64),
            share(strong),
            share(white),
            if cover == 0 {
                J::Null
            } else {
                arr([x0, y0, x1, y1].map(num))
            },
            motion,
        ]));
        prev = diff;
    }
    let (w, h) = size.unwrap();
    Ok(obj([
        ("size", arr([num(w), num(h)])),
        ("max_diff", num(max_diff as usize)),
        ("peak_f", peak),
        (
            "wrap_step",
            if rows.len() > 1 {
                step(&prev, &first)
            } else {
                J::Null
            },
        ),
        (
            "cols",
            arr([
                "f",
                "mean_delta",
                "cover",
                "strong",
                "white",
                "box_px",
                "step",
            ]
            .map(st)),
        ),
        ("rows", arr(rows)),
    ]))
}
