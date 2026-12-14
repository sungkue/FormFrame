//! Precision controls only. Keep authored solver settings, clocks and physical inputs.
use crate::json::{J, num, obj};

pub(super) fn tune(j: &J, quality: &mut J, speed: &mut J) {
    let p = &j["direct"]["physics"];
    if matches!(p, J::Obj(_) | J::Bool(true)) && p["substeps"] == J::Null {
        // Discrete collisions and liquids must not step more coarsely than the default.
        let free = p["contacts"] == J::Bool(false)
            && p["floor"] == J::Bool(false)
            && p["liquid_radius_m"] == J::Null;
        for (out, steps) in [(&mut *quality, 8), (&mut *speed, if free { 2 } else { 4 })] {
            let mut direct = j["direct"].clone();
            if *p == J::Bool(true) {
                direct["physics"] = obj([]);
            }
            direct["physics"]["substeps"] = num(steps);
            out["direct"] = direct;
        }
    }

    let fluid = &j["vfx_fluid_2d"];
    if let J::Arr(layers) = fluid
        && layers
            .iter()
            .any(|layer| matches!(layer, J::Obj(_)) && layer["jacobi"] == J::Null)
    {
        for (out, iterations) in [(&mut *quality, 20), (&mut *speed, 8)] {
            let mut copy = layers.clone();
            for layer in &mut copy {
                if matches!(layer, J::Obj(_)) && layer["jacobi"] == J::Null {
                    layer["jacobi"] = num(iterations);
                }
            }
            out["vfx_fluid_2d"] = J::Arr(copy);
        }
    }

    // Ray samples change the fire's appearance without resizing the simulation grid.
    let fire = &j["vfx_combustion"];
    if matches!(fire, J::Obj(_))
        && fire["steps"] == J::Null
        && let Ok(n @ 32..=128) = fire["resolution"].opt_u(64)
    {
        for (out, steps) in [(quality, 3 * n), (speed, n)] {
            out["vfx_combustion"] = fire.clone();
            out["vfx_combustion"]["steps"] = num(steps);
        }
    }
}

#[test]
fn precision_preserves_authored_inputs() {
    let j = crate::parse(br#"{"direct":{"physics":{"gravity":false}},"vfx_fluid_2d":[{"gas_n":64},{"jacobi":22}],"vfx_combustion":{"pos":[0,0,0],"resolution":128}}"#).unwrap();
    let (mut q, mut s) = (obj([]), obj([]));
    tune(&j, &mut q, &mut s);
    assert_eq!(q["direct"]["physics"]["substeps"], num(8));
    assert_eq!(s["direct"]["physics"]["substeps"], num(4));
    assert_eq!(s["direct"]["physics"]["gravity"], J::Bool(false));
    let layers = s["vfx_fluid_2d"].items().unwrap();
    assert_eq!(layers[0]["jacobi"], num(8));
    assert_eq!(layers[0]["gas_n"], num(64));
    assert_eq!(layers[1]["jacobi"], num(22));
    assert_eq!(q["vfx_combustion"]["steps"], num(384));
    assert_eq!(s["vfx_combustion"]["resolution"], num(128));
}
