use super::script::{ScriptScene, eval_script};
use crate::{
    J, R, fail,
    kinematics::{axis, vec3},
    math::V,
};
mod car;
mod houses;
mod profiles;
mod scan_leaf;
mod trees;

fn rock(seed: u32, style: &str) -> String {
    let h = seed.wrapping_mul(0x9e3779b9);
    let base = 92 + (h >> 26);
    let warm = (h >> 18) & 15;
    let color = format!(
        "#{:02x}{:02x}{:02x}",
        base + warm,
        base + 4,
        base + 12 - warm
    );
    format!(
        r#"stone_body = rock({seed}, "{style}") | mat("boulder",color="{color}",role="rock",roughness=0.87)"#
    )
}

pub(super) fn generate(job: &J) -> R<ScriptScene> {
    if [
        "parts",
        "script",
        "script_file",
        "kits",
        "ref_depth",
        "ref_normal",
    ]
    .iter()
    .any(|k| job[*k] != J::Null)
    {
        return fail(
            "make-model: generators cannot be combined with parts, kits, scripts or reference maps",
        );
    }
    let items = job["generators"].list()?;
    if !(1..=128).contains(&items.len()) {
        return fail("generators: supply 1..128 instances");
    }
    let mut scene = ScriptScene {
        parts: vec![],
        materials: Default::default(),
        pivot: None,
        landmarks: Default::default(),
    };
    let mut triangles = 0;
    for (i, item) in items.iter().enumerate() {
        for key in item.obj()?.keys() {
            if !matches!(
                key.as_str(),
                "kind" | "style" | "seed" | "at" | "yaw_deg" | "scale"
            ) {
                return fail(&format!("generators[{i}]: unknown field {key}"));
            }
        }
        let kind = item["kind"].s()?;
        let (styles, build): (&[&str], fn(u32, &str) -> String) = match kind {
            "tree" => (&["broadleaf", "pine", "shrub"], trees::generate),
            "car" => (&["sedan", "hatch", "wagon"], car::generate),
            "house" => (&["timber", "stucco", "modern"], houses::generate),
            "rock" => (super::rock::STYLES, rock),
            _ => return fail("generators.kind: expected tree, car, house or rock"),
        };
        let seed = if item["seed"] == J::Null {
            i as u32
        } else {
            u32::try_from(item["seed"].u()?).map_err(|_| "generator seed exceeds u32")?
        };
        let style = if item["style"] == J::Null {
            styles[seed as usize % styles.len()]
        } else {
            item["style"].s()?
        };
        if !styles.contains(&style) {
            return fail(&format!(
                "generators[{i}].style: {kind} supports {}",
                styles.join(", ")
            ));
        }
        let at = vec3(&item["at"])?;
        let scale = if item["scale"] == J::Null {
            1.
        } else {
            item["scale"].f()?
        };
        let yaw = if item["yaw_deg"] == J::Null {
            0.
        } else {
            item["yaw_deg"].f()?
        };
        if scale <= 0. || !scale.is_finite() || !yaw.is_finite() {
            return fail("generators: expected finite yaw_deg and positive finite scale");
        }
        let q = axis(V(0., 1., 0.), yaw);
        let local = eval_script(&build(seed, style))
            .map_err(|e| format!("generators[{i}] {kind}/{style}: {e}"))?;
        let suffix = format!("_{i}");
        for (name, mut m) in local.materials {
            m.name.push_str(&suffix);
            scene.materials.insert(name + &suffix, m);
        }
        for mut p in local.parts {
            triangles += p.mesh.tris.len();
            if triangles > 3_000_000 {
                return fail("generators: split large sets into separate models");
            }
            p.mat.push_str(&suffix);
            p.name.push_str(&suffix);
            super::surfaces::place(&mut p.mesh, &scene.materials[&p.mat], scale, seed);
            for v in &mut p.mesh.pos {
                *v = q.rot(*v) * scale + at;
            }
            for n in &mut p.mesh.nrm {
                *n = q.rot(*n);
            }
            scene.parts.push(p);
        }
    }
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;
    #[test]
    fn seeded_meshes_repeat_and_vary() {
        for (kind, style) in [("car", "hatch"), ("house", "timber"), ("tree", "shrub")] {
            let sample = |seed: u32| {
                let input = format!(
                    r#"{{"generators":[{{"kind":"{kind}","style":"{style}","seed":{seed}}}]}}"#
                );
                let scene = generate(&parse(input.as_bytes()).unwrap()).unwrap();
                assert!(!scene.parts.is_empty());
                assert!(
                    scene
                        .parts
                        .iter()
                        .all(|p| scene.materials.contains_key(&p.mat))
                );
                scene
                    .parts
                    .into_iter()
                    .flat_map(|p| p.mesh.pos)
                    .map(V::a)
                    .collect::<Vec<_>>()
            };
            let a = sample(12);
            assert!(a == sample(12));
            assert!(a != sample(13));
        }
    }
    #[test]
    fn tree_bark_texture_stays_on_the_sculpted_relief() {
        // The script UVs the relief was sculpted under, in meters; one bark tile spans 1 m x 2 m.
        let local = eval_script(&trees::generate(1, "shrub")).unwrap();
        let bark = local
            .parts
            .iter()
            .position(|p| p.mat == "bark_shrub")
            .unwrap();
        let want: Vec<[f32; 2]> = local.parts[bark]
            .mesh
            .uv
            .iter()
            .map(|uv| [uv[0], uv[1] / 2.])
            .collect();
        assert!(!want.is_empty());
        for scale in [1., 2.5] {
            let input = format!(
                r#"{{"generators":[{{"kind":"tree","style":"shrub","seed":1,"scale":{scale}}}]}}"#
            );
            let scene = generate(&parse(input.as_bytes()).unwrap()).unwrap();
            assert!(
                scene.parts[bark].mesh.uv == want,
                "bark texture slid off the relief at scale {scale}"
            );
        }
    }
    #[test]
    fn rejects_invalid_generator_requests() {
        for src in [
            r#"{"generators":[]}"#,
            r#"{"generators":[{"kind":"car","style":"pine"}]}"#,
            r#"{"generators":[{"kind":"car","scale":0}]}"#,
            r#"{"generators":[{"kind":"tree","seed":-2}]}"#,
            r#"{"parts":{},"generators":[{"kind":"house"}]}"#,
        ] {
            assert!(generate(&parse(src.as_bytes()).unwrap()).is_err());
        }
    }
}
