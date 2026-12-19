/// Unit vector towards the sun, as in `columns.comp`.
const SUN: [f64; 3] = [-0.547, 0.695, -0.466];
/// Height of the fog volume in metres.
const VOLUME_H: f64 = 1.8;
/// Shadowed / lit scattering ratio per channel, from `layer.frag`.
const SHADOW_TINT: [f64; 3] = [0.0123, 0.0308, 0.0469];

/// In-scattered linear RGB of mist, not yet multiplied by its opacity.
///
/// `density` is column optical mass, `height` is metres above the floor, `slope` is the
/// world XZ density gradient per metre and `base_color` is the fully lit linear colour.
/// `uv` is unused: the light depends on the fog only, never on a screen pattern.
// shortcut: one linear shadow tap, misses detached plumes; sample the gas upstream if those matter.
#[inline]
#[allow(clippy::manual_clamp)]
pub(super) fn mist_light(
    density: f64,
    height: f64,
    slope: [f64; 2],
    _uv: [f64; 2],
    base_color: [f64; 3],
) -> [f64; 3] {
    // max() before min(): unlike clamp(), it also turns NaN into 0.
    let height = height.max(0.0).min(VOLUME_H);
    let above = 1.0 - height / VOLUME_H;
    // GPU taps (.67, .61, .34 at .23, .61, 1.12 m) plus .33 local, collapsed to first order.
    let toward_sun = slope[0] * SUN[0] + slope[1] * SUN[2];
    let tau = ((1.95 * density.max(0.0) + 0.907 * toward_sun) * above).max(0.0);

    let direct = 0.85 * (-3.6 * tau).exp() + 0.15 * (-1.4 * tau).exp();
    let bounce = (height * 0.62).min(1.0) * 0.115 + 0.021;
    let b = (bounce + 0.91 * direct).min(1.0);
    let lit = b + (b * b * (3.0 - 2.0 * b) - b) * 0.46;

    std::array::from_fn(|i| base_color[i] * (SHADOW_TINT[i] + (1.0 - SHADOW_TINT[i]) * lit))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOG: [f64; 3] = [0.73, 0.91, 0.96];

    fn green(density: f64, slope: [f64; 2]) -> f64 {
        mist_light(density, 0.2, slope, [0.5; 2], FOG)[1]
    }

    #[test]
    fn mist_darkens_with_depth_and_on_the_side_away_from_the_sun() {
        assert!(green(0.0, [0.0; 2]) > green(0.3, [0.0; 2]));
        assert!(green(0.3, [0.0; 2]) > green(1.0, [0.0; 2]));
        // Denser towards the sun means this point is in shadow.
        let shadowed = green(0.3, [SUN[0] * 0.5, SUN[2] * 0.5]);
        let facing = green(0.3, [SUN[0] * -0.5, SUN[2] * -0.5]);
        assert!(shadowed < facing);
    }

    #[test]
    fn mist_stays_between_black_and_the_base_color() {
        for density in [-1.0, 0.0, 0.5, 50.0, f64::NAN] {
            for height in [-1.0, 0.0, 0.9, 5.0, f64::NAN] {
                let c = mist_light(density, height, [3.0, -3.0], [0.5; 2], FOG);
                assert!((0..3).all(|i| c[i] >= 0.0 && c[i] <= FOG[i]));
            }
        }
    }
}
