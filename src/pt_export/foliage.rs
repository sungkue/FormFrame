//! One mesh for the whole camera move. Only flatten subpixel folds of generated
//! broadleaves. Keep their outline, twigs, scanned terminal leaves and needles.
use crate::{
    environment::InstanceGroupBuilt,
    json::J,
    math::{M, V},
};

pub(super) struct View {
    lo: [f64; 3],
    hi: [f64; 3],
    projection: f64,
}

impl View {
    pub(super) fn for_shot(job: &J, photo: bool) -> Option<Self> {
        if !photo || job["instances"].list().ok()?.is_empty() {
            return None;
        }
        let dimension = |name| {
            std::env::var(name)
                .ok()?
                .parse::<u32>()
                .ok()
                .filter(|&n| n > 0)
        };
        let w = dimension("FORMFRAME_PT_WIDTH")?;
        let h = dimension("FORMFRAME_PT_HEIGHT")?;
        Self::new(job, w as f64, h as f64)
    }

    fn new(job: &J, width: f64, height: f64) -> Option<Self> {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut projection = 0_f64;
        let keys = job["camera_keys"].list().ok()?;
        let base = &job["camera"];
        let first = keys.iter().min_by_key(|k| k["frame"].u().unwrap_or(0));
        if base["pos"] == J::Null && first.is_none_or(|k| k["pos"] == J::Null) {
            return None; // automatic framing happens after export
        }
        // The box encloses all linearly interpolated camera positions. The
        // maximum projection derivative includes the corners of the image.
        for k in std::iter::once(base).chain(keys) {
            if k["pos"] != J::Null {
                for (i, x) in k["pos"].numbers::<3>().ok()?.into_iter().enumerate() {
                    lo[i] = lo[i].min(x);
                    hi[i] = hi[i].max(x);
                }
            }
            let t = (0.5 * k["fov_deg"].opt_f(45.).ok()?.to_radians()).tan();
            projection =
                projection.max(0.5 * height * (1. / t + t * (1. + (width / height).powi(2))));
        }
        Some(Self { lo, hi, projection })
    }

    pub(super) fn group(&self, group: &InstanceGroupBuilt) -> Option<f64> {
        let [x, y, z, r] = group.crown_center_ext.map(f64::from);
        let mut px = 0_f64;
        for item in &group.items {
            let m = M::from(item.mat.map(f64::from));
            let scale = m.0.map(V::len).into_iter().fold(0., f64::max);
            let p = m.pt(V(x, y, z)).a();
            let d = V::from(std::array::from_fn(|i| {
                p[i] - p[i].clamp(self.lo[i], self.hi[i])
            }))
            .len()
                - 3_f64.sqrt() * r * scale;
            if d <= 0. {
                return None;
            }
            px = px.max(self.projection * scale / d);
        }
        Some(px)
    }
}

type Face = [usize; 3];
const FOLDED: [Face; 8] = [
    [0, 2, 3],
    [1, 3, 4],
    [2, 5, 3],
    [3, 5, 6],
    [3, 6, 4],
    [4, 6, 7],
    [5, 8, 6],
    [6, 9, 7],
];
const FLAT: [Face; 4] = [[0, 2, 4], [2, 5, 4], [4, 5, 7], [5, 8, 7]];

pub(super) fn reduce(name: &str, faces: &[Face], points: &[V], px: f64) -> Option<Vec<Face>> {
    if !name.starts_with("leaf_broadleaf_") || px <= 0. || !px.is_finite() {
        return None;
    }
    let mut reduced = Vec::new();
    let mut start = 0;
    // The generator's stems and blades always contain a multiple of four
    // faces. Check the entire blade signature before replacing any indices.
    for i in (0..faces.len().saturating_sub(7)).step_by(4) {
        let base = faces[i][0];
        if i < start
            || faces[i][1] != base + 2
            || faces[i..i + 8] != FOLDED.map(|f| f.map(|j| base + j))
        {
            continue;
        }
        let v = points.get(base..base + 10)?;
        if v[0].a() != v[1].a() || v[8].a() != v[9].a() {
            continue;
        }
        if [2, 5].iter().all(|&j| {
            let (a, b) = (v[j], v[j + 2]);
            (a - b).len() * px <= 3. && (v[j + 1] - a.lerp(b, 0.5)).len() * px < 0.25
        }) {
            reduced.extend_from_slice(&faces[start..i]);
            reduced.extend(FLAT.map(|f| f.map(|j| base + j)));
            start = i + 8;
        }
    }
    if start == 0 {
        return None;
    }
    reduced.extend_from_slice(&faces[start..]);
    Some(reduced)
}

#[test]
fn folds_are_retained_up_close_and_for_unknown_meshes() {
    let mut points = [V::default(); 10];
    for j in [2, 5] {
        points[j] = V(-0.05, 0., j as f64 * 0.02);
        points[j + 1] = V(0., 0.015, j as f64 * 0.02);
        points[j + 2] = V(0.05, 0., j as f64 * 0.02);
    }
    points[8..].fill(V(0., 0., 0.2));
    let name = "leaf_broadleaf_sun_0";
    assert!(reduce(name, &FOLDED, &points, 100.).is_none());
    assert!(reduce("cloth", &FOLDED, &points, 10.).is_none());
    assert_eq!(reduce(name, &FOLDED, &points, 10.).unwrap(), FLAT);
}
