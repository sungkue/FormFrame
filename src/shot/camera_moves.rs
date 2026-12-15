//! Auto-camera framing and `camera.move` (PLAN I9): the one framing function the auto camera and coverage share, and
//! the move stage `evaluate_camera` composes after `dolly_zoom` (stage 4b).
use super::SubjectFrame;
use crate::{R, fail, json::*, math::*, render_types::View};

/// A camera placed by angles around its target, as `camera.yaw_deg` / `pitch_deg` / `distance` / `fov_deg` /
/// `screen_offset` read them (degrees, metres; yaw 0 puts the eye on +Z of the target, pitch > 0 above it).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Framing {
    pub target: V,
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub distance: f64,
    pub fov_deg: f64,
    pub screen_offset: [f64; 2],
}

/// Auto framing: camera pitch; yaw to the left of a lone subject's facing (3/4 front); frame height and width as
/// multiples of the subjects' box height and of its width across the view; target height as a share of the box
/// height; lead-room offset, given when the camera sees a lone subject at least `LEAD_MIN_DEG` off its facing.
const PITCH_DEG: f64 = 8.0;
const THREE_QUARTER_DEG: f64 = 25.0;
const FRAME_H: f64 = 1.4;
const FRAME_W: f64 = 1.2;
const TARGET_H: f64 = 0.45;
const LEAD_ROOM: f64 = 0.2;
const LEAD_MIN_DEG: f64 = 15.0;
/// Two subjects whose summed facing points less than this across their line (unit normal) face each other or along
/// the line: the camera side is then fixed (+Z, or +X when the normal has no Z).
const SIDE_MIN: f64 = 0.3;

fn yaw_of(v: V) -> f64 {
    v.0.atan2(v.2).to_degrees()
}

/// The auto framing of `subjects` (one per subject actor, non-empty): `lo`/`hi` = that actor's box over the shot,
/// `center` its middle, `forward` its horizontal facing. Yaw: `yaw_override`; else, when the first two centres
/// differ, square to the line through them on the side the summed facing points to (`SIDE_MIN`); else 25 deg to
/// the left of the (summed) facing. Distance: the larger of 1.4 x box height in the vertical fov and 1.2 x box
/// width across the view in the horizontal fov (`aspect` = width / height), plus half the box depth along the view.
/// Target: box centre in x/z, 0.45 of the box height up from its bottom. A lone subject seen at least 15 deg off its
/// facing gets `screen_offset` [0.2, 0] on the side opposite its gaze.
pub(crate) fn default_framing(
    subjects: &[SubjectFrame],
    aspect: f64,
    fov_deg: f64,
    yaw_override: Option<f64>,
) -> Framing {
    let inf = f64::INFINITY;
    let (lo, hi) = subjects
        .iter()
        .fold((V(inf, inf, inf), V(-inf, -inf, -inf)), |(lo, hi), s| {
            (
                V(lo.0.min(s.lo.0), lo.1.min(s.lo.1), lo.2.min(s.lo.2)),
                V(hi.0.max(s.hi.0), hi.1.max(s.hi.1), hi.2.max(s.hi.2)),
            )
        });
    let h = (hi.1 - lo.1).max(0.25);
    let center = lo.lerp(hi, 0.5);
    let facing = subjects.iter().fold(V::default(), |sum, s| sum + s.forward);
    let yaw_deg = yaw_override.unwrap_or_else(|| {
        let line = match subjects {
            [a, b, ..] => V(b.center.0 - a.center.0, 0., b.center.2 - a.center.2),
            _ => V::default(),
        };
        if line.len() < 1e-6 {
            return yaw_of(facing) + THREE_QUARTER_DEG;
        }
        let n = V(-line.2, 0., line.0).unit();
        let across = facing.dot(n);
        let positive = if across.abs() >= SIDE_MIN {
            across > 0.
        } else if n.2.abs() > 1e-9 {
            n.2 > 0.
        } else {
            n.0 > 0.
        };
        yaw_of(if positive { n } else { -n })
    });
    let (s, c) = yaw_deg.to_radians().sin_cos();
    let (back, right) = (V(s, 0., c), V(c, 0., -s));
    let span = |axis: V| {
        let (a, b) = (0..8)
            .map(|i| {
                let pick = |bit: usize, l: f64, u: f64| if i & bit == 0 { l } else { u };
                V(
                    pick(1, lo.0, hi.0),
                    pick(2, lo.1, hi.1),
                    pick(4, lo.2, hi.2),
                )
                .dot(axis)
            })
            .fold((inf, -inf), |(a, b), x| (a.min(x), b.max(x)));
        b - a
    };
    let tan = (0.5 * fov_deg.to_radians()).tan();
    let distance = (FRAME_H * h / (2. * tan)).max(FRAME_W * span(right) / (2. * tan * aspect))
        + 0.5 * span(back);
    let screen_offset = match subjects {
        [one] if one.forward.dot(back).clamp(-1., 1.).acos().to_degrees() >= LEAD_MIN_DEG => {
            [-LEAD_ROOM * one.forward.dot(right).signum(), 0.]
        }
        _ => [0.; 2],
    };
    Framing {
        target: V(center.0, lo.1 + TARGET_H * h, center.2),
        yaw_deg,
        pitch_deg: PITCH_DEG,
        distance,
        fov_deg,
        screen_offset,
    }
}

