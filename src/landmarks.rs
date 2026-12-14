use crate::{R, buffers::read_file, fail, json::*, tracks::numpy};
use std::{collections::BTreeMap, path::Path};
pub const MEDIAPIPE: &str = "nose eye_inner.L eye.L eye_outer.L eye_inner.R eye.R eye_outer.R ear.L ear.R mouth.L mouth.R shoulder.L shoulder.R elbow.L elbow.R wrist.L wrist.R pinky.L pinky.R index.L index.R thumb.L thumb.R hip.L hip.R knee.L knee.R ankle.L ankle.R heel.L heel.R toe.L toe.R";
pub fn read(p: &Path, j: &J) -> R<J> {
    Ok(candidates(p, j, false)?.remove(0))
}
pub(crate) fn video_track(j: &J, panel: Option<&str>) -> R<J> {
    let doc = &j["views2d"];
    if let Ok(p) = doc.s()
        && Path::new(p)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("npz"))
    {
        return read(Path::new(p), j);
    }
    let mut track = crate::stages::named_views(j, "views2d")?;
    if track["joints"] == J::Null {
        let J::Obj(mut views) = track else {
            return fail("views2d must be a track or a map of camera panels");
        };
        track = match panel {
            Some(name) => views
                .remove(name)
                .ok_or_else(|| format!("views2d missing panel {name}"))?,
            None if views.len() == 1 => views.pop_first().unwrap().1,
            None => {
                return fail("views2d needs exactly one panel for a single video; pass one track");
            }
        };
        if let Ok(p) = track.s() {
            return read(Path::new(p), j);
        }
    }
    crate::tracks::check(&track, 2..=3)?;
    Ok(track)
}
pub fn candidates(p: &Path, j: &J, all: bool) -> R<Vec<J>> {
    if !p.extension().is_some_and(|s| s.eq_ignore_ascii_case("npz")) {
        let doc = crate::read_config(p)?;
        // A views manifest ({panel: path}) comes through here too; only a track document has joints.
        if doc["joints"] != J::Null || doc.obj().is_err() {
            crate::tracks::check(&doc, 2..=3).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        return Ok(vec![doc]);
    }
    let budget = crate::system::mem_budget_bytes();
    let bytes = read_file(p, budget as u64)?;
    let le = |i: usize, n: usize| -> R<usize> {
        Ok(bytes
            .get(i..i + n)
            .ok_or("truncated ZIP")?
            .iter()
            .enumerate()
            .map(|(k, b)| (*b as usize) << (k * 8))
            .sum())
    };
    let end = bytes
        .windows(4)
        .rposition(|s| s == b"PK\x05\x06")
        .ok_or("missing ZIP directory")?;
    let mut offset = le(end + 16, 4)?;
    let mut arrays = BTreeMap::new();
    for _ in 0..le(end + 10, 2)? {
        if bytes.get(offset..offset + 4) != Some(b"PK\x01\x02") {
            return fail("invalid NPZ directory");
        }
        if le(offset + 10, 2)? != 0 {
            return fail(
                "expected existing pipeline numpy.savez (stored) NPZ; use JSON for compressed data",
            );
        }
        let n = le(offset + 28, 2)?;
        let extra = le(offset + 30, 2)?;
        let comment = le(offset + 32, 2)?;
        let local = le(offset + 42, 4)?;
        let name = std::str::from_utf8(
            bytes
                .get(offset + 46..offset + 46 + n)
                .ok_or("short NPZ name")?,
        )?;
        let start = local + 30 + le(local + 26, 2)? + le(local + 28, 2)?;
        let data = bytes
            .get(start..start + le(offset + 20, 4)?)
            .ok_or("invalid ZIP entry")?;
        arrays.insert(name, numpy(data)?);
        offset += 46 + n + extra + comment
    }
    let x = arrays.get("img_c.npy").ok_or("missing img_c.npy")?;
    let v = arrays.get("vis_c.npy").ok_or("missing vis_c.npy")?;
    let f = arrays.get("fps.npy").ok_or("missing fps.npy")?;
    let pass = j["detection_pass"].opt_u(0)?;
    let conf = j["min_confidence"].opt_f(if all { 0. } else { 0.3 })?;
    if !(0.0..=1.0).contains(&conf) {
        return fail("min_confidence must be between 0 and 1");
    }
    if x.0.len() != 4
        || x.0[3] != 2
        || x.0[1] == 0
        || x.0[2] == 0
        || v.0 != x.0[..3]
        || pass >= x.0[0]
        || !f.0.is_empty()
    {
        return fail(
            "expected (passes,frames,joints,2) pixels, matching visibility and scalar fps",
        );
    }
    let val = |a: &(Vec<usize>, usize, &[u8]), idx: usize| {
        let b = &a.2[idx * a.1..(idx + 1) * a.1];
        if a.1 == 4 {
            f32::from_le_bytes(b.try_into().unwrap()) as f64
        } else {
            f64::from_le_bytes(b.try_into().unwrap())
        }
    };
    let names = if j["joint_names"] == J::Null {
        MEDIAPIPE.split_whitespace().collect::<Vec<_>>()
    } else {
        j["joint_names"]
            .items()?
            .iter()
            .map(J::s)
            .collect::<R<Vec<_>>>()?
    };
    if names.len() != x.0[2]
        || names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != names.len()
    {
        return fail(
            "provide one distinct joint_names entry per NPZ landmark; default is MediaPipe 33",
        );
    }
    let count = x.0[1];
    let passes = if all && j["detection_pass"] == J::Null {
        0..x.0[0]
    } else {
        pass..pass + 1
    };
    // Each populated point retains its array plus three numeric values.
    let row = count.saturating_mul(4 * size_of::<J>());
    let per_pass = names.iter().fold(3 * size_of::<J>() + 256, |bytes, name| {
        bytes
            .saturating_add(row)
            .saturating_add(name.len() + 64 + size_of::<J>())
    });
    if passes.len().saturating_mul(per_pass) > budget.saturating_sub(bytes.len()) {
        return fail("NPZ exceeds working-memory budget; select detection_pass or raise --mem-mb");
    }
    let mut out = vec![];
    for pass in passes {
        crate::system::check_canceled()?;
        let mut joints = obj([]);
        for (k, &name) in names.iter().enumerate() {
            joints[name] = arr((0..count).map(|t| {
                let i = (pass * count + t) * names.len() + k;
                let (u, y, c) = (val(x, i * 2), val(x, i * 2 + 1), val(v, i));
                if [u, y, c].iter().all(|n| n.is_finite()) && c >= conf {
                    nums([u, y, c])
                } else {
                    J::Null
                }
            }))
        }
        out.push(obj([
            ("joints", joints),
            ("fps", J::Num(val(f, 0))),
            ("frames", num(count)),
        ]));
    }
    Ok(out)
}
