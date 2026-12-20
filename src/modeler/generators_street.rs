//! Residential street centred at the origin, looking along Z. Metres, Y up.
use super::{J, R, V, car, fail, houses, trees};
use std::fmt::Write;

// One row encodes the two facing lots. D keeps both possible door wings
// open. The pole line always uses the same end of each west lot, so cable
// spans are uniform. One cell per house is then rewritten into a style.
#[allow(clippy::chunks_exact_to_as_chunks)]
fn frontage(count: usize, seed: u32) -> R<Vec<u8>> {
    const PLAN: &str = r#"<sequence values="BHDPTXWSM" symmetry="()">
      <all steps="1">
        <rule in="BBBBBBBBBB" out="TDHDPTDHDX"/>
        <rule in="BBBBBBBBBB" out="TDHDPXDHDT"/>
        <rule in="BBBBBBBBBB" out="XDHDPXDHDT"/>
      </all>
      <all steps="1">
        <rule in="H" out="W"/>
        <rule in="H" out="S"/>
        <rule in="H" out="M"/>
      </all>
      <all steps="5">
        <rule in="W/W" out="*/M"/>
        <rule in="M/M" out="*/S"/>
        <rule in="S/S" out="*/W"/>
      </all>
    </sequence>"#;
    let assets = crate::mjcore::Assets::new(std::path::Path::new("."));
    let mut program = crate::mjcore::Program::load(PLAN, [10, count, 1], &assets)?;
    // Each repair pass settles one more row, so six lots need at most five.
    // Mix before the signed RNG takes abs, which otherwise aliases ±seed.
    let mixed = (seed ^ (seed >> 16)).wrapping_mul(0x7feb352d);
    let grid = &program.run(mixed as i32, 8, false)?.grid;
    let mut slots: Vec<u8> = grid
        .state
        .iter()
        .map(|&i| grid.chars[i as usize] as u8)
        .collect();
    // Keep the opposite facade distinct without undoing same-side repairs.
    let mut prev = 0;
    for row in slots.chunks_exact_mut(10) {
        if row[7] == row[2] || row[7] == prev {
            row[7] = *b"WSM".iter().find(|&&v| v != row[2] && v != prev).unwrap();
        }
        prev = row[7];
    }
    Ok(slots)
}