/// `camera.move` kinds. `amount` units: push_in / pull_out a fraction of the eye-target distance, orbit and crane
/// degrees, truck subject heights, handheld a scale, follow the rate in Hz above which the followed path's wobble is
/// smoothed out (`follow_track`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MoveKind {
    Static,
    PushIn,
    PullOut,
    Orbit,
    CraneUp,
    CraneDown,
    Truck,
    Handheld,
    Follow,
}

impl MoveKind {
    pub(crate) const ALL: [MoveKind; 9] = [
        Self::Static,
        Self::PushIn,
        Self::PullOut,
        Self::Orbit,
        Self::CraneUp,
        Self::CraneDown,
        Self::Truck,
        Self::Handheld,
        Self::Follow,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::PushIn => "push_in",
            Self::PullOut => "pull_out",
            Self::Orbit => "orbit",
            Self::CraneUp => "crane_up",
            Self::CraneDown => "crane_down",
            Self::Truck => "truck",
            Self::Handheld => "handheld",
            Self::Follow => "follow",
        }
    }

    /// `amount` when the move omits it.
    pub(crate) fn default_amount(self) -> f64 {
        match self {
            Self::Static => 0.,
            Self::PushIn | Self::PullOut => 0.15,
            Self::Orbit => 30.,
            Self::CraneUp | Self::CraneDown => 15.,
            Self::Truck => 0.5,
            Self::Handheld => 1.,
            Self::Follow => 1.2,
        }
    }
}

/// One `camera.move` entry: `frames` = [start_frame, end_frame] in the frames `evaluate_camera` receives, `curve` a
/// `timeline::ease` mode that `parse_moves` checked.
#[derive(Clone, Debug)]
pub(crate) struct CameraMove {
    pub kind: MoveKind,
    pub amount: f64,
    pub frames: [f64; 2],
    pub curve: J,
}

/// Handheld at amount 1: eye noise amplitude per metre of eye-target distance and its frequency (Hz); the target
/// follows the eye by `HANDHELD_AIM`, as `handheld_drift` does.
const HANDHELD_AMP: f64 = 0.004;
const HANDHELD_HZ: f64 = 0.42;
const HANDHELD_AIM: f64 = 0.35;
/// Crane: the target rises (falls) by this share of the subject height over the whole move.
const CRANE_LIFT: f64 = 0.25;
/// Auto camera default move: shots at least this long move; a subject whose root travels more than `FOLLOW_TRAVEL`
/// of its height is followed, else the camera pushes in by `DEFAULT_PUSH`.
const DEFAULT_MOVE_S: f64 = 2.0;
const FOLLOW_TRAVEL: f64 = 0.5;
const DEFAULT_PUSH: f64 = 0.10;

