//! Which kind of grip a hand-sized prop gets, and where along the palm it sits.
use crate::{body::name_tokens, math::V};

/// Smallest over largest extent of a card (same ratio as a thrown plate).
const CARD_RATIO: f64 = 0.05;
/// A ball narrower than this share of the hand span is held by the fingertips.
const TINY_BALL: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Family {
    Wrap,
    Ball,
    Pinch,
    /// Fingers curl up under a handle above the prop (bag).
    TopHook,
    /// Fingers curl through a handle that stands out sideways (mug).
    SideHook,
    Support,
    Precision,
    /// A bar the whole hand closes around (pan).
    Handle,
    TwoHands,
}

/// The first family word in `words`; `hook` and `compound` are the old names.
fn named(words: &[String]) -> Option<Family> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    (0..words.len()).find_map(|i| match &words[i..] {
        ["ball"] if i == 0 => Some(Family::Ball),
        ["wrap", ..] => Some(Family::Wrap),
        ["pinch", ..] => Some(Family::Pinch),
        ["side", "hook", ..] | ["sidehook", ..] => Some(Family::SideHook),
        // `top_hook` gets here through its second word
        ["hook", ..] | ["tophook", ..] => Some(Family::TopHook),
        ["support", ..] => Some(Family::Support),
        ["precision", ..] => Some(Family::Precision),
        ["handle", ..] | ["compound", ..] => Some(Family::Handle),
        ["two", "hands", ..] | ["twohands", ..] => Some(Family::TwoHands),
        _ => None,
    })
}

/// `choose`, with the handle's place deciding before object words and shape.
/// World vectors, up Y: `handle_axis` runs along the grip and `offset_from_com` goes from the
/// prop's centre of mass to the handle. A zero vector means unknown and leaves it to `choose`.

pub(super) fn classify(
    hint: &str,
    ext: V,
    span: f64,
    round: bool,
    compound: bool,
    handle_axis: V,
    offset_from_com: V,
) -> Family {
    let mut dims = ext.a().map(f64::abs);
    dims.sort_by(f64::total_cmp);
    let [thin, mid, long] = dims;
    if span > 0. && !round && (hint == "auto" || hint.is_empty()) {
        if thin > 1.6 * span || (mid > 1.5 * span && thin > span && long > 2.5 * span) {
            return Family::TwoHands;
        }
        if mid < 0.2 * span && long > span {
            return Family::Precision;
        }
        if mid > 1.5 * span && thin < mid * 0.4 && offset_from_com.len() < thin * 0.5 {
            return Family::Support;
        }
    }
    let (axis, out) = (handle_axis.unit(), offset_from_com.unit());
    // closer than half the thinnest side is inside the prop, where the direction means nothing
    let outside = offset_from_com.len() >= thin * 0.5;
    if compound && outside && axis.len() > 0.5 && named(&name_tokens(hint)).is_none() {
        let sideways = out.0.hypot(out.2) > 0.7;
        // 30 degrees above level is enough, so a handle up and to one side still counts as top
        if out.1 >= 0.5 && axis.1.abs() <= 0.5 {
            return Family::TopHook;
        }
        // below, only an upright grip beside the prop (low mug handle) is still a side loop
        if out.1 <= -0.5 && (axis.1.abs() <= 0.5 || !sideways) {
            return Family::Handle;
        }
        if sideways {
            // a grip pointing away from the prop is a bar, one across that is a loop
            return if axis.dot(out).abs() > 0.7 {
                Family::Handle
            } else {
                Family::SideHook
            };
        }
    }
    choose(hint, ext, span, round, compound)
}

