use crate::{J, Q, R, V, fail, num, obj, read_config, tracks};
use std::path::Path;

struct Sample {
    pos: V,
    rot: Q,
    fov: f64,
}

fn sample(row: &J, frame: usize, fps: f64) -> R<Sample> {
    if row["frame"].u()? != frame {
        return fail("expected consecutive camera_out frames");
    }
    if (row["time_s"].f()? - frame as f64 / fps).abs() > 1e-6 {
        return fail("time_s must match frame / fps");
    }
    if row["projection"] != J::Null && row["projection"].s()? != "perspective" {
        return fail("camera-motion requires a perspective projection");
    }
    let pos = V::from(row["pos"].numbers().map_err(|e| format!("pos: {e}"))?);
    let [x, y, z, w] = row["rot_quat"]
        .numbers()
        .map_err(|e| format!("rot_quat: {e}"))?;
    let q = Q(V(x, y, z), w);
    if !(1e-30..=f64::MAX).contains(&q.dot(q)) {
        return fail("invalid rot_quat length");
    }
    let fov = row["fov_deg"].f()?;
    if fov <= 0. || fov >= 180. {
        return fail("fov_deg must be between 0 and 180 degrees, exclusive");
    }
    Ok(Sample {
        pos,
        rot: q.unit(),
        fov,
    })
}

#[derive(Default)]
struct Peak(Option<(usize, f64)>);

impl Peak {
    fn observe(&mut self, frame: usize, value: f64) -> R<()> {
        if !value.is_finite() {
            return fail(&format!("camera motion overflow at frame {frame}"));
        }
        if self.0.is_none_or(|(_, max)| value > max) {
            self.0 = Some((frame, value));
        }
        Ok(())
    }

    fn json(self) -> J {
        self.0.map_or(J::Null, |(frame, value)| {
            obj([("frame", num(frame)), ("value", J::Num(value))])
        })
    }
}

fn shot(
    samples: &[Sample],
    start: usize,
    fps: f64,
    q: &super::reel::Query<'_>,
    result: &mut Vec<J>,
) -> R<()> {
    let mut distance = 0.;
    let (mut entry, mut exit) = (J::Null, J::Null);
    let (mut speed, mut accel) = (Peak::default(), Peak::default());
    let (mut rotation, mut fov) = (Peak::default(), Peak::default());
    for (i, b) in samples.iter().enumerate() {
        let frame = start + i;
        if q.frames
            .is_some_and(|[first, last]| !(first..=last).contains(&frame))
        {
            continue;
        }
        let mut rates = [J::Null, J::Null, J::Null, J::Null];
        if i > 0 {
            let a = &samples[i - 1];
            let step = b.pos - a.pos;
            let len = step.len();
            let delta = a.rot.inv() * b.rot;
            let turn = 2. * delta.0.len().atan2(delta.1.abs()).to_degrees() * fps;
            let zoom = (b.fov - a.fov).abs() * fps;
            speed.observe(frame, len * fps)?;
            rotation.observe(frame, turn)?;
            fov.observe(frame, zoom)?;
            let acceleration = if let Some(next) = samples.get(i + 1) {
                let value = (next.pos - b.pos - step).len() * fps * fps;
                accel.observe(frame, value)?;
                J::Num(value)
            } else {
                J::Null
            };
            if q.frames.is_some() {
                rates = [J::Num(len * fps), acceleration, J::Num(turn), J::Num(zoom)];
            } else {
                distance += len;
                if i == 1 {
                    entry = J::Num(len * fps);
                }
                exit = J::Num(len * fps);
            }
        }
        if q.frames.is_some() {
            let [speed, accel, rotation, fov] = rates;
            result.push(obj([
                ("frame", num(frame)),
                ("time_s", J::Num(frame as f64 / fps)),
                (
                    "is_cut",
                    J::Bool(i == 0 && q.cuts.binary_search(&frame).is_ok()),
                ),
                ("speed_m_s", speed),
                ("accel_m_s2", accel),
                ("rotation_deg_s", rotation),
                ("fov_deg_s", fov),
            ]));
        }
    }
    if q.frames.is_none() {
        result.push(obj([
            ("start", num(start)),
            ("end", num(start + samples.len() - 1)),
            ("distance_m", J::Num(distance)),
            ("entry_m_s", entry),
            ("exit_m_s", exit),
            ("peak_speed_m_s", speed.json()),
            ("peak_accel_m_s2", accel.json()),
            ("peak_rotation_deg_s", rotation.json()),
            ("peak_fov_deg_s", fov.json()),
        ]));
    }
    Ok(())
}

pub(super) fn report(args: &[String]) -> R<J> {
    let q = super::reel::query(args)?;
    let track = read_config(Path::new(q.file))?;
    let fps = tracks::rate(&track["fps"], 0.)?;
    let rows = track["frames"]
        .items()
        .map_err(|e| format!("frames: {e}"))?;
    let first = rows.first().ok_or("empty camera_out frames")?["frame"].u()?;
    let mut samples = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        samples.push(sample(row, first + i, fps).map_err(|e| format!("frames[{i}]: {e}"))?);
    }
    let end = first + samples.len();
    if let Some([lo, hi]) = q.frames
        && (lo < first || hi >= end)
    {
        return fail(&format!(
            "--frames must be within the track {first}..{end} (end exclusive)"
        ));
    }
    let mut result = Vec::new();
    let mut start = first;
    for &cut in &q.cuts {
        if cut <= start || cut >= end {
            return fail(&format!(
                "cut {cut} must be after {start} and within the track"
            ));
        }
        shot(
            &samples[start - first..cut - first],
            start,
            fps,
            &q,
            &mut result,
        )?;
        start = cut;
    }
    shot(&samples[start - first..], start, fps, &q, &mut result)?;
    Ok(obj([
        ("fps", J::Num(fps)),
        (
            if q.frames.is_some() {
                "frames"
            } else {
                "shots"
            },
            J::Arr(result),
        ),
    ]))
}