/// `camera.move`: `j` is its value (absent: no moves; one object or an array, applied in order). `start` / `end` are
/// the shot's frames, the defaults of `start_frame` / `end_frame`; `curve` defaults to `ease_in_out`.
pub(crate) fn parse_moves(j: &J, start: usize, end: usize) -> R<Vec<CameraMove>> {
    let items = match j {
        J::Null => &[],
        J::Arr(a) => a.as_slice(),
        one => std::slice::from_ref(one),
    };
    items
        .iter()
        .enumerate()
        .map(|(i, m)| -> R<CameraMove> {
            let at = |k: &str| format!("camera.move[{i}].{k}");
            let kind = MoveKind::ALL
                .into_iter()
                .find(|k| m["kind"].s().ok() == Some(k.name()))
                .ok_or_else(|| {
                    format!(
                        "{}: got {}, accepted: {}",
                        at("kind"),
                        m["kind"].got(),
                        MoveKind::ALL.map(MoveKind::name).join(", ")
                    )
                })?;
            let (from, to) = (m["start_frame"].opt_u(start)?, m["end_frame"].opt_u(end)?);
            if to < from {
                return fail(&format!(
                    "{}: got {to}, accepted start_frame ({from}) or later",
                    at("end_frame")
                ));
            }
            let amount = m["amount"].opt_f(kind.default_amount())?;
            if kind == MoveKind::Follow && amount <= 0. {
                return fail(&format!(
                    "{}: got {amount}, accepted a follow smoothing rate above 0 Hz",
                    at("amount")
                ));
            }
            let curve = if m["curve"] == J::Null {
                st("ease_in_out")
            } else if kind == MoveKind::Follow {
                return fail(&format!(
                    "{}: got {}, accepted none: follow has no progress curve",
                    at("curve"),
                    m["curve"].got()
                ));
            } else {
                m["curve"].clone()
            };
            crate::timeline::ease(&curve, 0.5).map_err(|e| format!("{}: {e}", at("curve")))?;
            Ok(CameraMove {
                kind,
                amount,
                frames: [from as f64, to as f64],
                curve,
            })
        })
        .collect()
}

/// Stage 4b: `moves` in order on the eye and target of `frame`. Progress u = curve((frame - start) / (end - start))
/// clamped to 0..1 (0 when end = start). push_in / pull_out scale the eye-target distance by 1 -/+ amount u; orbit
/// turns the eye about the target's vertical by amount u deg; crane_up / crane_down raise / lower the eye's pitch
/// about the target by amount u deg and the target by 0.25 H u (H = subject height, at least 0.25 m); truck shifts eye
/// and target along the camera's right by amount H u; handheld adds `handheld_drift`'s noise (seed 13) at 0.004 m
/// per metre of distance x amount, 0.42 Hz, between start and end (no roll: this stage carries no up vector).
/// static and follow leave the camera (follow is `follow_track`'s offset). `fps` turns frames into noise time.
/// Returns (eye, target); fails only on a curve `parse_moves` did not check.
pub(crate) fn apply_moves(
    moves: &[CameraMove],
    mut eye: V,
    mut target: V,
    frame: f64,
    fps: f64,
    subject: &SubjectFrame,
) -> R<(V, V)> {
    let h = (subject.hi.1 - subject.lo.1).max(0.25);
    for m in moves {
        let [s, e] = m.frames;
        let raw = if e > s {
            ((frame - s) / (e - s)).clamp(0., 1.)
        } else {
            0.
        };
        let u = crate::timeline::ease(&m.curve, raw)?;
        let offset = eye - target;
        match m.kind {
            MoveKind::PushIn => eye = target + offset * (1. - m.amount * u),
            MoveKind::PullOut => eye = target + offset * (1. + m.amount * u),
            MoveKind::Orbit => {
                let (sn, cs) = (m.amount * u).to_radians().sin_cos();
                eye = target
                    + V(
                        offset.0 * cs + offset.2 * sn,
                        offset.1,
                        offset.2 * cs - offset.0 * sn,
                    );
            }
            MoveKind::CraneUp | MoveKind::CraneDown => {
                let sign = if m.kind == MoveKind::CraneUp { 1. } else { -1. };
                let d = offset.len();
                let pitch = (offset.1 / d.max(1e-12)).clamp(-1., 1.).asin()
                    + (sign * m.amount * u).to_radians();
                let flat = V(offset.0, 0., offset.2);
                let ground = if flat.len() > 1e-12 {
                    flat.unit()
                } else {
                    V(0., 0., 1.)
                };
                target.1 += sign * CRANE_LIFT * h * u;
                eye = target + (ground * pitch.cos() + V::Y * pitch.sin()) * d;
            }
            MoveKind::Truck => {
                let right = V::Y.cross(offset);
                if right.len() > 1e-12 {
                    let shift = right.unit() * (m.amount * h * u);
                    eye = eye + shift;
                    target = target + shift;
                }
            }
            MoveKind::Handheld if (s..=e).contains(&frame) => {
                let back = offset.unit();
                let right = V::Y.cross(back);
                if right.len() > 1e-12 {
                    let right = right.unit();
                    let up = back.cross(right);
                    let amp = HANDHELD_AMP * offset.len() * m.amount;
                    let t = frame / fps * HANDHELD_HZ;
                    let delta = right * (perlin1d(t, 14) * amp)
                        + up * (perlin1d(t * 0.87 + 3.1, 15) * amp)
                        + back * (perlin1d(t * 0.65 + 7.7, 16) * amp * 0.5);
                    eye = eye + delta;
                    target = target + delta * HANDHELD_AIM;
                }
            }
            MoveKind::Handheld | MoveKind::Static | MoveKind::Follow => {}
        }
    }
    Ok((eye, target))
}

