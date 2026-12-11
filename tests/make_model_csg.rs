mod common;

use common::json::{Val, parse_json};
use common::{TempDir, run_cli};
use std::fs;
use std::path::Path;

/// Engraved and slotted parts of the make-model benchmark: differences whose operands are
/// `union_all` compounds of overlapping primitives with coplanar faces, plus two plain boxes.
const CSG_MM: &str = r#"
_ric = box(0.062, 0.11, 0.018, bevel=0.003) | move(0, 0.465, 0)
_hooks = cone(0.009, 0.002, 0.045, segs=8, axis="x") | move(0.052, 0.505, 0) | mirror_x()
_slot_a = box(0.011, 0.075, 0.009) | move(0, 0.462, 0.0115)
_slot_b = box(0.011, 0.075, 0.009) | move(0, 0.462, -0.0115)
_cross_a = box(0.044, 0.009, 0.009) | move(0, 0.478, 0.0115)
_cross_b = box(0.044, 0.009, 0.009) | move(0, 0.478, -0.0115)
ricasso = (_ric + _hooks) - union_all([_slot_a, _slot_b, _cross_a, _cross_b])
_bar = box(0.34, 0.032, 0.036, bevel=0.006) | move(0, 0.39, 0)
_block = box(0.075, 0.05, 0.042, bevel=0.006) | move(0, 0.39, 0)
_ends = sphere(0.022, scale=(1, 1.2, 1), segs=14, rings=10) | move(0.18, 0.395, 0) | mirror_x()
_g_front = box(0.27, 0.008, 0.01) | move(0, 0.39, 0.0215)
_g_back = box(0.27, 0.008, 0.01) | move(0, 0.39, -0.0215)
_notch = box(0.007, 0.07, 0.06) | move(0.03, 0.39, 0) | mirror_x()
_dia = diamond2d(0.03, 0.03) | extrude(0.012) | move(0, 0.39, 0.024)
_dia_b = _dia | mirror_z(keep=False)
guard = union_all([_bar, _block, _ends]) - union_all([_g_front, _g_back, _notch, _dia, _dia_b])
pommel = (cyl(0.036, 0.05, r_top=0.03, segs=8, axis="y") | move(0, 0.04, 0)) - (ring(0.04, 0.031, 0.004, segs=16) | move(0, 0.04, 0))
_prof = [(0.06, 1.50), (0.19, 1.44), (0.215, 1.30), (0.20, 1.05), (0.215, 0.92), (0.26, 0.60), (0.29, 0.36)]
coat = (revolve(_prof, segs=48) | scale(1.0, 1.0, 0.72)) - (box(0.05, 0.62, 0.5) | move(0, 0.62, 0.25))
groove = (box(0.06, 0.05, 0.06) | move(0, 0.04, 0)) - (box(0.08, 0.004, 0.02) | move(0, 0.04, 0.025))
slab = box(0.06, 0.05, 0.06) - (box(0.08, 0.02, 0.08) | move(0, 0.025, 0))
"#;

fn eval(dir: &Path, glb: &str) -> Val {
    let out = run_cli(
        &["make-model", "eval", "csg.mm", "-o", glb],
        None,
        Some(dir),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "make-model eval failed:\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    parse_json(&stdout)
}

fn bbox(res: &Val, part: &str) -> [[f64; 3]; 2] {
    let b = res.get("parts").get(part).get("bbox");
    ["min", "max"].map(|k| {
        let v = b.get(k).as_arr();
        [v[0].as_f64(), v[1].as_f64(), v[2].as_f64()]
    })
}

#[test]
fn csg_differences_are_watertight_and_keep_their_cuts() {
    let tmp = TempDir::new("mm_csg");
    fs::write(tmp.path().join("csg.mm"), CSG_MM).unwrap();
    let res = eval(tmp.path(), "csg.glb");

    // Alerts name only the offending parts; no part may have open or non-manifold edges.
    for key in ["open_edge_parts", "non_manifold_parts"] {
        let hit = res.get("alerts").get(key);
        assert_eq!(hit, &Val::Null, "{key}: {hit:?}");
    }

    // The slab cutter takes the top 2 cm off a 5 cm box; the groove stays inside its box,
    // which therefore keeps its bounds but gains the groove's faces.
    let close = |got: [[f64; 3]; 2], want: [[f64; 3]; 2]| {
        let diff = (0..2).flat_map(|i| (0..3).map(move |k| (got[i][k] - want[i][k]).abs()));
        assert!(
            diff.fold(0.0, f64::max) < 1e-4,
            "bbox {got:?}, want {want:?}"
        );
    };
    close(
        bbox(&res, "slab"),
        [[-0.03, -0.025, -0.03], [0.03, 0.015, 0.03]],
    );
    close(
        bbox(&res, "groove"),
        [[-0.03, 0.015, -0.03], [0.03, 0.065, 0.03]],
    );
    assert!(
        res.get("parts").get("groove").get("tris").as_f64() > 12.0,
        "groove was not cut"
    );
}

#[test]
fn csg_output_is_byte_identical_across_runs() {
    let tmp = TempDir::new("mm_csg_det");
    fs::write(tmp.path().join("csg.mm"), CSG_MM).unwrap();
    eval(tmp.path(), "a.glb");
    eval(tmp.path(), "b.glb");
    let (a, b) = (
        fs::read(tmp.path().join("a.glb")).unwrap(),
        fs::read(tmp.path().join("b.glb")).unwrap(),
    );
    assert!(
        a == b,
        "two evaluations of the same script wrote different GLBs"
    );
}