/// Family words in `hint` win, then object words (mug, ball, card), then shape.
/// `ext` is the scaled prop extents and `span` the open hand, thumb tip to little fingertip, in the
/// same unit; `span` 0 means unknown. `compound` means the prop has several rigid parts.
pub(super) fn choose(hint: &str, ext: V, span: f64, round: bool, compound: bool) -> Family {
    let ext = ext.a().map(f64::abs);
    let large = ext.into_iter().fold(0., f64::max);
    let small = ext.into_iter().fold(f64::INFINITY, f64::min);
    let ball = if span > 0. && large > span {
        Family::Support
    } else if large < span * TINY_BALL {
        Family::Precision
    } else {
        Family::Ball
    };
    let words = name_tokens(hint);
    let object = || {
        words.iter().find_map(|w| match w.as_str() {
            // a separate part is taken as the handle
            "mug" if compound => Some(Family::SideHook),
            "mug" => Some(Family::Wrap),
            "card" => Some(Family::Pinch),
            w if w.ends_with("ball") => Some(ball),
            _ => None,
        })
    };
    named(&words).or_else(object).unwrap_or(if round {
        ball
    } else if small < large * CARD_RATIO {
        Family::Pinch
    } else if span > 0. && small > span * 1.6 && !compound {
        Family::TwoHands
    } else if compound && small * 5. < large {
        Family::TopHook
    } else if compound {
        Family::Handle
    } else {
        Family::Wrap
    })
}

