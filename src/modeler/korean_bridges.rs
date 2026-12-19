//! Modest bank crossings. The eight metre run is fitted to the stream by Unity.
use super::{Frame, R, V};

const OAK: u32 = 0x654938;
const BARK: u32 = 0x493829;
const WOOD: [u32; 5] = [0x997555, 0x957052, 0x856449, 0xa27f5b, 0x886849];
const GRANITE: [u32; 5] = [0xada691, 0x999489, 0xb5ac97, 0xada292, 0x928f80];

pub(super) fn build(f: &mut Frame, id: u32, variant: u32, seed: u32) -> R<()> {
    let mut state = seed;
    let mut pick = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 16) as usize % 5
    };
    if id == 24 {
        // The native bridge turns this by 180 degrees. Local -Z is uphill.
        let rise = if variant == 0 { 2.65 } else { 3.07 };
        let flights = if variant == 0 { 3 } else { 4 };
        let steps = flights * 6;
        let run = 8. / (steps + flights - 1) as f64;
        let half = 1.03 + 0.065 * pick() as f64;
        let mut z = 4.;
        for i in 0..steps {
            let landing = (i + 1) % 6 == 0 && i + 1 < steps;
            let depth = if landing { 2. * run } else { run };
            let top = rise * (i + 1) as f64 / steps as f64;
            // Offset slab joints; bury the skirts into the sloping ground.
            let joint = (pick() as f64 - 2.) * 0.08 + if i % 2 == 0 { 0.23 } else { -0.23 };
            for (a, b) in [(-half, joint), (joint, half)] {
                let thick = 0.29 + pick() as f64 * 0.025;
                f.block(
                    V((a + b) / 2., top - thick / 2., z - depth / 2.),
                    [b - a - 0.009, thick, depth - 0.005],
                    GRANITE[pick()],
                )?;
            }
            for side in [-1., 1.] {
                let w = 0.20 + pick() as f64 * 0.018;
                f.block(
                    V(side * (half + w / 2.), top - 0.18, z - depth / 2.),
                    [w, 0.49, depth - 0.009],
                    GRANITE[pick()],
                )?;
            }
            z -= depth;
        }
        debug_assert!((z + 4.).abs() < 1e-8);
        return Ok(());
    }

    let rail = id == 23;
    let half = if rail { 1.04 } else { 0.76 } + 0.034 * pick() as f64;
    let bearing = half - 0.19;
    let bays = 3 + variant;
    let post_z = |i: u32| -3.75 + i as f64 * 7.5 / bays as f64;
    for x in [-bearing, 0., bearing] {
        f.block(V(x, -0.20, 0.), [0.17, 0.18, 8.], OAK)?;
    }
    for i in 0..=bays {
        let z = post_z(i);
        f.block(V(0., -0.38, z), [2. * half + 0.09, 0.18, 0.21], BARK)?;
        for s in [-1., 1.] {
            let x = s * bearing;
            if i == 0 || i == bays {
                f.block(V(x, -0.71, z), [0.50, 0.48, 0.49], GRANITE[pick()])?;
            } else {
                f.rod(V(x + s * 0.125, -1.65, z), V(x, -0.47, z), 0.099, BARK)?;
                f.rod(
                    V(x + s * 0.073, -1.16, z),
                    V(x * 0.33, -0.47, z),
                    0.057,
                    OAK,
                )?;
                for k in 0..3 {
                    let y = -0.51 - 0.029 * k as f64;
                    f.rod(V(x, y, z), V(x, y + 0.026, z), 0.116, 0xaa865c)?;
                }
            }
        }
    }
    let boards = 30 + variant * 5 + pick() as u32;
    let pitch = 8. / boards as f64;
    for i in 0..boards {
        let z = -4. + pitch * (i as f64 + 0.5);
        let width = 2. * half + 0.012 * pick() as f64;
        f.block(V(0., -0.055, z), [width, 0.11, pitch - 0.008], WOOD[pick()])?;
        for s in [-1., 1.] {
            f.block(V(s * bearing, 0.002, z), [0.036, 0.004, 0.033], BARK)?;
        }
    }
    let h = 0.62 + 0.03 * pick() as f64;
    for s in [-1., 1.] {
        let x = s * (half - 0.065);
        if !rail {
            // Narrow stream crossing, low edge battens leave both approaches open.
            f.rod(V(x, 0.046, -4.), V(x, 0.046, 4.), 0.046, OAK)?;
            continue;
        }
        for i in 0..=bays {
            let z = post_z(i);
            f.block(V(x, h / 2., z), [0.103, h, 0.103], BARK)?;
            if variant == 1 && i < bays {
                let d = post_z(i + 1) - z;
                f.block(V(x, 0.41, z + d / 2.), [0.072, 0.06, d - 0.103], OAK)?;
                for k in 1..4 {
                    f.block(V(x, 0.19, z + k as f64 * d / 4.), [0.048, 0.38, 0.048], OAK)?;
                }
            }
        }
        f.block(V(x, h + 0.045, 0.), [0.112, 0.09, 7.93], OAK)?;
    }
    Ok(())
}