/// The first follow move's offset for the eye and target of frames `start..start + path.len()`: `path` (the followed
/// actor's floor path, one point per frame from `start`) averaged over a triangle window of half-width 1 / amount s
/// (zero response at `amount` Hz: a gait cycle that fast or faster leaves no shake, a steady walk no lag), read at the
/// frame clamped into the move and less its value at the move's start. Empty without a follow move or a path; the
/// move's `curve` does not apply.
pub(crate) fn follow_track(moves: &[CameraMove], path: &[V], start: usize, fps: f64) -> Vec<V> {
    let (Some(m), Some(last)) = (
        moves.iter().find(|m| m.kind == MoveKind::Follow),
        path.len().checked_sub(1),
    ) else {
        return vec![];
    };
    let half = (fps / m.amount).round().max(1.) as i64;
    let smooth = |i: i64| {
        let (sum, w) = (1 - half..half).fold((V::default(), 0.), |(sum, w), k| {
            let wk = 1. - k.abs() as f64 / half as f64;
            let p = path[(i + k).clamp(0, last as i64) as usize];
            (sum + p * wk, w + wk)
        });
        sum * (1. / w)
    };
    let at = |f: f64| (f - start as f64).round().clamp(0., last as f64) as i64;
    let (s, e) = (at(m.frames[0]), at(m.frames[1]));
    let base = smooth(s);
    (0..=last as i64)
        .map(|i| smooth(i.clamp(s, e)) - base)
        .collect()
}

/// 1D gradient noise in -1..1 (the `handheld_drift` noise).
pub(super) fn perlin1d(x: f64, seed: u32) -> f64 {
    let grad = |ix: i64| -> f64 {
        let mut h =
            (ix as u32).wrapping_mul(0x9e3779b1) ^ seed.wrapping_mul(0x85ebca6b) ^ 0xc2b2ae35;
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb352d);
        h ^= h >> 15;
        ((h as f64 / u32::MAX as f64) * 2.0) - 1.0
    };
    let i0 = x.floor() as i64;
    let f = x - i0 as f64;
    let g0 = grad(i0) * f;
    let g1 = grad(i0 + 1) * (f - 1.0);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    ((g0 + (g1 - g0) * u) * 1.9).clamp(-1.0, 1.0)
}

/// The auto camera's move when the job gives none: none for shots under 2 s (inclusive frames); a follow
/// (1.2 Hz) when the subject's root travels more than half its height `subject_h` over the shot, else a 10 %
/// push-in over the whole shot.
pub(crate) fn default_move(
    travel_m: f64,
    subject_h: f64,
    start: usize,
    end: usize,
    fps: f64,
) -> Option<CameraMove> {
    if ((end - start + 1) as f64) < DEFAULT_MOVE_S * fps {
        return None;
    }
    let (kind, amount) = if travel_m > FOLLOW_TRAVEL * subject_h {
        (MoveKind::Follow, MoveKind::Follow.default_amount())
    } else {
        (MoveKind::PushIn, DEFAULT_PUSH)
    };
    Some(CameraMove {
        kind,
        amount,
        frames: [start as f64, end as f64],
        curve: st("ease_in_out"),
    })
}

