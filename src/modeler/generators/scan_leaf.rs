//! Leaf blade built from a scanned outline, emitted as a FormFrame `patch(...)` expression.

use std::f64::consts::TAU;

/// Blade along +Z, face +Y, base at the origin, tip at `(curl * len, -droop * len, len)`.
/// Rows are `[fraction of length, left half-width, right half-width]`: fractions strictly increase
/// from 0 to 1 and only the two end rows have zero width. Emits left margin, midrib and right margin
/// per row, so `n` rows give `4 * (n - 2)` triangles.
#[allow(dead_code)]
pub(super) fn blade(
    rows: &[[f64; 3]],
    len: f64,
    half_w: f64,
    fold: f64,
    droop: f64,
    curl: f64,
) -> String {
    debug_assert!(
        rows.len() >= 3,
        "a blade needs a row between its two points"
    );
    let pt = |x: f64, y: f64, z: f64| format!("({x:.6},{y:.6},{z:.6})");
    let rows: Vec<String> = rows
        .iter()
        .map(|&[t, left, right]| {
            let (x, z) = (curl * t * t * len, t * len);
            // Near level over the basal third, then arcs down to the tip.
            let y = droop * len * (0.4 * t * (1.0 - t) - t * t);
            // All relief is vertical: the plan view stays the scanned outline and no band can fold over.
            let cup = fold * (1.0 - 0.35 * t);
            let bank = 2.0 * curl * t;
            // Unequal wave counts keep the two margins from mirroring each other.
            let wave_l = 0.08 * (TAU * 1.4 * t + 0.5).sin();
            let wave_r = 0.08 * (TAU * 1.9 * t + 2.6).sin();
            let (l, r) = (half_w * left, half_w * right);
            format!(
                "[{},{},{}]",
                pt(x - l, y + l * (cup + bank + wave_l), z),
                pt(x, y, z),
                pt(x + r, y + r * (cup - bank + wave_r), z)
            )
        })
        .collect();
    format!("patch([{}])", rows.join(","))
}

#[cfg(test)]
mod tests {
    use super::blade;

    const ROWS: [[f64; 3]; 6] = [
        [0.0, 0.0, 0.0],
        [0.08, 0.35, 0.28],
        [0.3, 0.9, 1.0],
        [0.55, 1.0, 0.85],
        [0.97, 0.03, 0.05],
        [1.0, 0.0, 0.0],
    ];

    /// Left, midrib and right point of every row.
    fn grid(src: &str) -> Vec<[[f64; 3]; 3]> {
        let pts: Vec<[f64; 3]> = src
            .split('(')
            .skip(2)
            .map(|s| {
                let mut c = s.split(')').next().unwrap().split(',');
                [(); 3].map(|()| c.next().unwrap().parse().unwrap())
            })
            .collect();
        pts.chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
    }

    #[test]
    fn outline_follows_the_scan_and_closes_to_points() {
        let g = grid(&blade(&ROWS, 0.2, 0.05, 0.3, 0.25, 0.1));
        assert_eq!(g.len(), ROWS.len());
        for ([l, m, r], [t, left, right]) in g.iter().zip(ROWS) {
            assert!((m[0] - l[0] - 0.05 * left).abs() < 2e-6);
            assert!((r[0] - m[0] - 0.05 * right).abs() < 2e-6);
            assert!((m[2] - 0.2 * t).abs() < 2e-6);
        }
        assert_eq!(g[0], [[0.0; 3]; 3]);
        assert_eq!(g[5], [[0.02, -0.05, 0.2]; 3]);
    }

    #[test]
    fn margins_undulate_independently() {
        let mirrored = ROWS.map(|[t, w, _]| [t, w, w]);
        let g = grid(&blade(&mirrored, 0.2, 0.05, 0.0, 0.0, 0.0));
        assert!(g[1..5].iter().any(|[l, _, r]| (l[1] - r[1]).abs() > 1e-3));
    }

    #[test]
    fn evaluated_mesh_has_fixed_topology_and_no_folded_faces() {
        for (fold, droop, curl) in [(0.0, 0.0, 0.0), (0.35, 0.22, 0.08), (0.7, 0.6, -0.3)] {
            let src = format!("leaf = {}", blade(&ROWS, 0.08, 0.02, fold, droop, curl));
            let scene = crate::modeler::script::eval_script(&src).unwrap();
            let mesh = &scene.parts[0].mesh;
            assert_eq!(mesh.tris.len(), 4 * (ROWS.len() - 2));
            for tri in &mesh.tris {
                let [a, b, c] = tri.map(|i| mesh.pos[i as usize]);
                assert!((b - a).cross(c - a).a()[1] > 0.0, "{tri:?}");
            }
        }
    }
}
