//! Shared rules for keyframe arrays. `material_keys` (both forms) and `clip-edit keyposes` curves use
//! them; `camera_keys`, `light_keys` and `motion_6dof.commands` can move onto the same rules:
//! - key times strictly increase;
//! - a key starts from the previous key's state and sets only the fields it gives, so an omitted field
//!   holds the previous key's value ([`Track::build`]);
//! - a field no earlier key sets keeps its base value, and the interval into the first key that sets it
//!   blends from that base ([`mix`]);
//! - `curve` eases the interval after its key, linear by default ([`curve`]).
use crate::{R, fail, json::*};

/// Easing of the interval after a key, `u` in 0..=1. Null = linear; `ease` and `smoothstep` = 3u²−2u³;
/// linear, hold/step, ease_in, ease_out, ease_in_out and Bezier `[x1,y1,x2,y2]` as `timeline::ease`.
pub fn curve(spec: &J, u: f64) -> R<f64> {
    match spec.s() {
        Ok("ease" | "smoothstep") => Ok(crate::timeline::smoothstep(u)),
        _ => crate::timeline::ease(spec, u),
    }
}

/// Clock seconds → key frame. Float error within 1e-6 of a whole frame snaps to it, so a key on that
/// frame (step curves, `visible`) is reached exactly.
pub fn frame(t: f64, fps: f64) -> f64 {
    let f = t * fps;
    if (f - f.round()).abs() < 1e-6 {
        f.round()
    } else {
        f
    }
}

/// One field between keys `a` and `b` at eased `u`. Under hold a field set at `a` is set at `b`, so `b`
/// alone says whether the track keys it; a field first set at `b` blends from `base`.
pub fn mix<T: Copy>(
    a: Option<T>,
    b: Option<T>,
    u: f64,
    base: T,
    lerp: impl Fn(T, T, f64) -> T,
) -> Option<T> {
    b.map(|y| lerp(a.unwrap_or(base), y, u))
}

struct Key<S> {
    t: f64,
    curve: J,
    state: S,
}

/// A keyed track whose every key holds the full state up to that key.
pub struct Track<S> {
    keys: Vec<Key<S>>,
}

impl<S: Clone + Default> Track<S> {
    /// Builds the track from `(time, curve, key)` in input order. Times must strictly increase; each key's
    /// state is the previous key's state (`S::default()` for the first) after `set` writes the key's fields.
    pub fn build<K>(
        what: &str,
        keys: impl IntoIterator<Item = (f64, J, K)>,
        mut set: impl FnMut(&mut S, K) -> R<()>,
    ) -> R<Self> {
        let mut out: Vec<Key<S>> = vec![];
        for (t, c, k) in keys {
            if let Some(p) = out.last()
                && p.t >= t
            {
                return fail(&format!(
                    "{what}: key times must strictly increase ({t} follows {})",
                    p.t
                ));
            }
            curve(&c, 0.5).map_err(|e| format!("{what} curve: {e}"))?;
            let mut state = out.last().map_or_else(S::default, |p| p.state.clone());
            set(&mut state, k)?;
            out.push(Key { t, curve: c, state });
        }
        Ok(Self { keys: out })
    }

    pub fn states(&self) -> impl Iterator<Item = &S> {
        self.keys.iter().map(|k| &k.state)
    }

    /// The keys around `t` and the eased fraction between them. Before the first key and from the last
    /// key on, both are that key and the fraction is 0. `None` for an empty track.
    pub fn at(&self, t: f64) -> Option<(&S, &S, f64)> {
        let next = self.keys.partition_point(|k| k.t <= t);
        let after = self.keys.get(next);
        let Some(a) = next.checked_sub(1).map(|i| &self.keys[i]) else {
            return after.map(|k| (&k.state, &k.state, 0.));
        };
        let Some(b) = after else {
            return Some((&a.state, &a.state, 0.));
        };
        let u = ((t - a.t) / (b.t - a.t)).clamp(0., 1.);
        Some((&a.state, &b.state, curve(&a.curve, u).unwrap_or(u)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct S {
        a: Option<f64>,
        b: Option<f64>,
    }
    type K = (Option<f64>, Option<f64>);
    fn set(s: &mut S, (a, b): K) -> R<()> {
        s.a = a.or(s.a);
        s.b = b.or(s.b);
        Ok(())
    }
    fn key(t: f64, curve: &str, a: Option<f64>, b: Option<f64>) -> (f64, J, K) {
        (
            t,
            if curve.is_empty() { J::Null } else { st(curve) },
            (a, b),
        )
    }
    fn value(tr: &Track<S>, t: f64, field: fn(&S) -> Option<f64>, base: f64) -> Option<f64> {
        let (a, b, u) = tr.at(t).unwrap();
        mix(field(a), field(b), u, base, |x, y, u| x + (y - x) * u)
    }

    #[test]
    fn omitted_fields_hold_and_a_first_set_field_blends_from_base() {
        let tr = Track::build(
            "test",
            [
                key(0., "", Some(1.), None),
                key(10., "step", None, Some(5.)),
                key(20., "", Some(3.), None),
            ],
            set,
        )
        .unwrap();
        let a = |t| value(&tr, t, |s| s.a, -1.);
        let b = |t| value(&tr, t, |s| s.b, 0.);
        // `a` omitted at 10 holds 1; the step curve at 10 holds it until 20.
        assert_eq!(
            (a(-5.), a(5.), a(10.), a(19.), a(20.), a(30.)),
            (Some(1.), Some(1.), Some(1.), Some(1.), Some(3.), Some(3.))
        );
        // `b` is unset before 0 and blends from its base 0 to 5 over 0..10, then holds.
        assert_eq!(
            (b(-5.), b(5.), b(10.), b(25.)),
            (None, Some(2.5), Some(5.), Some(5.))
        );
        assert_eq!(
            curve(&st("ease"), 0.25).unwrap(),
            curve(&st("smoothstep"), 0.25).unwrap()
        );
        // 7 / 25 * 25 is 7.000000000000001 in f64; a key on frame 7 must still be reached.
        assert_eq!((frame(7. / 25., 25.), frame(0.5 / 30., 30.)), (7., 0.5));
        assert!(
            Track::build(
                "test",
                [key(1., "", None, None), key(1., "", None, None)],
                set
            )
            .is_err()
        );
        assert!(Track::build("test", [key(1., "wobble", None, None)], set).is_err());
    }
}