impl Family {
    /// Prop centre past the wrist, as a share of wrist -> middle knuckle.
    // Animation defaults expressed in hand lengths.
    pub(super) fn along(self) -> f64 {
        match self {
            Family::Wrap => 0.83,
            Family::Handle => 0.83,
            Family::Ball => 0.95,
            Family::Support | Family::TwoHands => 0.7,
            // past the knuckles, on the fingers
            Family::TopHook | Family::SideHook => 1.15,
            Family::Pinch => 1.5,
            Family::Precision => 1.25,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPAN: f64 = 0.2;
    const MUG: V = V(0.12, 0.1, 0.08);
    const CARD: V = V(0.088, 0.063, 0.0003);

    fn cube(d: f64) -> V {
        V(d, d, d)
    }

    #[test]
    fn mug_ball_and_card_get_their_family_by_name() {
        assert_eq!(choose("Mug_01", MUG, SPAN, false, true), Family::SideHook);
        assert_eq!(choose("mug", MUG, SPAN, false, false), Family::Wrap);
        assert_eq!(
            choose("tennisball", cube(0.067), SPAN, false, false),
            Family::Ball
        );
        assert_eq!(
            choose("playingCard", CARD, SPAN, false, false),
            Family::Pinch
        );
    }

    #[test]
    fn shape_decides_without_a_known_name() {
        assert_eq!(choose("", MUG, SPAN, false, false), Family::Wrap);
        assert_eq!(choose("", MUG, SPAN, false, true), Family::Handle);
        assert_eq!(choose("", CARD, SPAN, false, false), Family::Pinch);
        assert_eq!(choose("cardboard", MUG, SPAN, false, false), Family::Wrap);
    }

    #[test]
    fn ball_size_against_the_hand_matters_only_with_a_known_span() {
        assert_eq!(choose("", cube(0.067), SPAN, true, false), Family::Ball);
        assert_eq!(choose("", cube(0.24), SPAN, true, false), Family::Support);
        assert_eq!(
            choose("", cube(0.016), SPAN, true, false),
            Family::Precision
        );
        assert_eq!(choose("", cube(0.24), 0., true, false), Family::Ball);
    }

    #[test]
    fn a_family_word_beats_object_and_shape() {
        assert_eq!(choose("mug wrap", MUG, SPAN, false, true), Family::Wrap);
        assert_eq!(
            choose("ball pinch", cube(0.067), SPAN, true, false),
            Family::Pinch
        );
    }

    #[test]
    fn new_and_old_family_names_are_accepted() {
        for (hint, family) in [
            ("hook", Family::TopHook),
            ("top_hook", Family::TopHook),
            ("TopHook", Family::TopHook),
            ("side_hook", Family::SideHook),
            ("mug side_hook", Family::SideHook),
            ("compound", Family::Handle),
            ("handle", Family::Handle),
            ("two_hands", Family::TwoHands),
        ] {
            assert_eq!(choose(hint, MUG, SPAN, false, false), family, "{hint}");
        }
    }

    #[test]
    fn hand_relative_grasps_scale_with_the_rig() {
        for scale in [0.01, 1., 100.] {
            let auto = |extent: V| {
                classify(
                    "auto",
                    extent * scale,
                    scale,
                    false,
                    true,
                    V::Y,
                    V::default(),
                )
            };
            assert_eq!(auto(V(0.12, 1.5, 0.12)), Family::Precision);
            assert_eq!(auto(V(2., 0.4, 2.)), Family::Support);
            assert_eq!(auto(V(4., 2., 2.)), Family::TwoHands);
        }
    }
    #[test]
    fn handle_place_decides_the_grip() {
        let at =
            |hint, compound, axis, offset| classify(hint, MUG, SPAN, false, compound, axis, offset);
        let (x, up) = (V(1., 0., 0.), V::Y);
        // bag: level handle above, also when off to one side
        assert_eq!(at("auto", true, x, up * 0.2), Family::TopHook);
        assert_eq!(at("", true, -x, V(0.15, 0.1, 0.)), Family::TopHook);
        // mug: upright handle on either side
        assert_eq!(at("", true, up, x * 0.06), Family::SideHook);
        assert_eq!(at("mug", true, up, V(0., 0., -0.06)), Family::SideHook);
        // pan: the bar points away from the body
        assert_eq!(at("", true, x, x * 0.2), Family::Handle);
        // a family word wins; no separate part or no vectors falls back to `choose`
        assert_eq!(at("pinch", true, x, up), Family::Pinch);
        assert_eq!(at("", false, up, x), Family::Wrap);
        assert_eq!(at("", true, V::default(), up), Family::Handle);
        assert_eq!(at("", true, x, V::default()), Family::Handle);
    }

    #[test]
    fn a_handle_below_the_centre_is_not_a_top_or_side_loop() {
        // thin enough that `choose` alone would say TopHook
        let slim = V(0.3, 0.2, 0.04);
        let at = |hint, axis, offset| classify(hint, slim, SPAN, false, true, axis, offset);
        let (x, up) = (V(1., 0., 0.), V::Y);
        assert_eq!(at("", x, up * -0.15), Family::Handle);
        assert_eq!(at("mug", x, up * -0.15), Family::Handle);
        assert_eq!(at("", up, up * -0.15), Family::Handle);
        assert_eq!(at("", V(0.8, 0.6, 0.), up * -0.15), Family::Handle);
        // level grip, below and to one side
        assert_eq!(at("", V(0., 0., 1.), V(0.12, -0.09, 0.)), Family::Handle);
        // a mug's upright handle set a little low stays a side loop
        assert_eq!(at("", up, V(0.12, -0.02, 0.)), Family::SideHook);
        assert_eq!(at("", up, V(0.12, -0.08, 0.)), Family::SideHook);
    }

    #[test]
    fn an_offset_inside_the_prop_is_ignored() {
        let at = |axis, offset| classify("", MUG, SPAN, false, true, axis, offset);
        let x = V(1., 0., 0.);
        for offset in [V::Y * 0.01, V::Y * -0.01, x * 0.01] {
            assert_eq!(at(V(0., 0., 1.), offset), Family::Handle);
        }
        assert_eq!(at(V::Y, x * 0.06), Family::SideHook);
    }

    #[test]
    fn wrap_keeps_the_old_offset_and_finger_grips_sit_past_the_knuckles() {
        assert_eq!(Family::Wrap.along(), 0.83);
        for f in [
            Family::TopHook,
            Family::SideHook,
            Family::Pinch,
            Family::Precision,
        ] {
            assert!(f.along() > 1.);
        }
    }
}