/// `result.auto.camera` (<= 160 B): `yaw`, `pitch`, `fov` (deg), `dist` (m), `target` (m) of `framing`, `offset` (its
/// screen_offset, only when nonzero), `subjects` (actor indices), `move` ("kind:amount" joined by '+', only with moves),
/// `peak` = [largest eye speed m/s, largest view turn rate deg/s] between consecutive `views` at `fps`.
pub(crate) fn auto_entry(
    framing: &Framing,
    subjects: &[usize],
    moves: &[CameraMove],
    views: &[View],
    fps: f64,
) -> J {
    let round = |x: f64, k: f64| (x * k).round() / k;
    let peak = views.windows(2).fold([0f64; 2], |p, w| {
        let turn = w[0].back.dot(w[1].back).clamp(-1., 1.).acos().to_degrees();
        [
            p[0].max((w[1].eye - w[0].eye).len() * fps),
            p[1].max(turn * fps),
        ]
    });
    let mut entry = obj([
        ("yaw", J::Num(round(framing.yaw_deg, 10.))),
        ("pitch", J::Num(round(framing.pitch_deg, 10.))),
        ("dist", J::Num(round(framing.distance, 100.))),
        ("fov", J::Num(round(framing.fov_deg, 10.))),
        ("target", nums(framing.target.a().map(|x| round(x, 100.)))),
        ("subjects", arr(subjects.iter().map(|&i| num(i)))),
        ("peak", nums([round(peak[0], 100.), round(peak[1], 10.)])),
    ]);
    if framing.screen_offset != [0.; 2] {
        entry["offset"] = nums(framing.screen_offset);
    }
    if !moves.is_empty() {
        let kinds: Vec<String> = moves
            .iter()
            .map(|m| format!("{}:{}", m.kind.name(), round(m.amount, 100.)))
            .collect();
        entry["move"] = st(&kinds.join("+"));
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject(center: V, forward: V) -> SubjectFrame {
        let mut s = SubjectFrame::from_bounds(center, 0.5);
        s.forward = forward;
        s
    }

    fn eye(f: &Framing) -> V {
        let (y, p) = (f.yaw_deg.to_radians(), f.pitch_deg.to_radians());
        f.target + V(y.sin() * p.cos(), p.sin(), y.cos() * p.cos()) * f.distance
    }

    #[test]
    fn lone_subject_is_seen_three_quarter_front_with_lead_room_opposite_its_gaze() {
        for facing_deg in [0f64, 90., -135.] {
            let (s, c) = facing_deg.to_radians().sin_cos();
            let one = subject(V(1., 0.9, -2.), V(s, 0., c));
            let f = default_framing(&[one], 16. / 9., 38., None);
            assert!((f.yaw_deg - facing_deg - 25.).abs() < 1e-9, "{}", f.yaw_deg);
            assert_eq!(f.pitch_deg, 8.);
            // the subject gazes toward screen left (its facing has a negative component on the camera's right),
            // so it sits right of centre
            let (ys, yc) = f.yaw_deg.to_radians().sin_cos();
            assert!(one.forward.dot(V(yc, 0., -ys)) < 0.);
            assert_eq!(f.screen_offset, [0.2, 0.]);
            // the whole box fits: height 1.4 x box height in the vertical fov
            let need = 1.4 * (one.hi.1 - one.lo.1) / (2. * (19f64).to_radians().tan());
            assert!(f.distance >= need);
            assert!((eye(&f) - f.target).len() > need);
        }
    }

    #[test]
    fn two_subjects_are_seen_square_to_their_line_and_swapping_them_changes_nothing() {
        // facing each other along x: the side is fixed (+Z)
        let a = subject(V(-0.6, 0.9, 0.), V(1., 0., 0.));
        let b = subject(V(0.6, 0.9, 0.), V(-1., 0., 0.));
        let ab = default_framing(&[a, b], 16. / 9., 38., None);
        let ba = default_framing(&[b, a], 16. / 9., 38., None);
        assert!(
            ab.yaw_deg.abs() < 1e-9 && ba.yaw_deg.abs() < 1e-9,
            "{} {}",
            ab.yaw_deg,
            ba.yaw_deg
        );
        assert_eq!(ab.screen_offset, [0.; 2]);
        // both facing -Z: the camera goes to their -Z side
        let a = subject(V(-0.6, 0.9, 0.), V(0., 0., -1.));
        let b = subject(V(0.6, 0.9, 0.), V(0., 0., -1.));
        let f = default_framing(&[a, b], 16. / 9., 38., None);
        assert!((f.yaw_deg.abs() - 180.).abs() < 1e-9, "{}", f.yaw_deg);
        // the override wins
        assert_eq!(default_framing(&[a, b], 1., 38., Some(42.)).yaw_deg, 42.);
    }

    #[test]
    fn moves_parse_with_defaults_and_reject_with_the_field_path() -> R<()> {
        let one = parse(br#"{"kind":"orbit"}"#)?;
        let moves = parse_moves(&one, 10, 40)?;
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].kind, MoveKind::Orbit);
        assert_eq!(moves[0].amount, 30.);
        assert_eq!(moves[0].frames, [10., 40.]);
        assert!(parse_moves(&J::Null, 0, 1)?.is_empty());
        let bad = parse(br#"[{"kind":"push_in"},{"kind":"dolly"}]"#)?;
        let err = parse_moves(&bad, 0, 1).unwrap_err().to_string();
        assert!(
            err.starts_with("camera.move[1].kind: got string \"dolly\""),
            "{err}"
        );
        let back = parse(br#"{"kind":"push_in","start_frame":9,"end_frame":3}"#)?;
        assert!(
            parse_moves(&back, 0, 1)
                .unwrap_err()
                .to_string()
                .contains("end_frame")
        );
        let curve = parse(br#"{"kind":"push_in","curve":"wobble"}"#)?;
        assert!(
            parse_moves(&curve, 0, 1)
                .unwrap_err()
                .to_string()
                .starts_with("camera.move[0].curve:")
        );
        Ok(())
    }

    #[test]
    fn push_in_and_orbit_reach_their_amount_at_the_end_frame() -> R<()> {
        let subj = SubjectFrame::from_bounds(V(0., 1., 0.), 1.);
        let (eye0, target) = (V(0., 1., 4.), V(0., 1., 0.));
        let push = parse_moves(
            &parse(br#"{"kind":"push_in","amount":0.2,"start_frame":0,"end_frame":12}"#)?,
            0,
            12,
        )?;
        let (e_start, _) = apply_moves(&push, eye0, target, 0., 24., &subj)?;
        let (e_end, t_end) = apply_moves(&push, eye0, target, 12., 24., &subj)?;
        assert!(((e_start - target).len() - 4.).abs() < 1e-12);
        assert!(((e_end - t_end).len() - 3.2).abs() < 1e-12);
        let orbit = parse_moves(
            &parse(br#"{"kind":"orbit","amount":90,"curve":"linear"}"#)?,
            0,
            10,
        )?;
        let (e_mid, _) = apply_moves(&orbit, eye0, target, 5., 24., &subj)?;
        let yaw = (e_mid.0 - target.0).atan2(e_mid.2 - target.2).to_degrees();
        assert!((yaw - 45.).abs() < 1e-9, "{yaw}");
        Ok(())
    }

    #[test]
    fn follow_tracks_a_steady_walk_without_lag_and_drops_the_gait_wobble() {
        // 1.5 m/s along +Z at 30 fps with a 1 Hz, 5 cm sway along X; follow 1 Hz over frames 10..=100
        let path: Vec<V> = (0..=120)
            .map(|f| {
                let t = f as f64 / 30.;
                V(0.05 * (std::f64::consts::TAU * t).sin(), 0., 1.5 * t)
            })
            .collect();
        let follow = CameraMove {
            kind: MoveKind::Follow,
            amount: 1.,
            frames: [10., 100.],
            curve: st("ease_in_out"),
        };
        let track = follow_track(&[follow], &path, 0, 30.);
        assert_eq!(track.len(), path.len());
        assert_eq!(track[5].a(), [0.; 3], "held before the move");
        // away from the shot ends the window sees no clamped samples: the walk exactly, the sway gone
        for f in 40..=70 {
            let d = track[f] - track[40];
            assert!(
                (d.2 - 1.5 * (f - 40) as f64 / 30.).abs() < 1e-9,
                "f{f}: {d:?}"
            );
            assert!(d.0.abs() < 1e-9, "sway left in f{f}: {d:?}");
        }
        assert_eq!(track[110].a(), track[100].a(), "held after the move");
        assert!(follow_track(&[], &path, 0, 30.).is_empty());
    }

    #[test]
    fn default_move_follows_travelling_subjects_and_skips_short_shots() {
        assert!(default_move(5., 1.8, 0, 30, 30.).is_none());
        assert!(default_move(5., 1.8, 10, 68, 30.).is_none());
        assert!(default_move(5., 1.8, 10, 69, 30.).is_some());
        assert_eq!(
            default_move(2., 1.8, 0, 90, 30.).unwrap().kind,
            MoveKind::Follow
        );
        let push = default_move(0.1, 1.8, 0, 90, 30.).unwrap();
        assert_eq!((push.kind, push.amount), (MoveKind::PushIn, 0.10));
    }
}
