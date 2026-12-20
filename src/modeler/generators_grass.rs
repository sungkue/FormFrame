use super::super::grain_uv::hash01;
use crate::math::V;
use std::{f64::consts::TAU, fmt::Write};

/// A single rooted tuft in metres. Each tiller fans its blades from one crown.
pub(super) fn generate(seed: u32, style: &str) -> String {
    let wild = style == "wild";
    let height = if wild { 0.52 } else { 0.27 };
    let mut patches: [Vec<String>; 5] = Default::default();
    let wind = TAU * hash01(0, 90, seed);
    let lean = V(wind.cos(), 0., wind.sin()) * (0.04 + 0.14 * hash01(0, 91, seed));
    for shoot in 0..9 {
        let azimuth = wind + shoot as f64 * 2.399963;
        let radius = (shoot as f64 / 8.).sqrt() * if wild { 0.105 } else { 0.083 };
        let base = V(azimuth.cos() * radius, -0.012, azimuth.sin() * radius);
        let flowering = wild && hash01(shoot, 92, seed) < 0.26;
        for blade in 0..(7 + usize::from(flowering)) {
            let r = |k| hash01(shoot * 8 + blade, k, seed);
            let stalk = blade == 7;
            let age = blade as f64 / 6.;
            let a = azimuth + blade as f64 * 2.4 + r(0) * 0.92;
            let length = height
                * if stalk {
                    1.15 + 0.18 * r(1)
                } else {
                    0.6 + 0.48 * r(1)
                };
            let bend = if stalk {
                0.08 + 0.28 * r(2)
            } else {
                0.24 + age * 1.55 + r(2) * 0.53
            };
            let width = if stalk {
                0.0016
            } else {
                (0.0024 + 0.003 * r(3)) * if wild { 1.25 } else { 1. }
            };
            let twist = 2.2 * r(4) - 1.1;
            let mut center = base;
            let mut rows = Vec::new();
            let steps = if stalk { 24 } else { 8 };
            for i in 0..=steps {
                let t = i as f64 / steps as f64;
                let heading = a + (r(5) - 0.5) * t;
                let theta = 0.06 + bend * (0.17 + t * t * 0.93);
                let tangent = (V(
                    theta.sin() * heading.cos(),
                    theta.cos(),
                    theta.sin() * heading.sin(),
                ) + lean * t)
                    .unit();
                if i > 0 {
                    center = center + tangent * (length / steps as f64);
                }
                let cross = V(-heading.sin(), 0., heading.cos());
                let front = tangent.cross(cross).unit();
                let roll = twist * t + 0.5 * (r(6) - 0.5);
                let side = (cross * roll.cos() + front * roll.sin()).unit();
                let fold = tangent.cross(side) * (0.36 - t * 0.22);
                let w = width
                    * if i == steps {
                        0.
                    } else if stalk {
                        if i < 17 {
                            0.72
                        } else if i % 2 == 0 {
                            1.6
                        } else {
                            3.6
                        }
                    } else {
                        (1. - t.powi(3)) * (0.70 + 0.35 * (t * 4.).min(1.))
                    };
                let point = |v: V| format!("({:.6},{:.6},{:.6})", v.0, v.1, v.2);
                rows.push(format!(
                    "[{},{},{}]",
                    point(center + (fold - side) * w),
                    point(center),
                    point(center + (fold + side) * w)
                ));
            }
            let tone = if stalk {
                4
            } else if age > 0.7 && r(8) < 0.35 {
                3
            } else {
                (r(9) * 2.99) as usize
            };
            patches[tone].push(format!("patch([{}])", rows.join(",")));
        }
    }
    let mut src = String::new();
    for (i, (pieces, color)) in patches
        .iter()
        .zip(["#7c933d", "#617e33", "#9cac4c", "#af9f54", "#c8ac64"])
        .enumerate()
    {
        if !pieces.is_empty() {
            writeln!(src,r#"grass_{i} = merge([{}]) | mat("grass_leaf_{i}",color="{color}",metallic=0,roughness=0.69,double_sided=True,role="foliage")"#,pieces.join(",")).unwrap();
        }
    }
    src
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rooted_blades_have_seeded_arcs_and_tapered_tips() {
        for (style, limit) in [("meadow", 0.32), ("wild", 0.72)] {
            let src = generate(42, style);
            assert_eq!(src, generate(42, style));
            assert_ne!(src, generate(43, style));
            let scene = super::super::eval_script(&src).unwrap();
            let tris: usize = scene.parts.iter().map(|p| p.mesh.tris.len()).sum();
            assert!((1800..2800).contains(&tris));
            let ys = scene
                .parts
                .iter()
                .flat_map(|p| p.mesh.pos.iter().map(|v| v.1));
            assert!(ys.clone().any(|y| y < 0.));
            let height = ys.fold(0., f64::max);
            assert!(height > limit * 0.5 && height < limit);
        }
    }
}