pub(super) fn generate(
    item: &J,
    seed: u32,
    index: usize,
    mut append: impl FnMut(String, String, V, f64, u32) -> R<()>,
) -> R<()> {
    let count = item["houses_per_side"].opt_u(3)?;
    if !(1..=6).contains(&count) {
        return fail("street.houses_per_side must be 1..6");
    }
    let parked = item["car"] == J::Null || item["car"].flag()?;
    let plan = if item["layout"] == J::Null {
        None
    } else if item["layout"].s()? == "rules" {
        Some(frontage(count, seed)?)
    } else {
        return fail("street.layout must be rules");
    };
    // 7.3 m max facade plus eaves. Keep shrubs and poles outside the 6 m roadway.
    let pitch = 10.;
    let length = count as f64 * pitch;
    let mut script = format!(
        r##"road = box(6,0.12,{length},segs=1) | move(0,-0.06,0) | mat("asphalt",color="#393c40",role="concrete",roughness=0.52)
walk = merge([box(10,0.16,{length},segs=1) | move(-8,0,0), box(10,0.16,{length},segs=1) | move(8,0,0)]) | mat("paving",color="#a19b93",role="concrete",roughness=0.82)
curbs = merge([box(0.17,0.11,{length}) | move(-3.075,0.05,0),box(0.17,0.11,{length}) | move(3.075,0.05,0)]) | mat("curb",color="#b4b1aa",role="concrete",roughness=0.84)
lines = merge([box(0.08,0.003,{length}) | move(-2.58,0.0015,0),box(0.08,0.003,{length}) | move(2.58,0.0015,0)]) | mat("marking",color="#d8d4bc",roughness=0.75)
"##
    );
    for row in 0..count {
        let z = (row as f64 + 0.5) * pitch - length * 0.5;
        for side in 0..2 {
            let k = 2 * row + side;
            let s = seed.wrapping_add((k as u32).wrapping_mul(2654435761));
            let sign = if side == 0 { -1. } else { 1. };
            let lot = plan.as_ref().map(|p| &p[k * 5..k * 5 + 5]);
            let style = match lot.map(|p| p[2]) {
                Some(b'W') => "timber",
                Some(b'S') => "stucco",
                Some(b'M') => "modern",
                Some(_) => return fail("incomplete street frontage"),
                None => ["timber", "stucco", "modern"][(seed as usize % 3 + k) % 3],
            };
            append(
                houses::generate(s, style),
                format!("_{index}_h{k}"),
                V(sign * 8.8, 0.08, z),
                -sign * 90.,
                s,
            )?;
            // Earth sits above the uninterrupted paving, with a visible rim on all sides.
            let x = sign * 4.1;
            let shrub_z = match lot {
                Some(p) if p[0] == b'T' => z - 4.15,
                Some(p) if p[4] == b'T' => z + 4.15,
                Some(_) => continue,
                None => z + sign * 3.45,
            };
            writeln!(script,r##"bed{k} = box(0.76,0.16,1.20) | move({x},0.16,{shrub_z}) | mat("bed",color="#797570",role="concrete",roughness=0.86)
soil{k} = box(0.63,0.02,1.07) | move({x},0.24,{shrub_z}) | mat("soil",color="#46382a",roughness=0.98)"##).unwrap();
            append(
                trees::generate(s, "shrub"),
                format!("_{index}_t{k}"),
                V(x, 0.25, shrub_z),
                0.,
                s,
            )?;
        }
        // Keep the frontage clear and leave the support inside the lot.
        let z = z + 4.25;
        writeln!(script,r##"pole{row} = merge([cyl(0.11,6.4,segs=8,axis="y") | move(-3.36,3.28,{z}),box(1.35,0.08,0.07) | move(-2.70,4.78,{z}),box(0.54,0.09,0.31) | move(-2.20,4.70,{z}),box(0.79,0.08,0.09) | move(-3.36,6.27,{z})]) | mat("pole",color="#555762",role="metal",roughness=0.54)
light{row} = box(0.48,0.08,0.25) | move(-2.20,4.62,{z}) | mat("streetlight",color="#ffe0a3",roughness=0.25)"##).unwrap();
        if row > 0 {
            // A span terminates at each crossarm. Keep its ends seated in the support.
            let start = z - pitch;
            let mid = z - pitch * 0.5;
            writeln!(script,r##"wires{row} = merge([tube([(-3.66,6.31,{start}),(-3.66,6.07,{mid}),(-3.66,6.31,{z})],r=0.013,segs=6,smooth=4),tube([(-3.06,6.31,{start}),(-3.06,6.07,{mid}),(-3.06,6.31,{z})],r=0.013,segs=6,smooth=4)]) | mat("cable",color="#211f22")"##).unwrap();
        }
    }
    if parked {
        append(
            car::generate(seed, "hatch"),
            format!("_{index}_c"),
            V(1.46, 0., 0.),
            0.,
            seed,
        )?;
    }
    append(script, format!("_{index}"), V::default(), 0., seed)
}

#[test]
fn car_clears_marking_and_cables_sag_between_poles() {
    let job =
        crate::json::parse(br#"{"generators":[{"kind":"street","seed":42,"houses_per_side":2}]}"#)
            .unwrap();
    let scene = super::generate(&job).unwrap();
    let mut tires = false;
    for p in &scene.parts {
        if p.name.ends_with("_0_c") {
            let b = p.mesh.aabb().unwrap();
            assert!(b.max.0 < 2.54 && b.min.0 > 0.);
            if p.mat.contains("tire") {
                assert!(b.min.1.abs() < 0.001);
                tires = true;
            }
        }
    }
    assert!(tires);
    let span = scene
        .parts
        .iter()
        .find(|p| p.name == "wires1_0")
        .unwrap()
        .mesh
        .aabb()
        .unwrap();
    assert!(span.min.1 < 6.1 && span.max.1 > 6.3);
    assert!((span.min.2 + 0.75).abs() < 0.02 && (span.max.2 - 9.25).abs() < 0.02);
}

#[test]
#[allow(clippy::chunks_exact_to_as_chunks)]
fn rule_layout_preserves_door_and_utility_slots() {
    let first = frontage(6, 42).unwrap();
    assert_eq!(first, frontage(6, 42).unwrap());
    assert_ne!(first, frontage(6, 43).unwrap());
    assert_ne!(frontage(6, 1).unwrap(), frontage(6, u32::MAX).unwrap());
    for seed in 0..100 {
        let lots = frontage(6, seed).unwrap();
        for row in lots.windows(20).step_by(10) {
            assert_ne!(row[2], row[12]);
            assert_ne!(row[7], row[17]);
        }
    }
    for n in 1..=6 {
        let p = frontage(n, u32::MAX).unwrap();
        assert_eq!(p.len(), 10 * n);
        assert!(p.chunks_exact(10).all(|row| row[2] != row[7]));
        for (i, lot) in p.chunks_exact(5).enumerate() {
            assert_eq!((lot[1], lot[3]), (b'D', b'D'));
            assert!(matches!(lot[2], b'W' | b'S' | b'M'));
            assert_eq!(lot[4] == b'P', i % 2 == 0);
            assert!(lot.iter().filter(|&&v| v == b'T').count() <= 1);
        }
    }
    let job = crate::json::parse(
        br#"{"generators":[{"kind":"street","layout":"rules","houses_per_side":1}]}"#,
    )
    .unwrap();
    let scene = super::generate(&job).unwrap();
    let mut beds = 0;
    for p in scene
        .parts
        .iter()
        .filter(|p| p.name.starts_with("bed") && p.mat.starts_with("bed"))
    {
        let b = p.mesh.aabb().unwrap();
        beds += 1;
        assert!(b.min.2 > 3.4 || b.max.2 < -3.4);
        assert!(b.min.2 > -5. && b.max.2 < 5.);
    }
    assert!(beds > 0);
}
