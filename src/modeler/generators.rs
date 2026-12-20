use super::script::{ScriptScene, eval_script};
use crate::{
    J, R, fail,
    kinematics::{axis, vec3},
    math::V,
};
#[path = "generators_car.rs"]
mod car;
#[path = "generators_grass.rs"]
mod grass;
#[path = "generators_houses.rs"]
mod houses;
#[path = "generators_profiles.rs"]
mod profiles;
#[path = "generators_scan_leaf.rs"]
mod scan_leaf;
#[path = "generators_street.rs"]
mod street;
#[path = "generators_trees.rs"]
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
        let kind = item["kind"].s()?;
        for key in item.obj()?.keys() {
            if !matches!(
                key.as_str(),
                "kind" | "style" | "seed" | "at" | "yaw_deg" | "scale"
            ) && !(kind == "tree" && matches!(key.as_str(), "trunk_bend" | "branch_bend"))
                && !(kind == "korean_house" && key == "variant")
                && !(kind == "street"
                    && matches!(key.as_str(), "houses_per_side" | "car" | "layout"))
            {
                return fail(&format!("generators[{i}]: unknown field {key}"));
            }
        }
        let seed = if item["seed"] == J::Null {
            i as u32
        } else {
            u32::try_from(item["seed"].u()?).map_err(|_| "generator seed exceeds u32")?
        };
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
        let mut append =
            |source: R<ScriptScene>, suffix: String, offset: V, angle: f64, seed: u32| -> R<()> {
                let local = source.map_err(|e| format!("generators[{i}] {kind}: {e}"))?;
                let pos = if kind == "street" {
                    q.rot(offset) * scale + at
                } else {
                    at
                };
                let rot = if angle == 0. {
                    q
                } else {
                    axis(V(0., 1., 0.), yaw + angle)
                };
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
                        *v = rot.rot(*v) * scale + pos;
                    }
                    for n in &mut p.mesh.nrm {
                        *n = rot.rot(*n);
                    }
                    scene.parts.push(p);
                }
                Ok(())
            };
        if kind == "street" {
            if item["style"] != J::Null && item["style"].s()? != "residential" {
                return fail("street style must be residential");
            }
            street::generate(item, seed, i, |s, n, p, a, k| {
                append(eval_script(&s), n, p, a, k)
            })?;
            continue;
        }
        if kind == "korean_house" {
            let local = super::korean::from_job(item, seed);
            append(local, format!("_{i}"), V::default(), 0., seed)?;
            continue;
        }
        #[allow(clippy::type_complexity)]
        let (styles, build): (&[&str], fn(u32, &str) -> String) = match kind {
            "tree" => (&["broadleaf", "pine", "shrub"], trees::generate),
            "grass" => (&["meadow", "wild"], grass::generate),
            "car" => (&["sedan", "hatch", "wagon"], car::generate),
            "house" => (&["timber", "stucco", "modern"], houses::generate),
            "rock" => (super::rock::STYLES, rock),
            _ => {
                return fail(
                    "generators.kind: expected tree, grass, car, house, korean_house, rock or street",
                );
            }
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
        let script = if kind == "tree"
            && (item["trunk_bend"] != J::Null || item["branch_bend"] != J::Null)
        {
            if style == "shrub" {
                return fail("tree bend controls require pine or broadleaf");
            }
            let bend = |key: &str| -> R<Option<f64>> {
                if item[key] == J::Null {
                    return Ok(None);
                }
                let v = item[key].f()?;
                if !(0.0..=1.0).contains(&v) {
                    return fail(&format!("generators[{i}].{key} must be 0..1"));
                }
                Ok(Some(v))
            };
            trees::shaped(seed, style, bend("trunk_bend")?, bend("branch_bend")?)
        } else {
            build(seed, style)
        };
        append(
            eval_script(&script),
            format!("_{i}"),
            V::default(),
            0.,
            seed,
        )?;
    }
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;
    #[test]
    fn seeded_meshes_repeat_and_vary() {
        for (kind, style) in [
            ("car", "hatch"),
            ("house", "timber"),
            ("tree", "shrub"),
            ("grass", "meadow"),
            ("grass", "wild"),
        ] {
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
    fn street_places_assets_in_local_coordinates() {
        let job = parse(br#"{"generators":[{"kind":"street","seed":4294967295,"houses_per_side":2,"at":[4,2,6],"yaw_deg":90,"scale":0.5,"car":false}]}"#).unwrap();
        let scene = generate(&job).unwrap();
        let bounds = scene
            .parts
            .iter()
            .find(|p| p.name == "road_0")
            .unwrap()
            .mesh
            .aabb()
            .unwrap();
        assert!((bounds.min.0 + 1.).abs() < 1e-6 && (bounds.max.0 - 9.).abs() < 1e-6);
        assert!((bounds.max.1 - 2.).abs() < 1e-6);
        for k in 0..4 {
            let mut found = false;
            for p in scene
                .parts
                .iter()
                .filter(|p| p.name.ends_with(&format!("_0_h{k}")))
            {
                found = true;
                // The transformed carriageway occupies z=4.5..7.5.
                assert!(p.mesh.pos.iter().all(|v| (v.2 - 6.).abs() > 1.5));
            }
            assert!(found);
        }
        assert!(!scene.parts.iter().any(|p| p.name.ends_with("_0_c")));
        assert!(scene.materials.contains_key("streetlight_0"));
        assert!(
            scene
                .parts
                .iter()
                .all(|p| scene.materials.contains_key(&p.mat))
        );
    }
    #[test]
    fn rejects_invalid_generator_requests() {
        for src in [
            r#"{"generators":[]}"#,
            r#"{"generators":[{"kind":"street","houses_per_side":0}]}"#,
            r#"{"generators":[{"kind":"street","houses_per_side":7}]}"#,
            r#"{"generators":[{"kind":"house","car":true}]}"#,
            r#"{"generators":[{"kind":"street","style":"timber"}]}"#,
            r#"{"generators":[{"kind":"car","style":"pine"}]}"#,
            r#"{"generators":[{"kind":"car","scale":0}]}"#,
            r#"{"generators":[{"kind":"tree","seed":-2}]}"#,
            r#"{"parts":{},"generators":[{"kind":"house"}]}"#,
        ] {
            assert!(generate(&parse(src.as_bytes()).unwrap()).is_err());
        }
    }
}
