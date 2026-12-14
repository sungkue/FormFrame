use crate::math::{Q, V};
use std::collections::BTreeMap;

/// Engine cache version tag mixed into every part fingerprint.
pub const ENGINE_VER: u64 = 0x4646_4D4F_4445_4C31; // "FFMODEL1"

/// Length stored in canonical meters (`m`) after boundary parsing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Length(pub f64);

impl Length {
    #[inline]
    pub fn m(self) -> f64 {
        self.0
    }
}

/// Named axis/contextual directions (`up, down, front, back, left, right, out, in`).
/// Output coordinate convention: +Y up, +Z front, +X character left (.L), unit meters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Front,
    Back,
    Left,
    Right,
    Out,
    In,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProportionPreset {
    Real7_5,
    Hero8,
    Stylized6,
    Chibi3,
}

#[derive(Clone, Debug)]
pub struct UnitContext {
    pub height_m: Option<f64>,
    pub head_m: Option<f64>,
    pub proportion: ProportionPreset,
    pub heads: f64,
}

#[derive(Clone, Debug)]
pub struct ResolvedMaterial {
    pub name: String,
    pub look: String,
    pub srgb: [f64; 3],
    pub srgb_hex: String,
    pub linear_rgba: [f64; 4],
    pub metallic: f64,
    pub roughness: f64,
    pub wear: f64,
    pub shot_preset: &'static str,
    pub double_sided: bool,
    pub emissive_linear: Option<[f64; 3]>,
    pub grain: Option<(super::grain::GrainKind, f64)>,
}

/// Reference to an anchor on a part or skeleton joint, e.g.:
/// - `"head.top"` -> target `"head"`, anchor `"top"`
/// - `"upper_arm.L.head"` -> target `"upper_arm.L"`, anchor `"head"`
/// - `"helmet_bowl.rim@0.5"` -> target `"helmet_bowl"`, anchor `"rim@0.5"`
/// - `"shin.L@0.4"` -> target `"shin.L"`, anchor `"@0.4"`
/// - `"foot.L"` -> target `"foot.L"`, anchor `"origin"`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorRef {
    pub raw: String,
    pub target: String,
    pub anchor: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeformTag {
    Cloth,
    Rigid,
    Skin,
}

impl DeformTag {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cloth => "cloth",
            Self::Rigid => "rigid",
            Self::Skin => "skin",
        }
    }
}

/// Primary intent-based orientation (`Q::arc`) with optional secondary orthogonal lock and twist.
#[derive(Clone, Debug)]
pub struct AlignSpec {
    pub primary_own: Dir,
    pub primary_to: Dir,
    pub secondary: Option<(Dir, Dir)>,
    pub twist_deg: f64,
}

/// Discriminated union for part placement in world space.
#[derive(Clone, Debug)]
pub enum PlacementSpec {
    /// Root / origin placement (`pos` defaults to `V(0,0,0)`).
    Origin { pos: V, own: Option<String> },
    /// Contact attachment: `own` anchor lands at `target_anchor + target_normal * gap + offset`.
    Attach {
        to: AnchorRef,
        own: Option<String>,
        gap: f64,
        offset: V,
    },
    /// Linear interpolation between two anchors `a` and `b` at parameter `t`.
    Between {
        a: AnchorRef,
        b: AnchorRef,
        t: f64,
        own: Option<String>,
        offset: V,
    },
    /// Projection onto realized surface of `surface` near `query` anchor or explicit point `at`.
    On {
        surface: String,
        near: Option<AnchorRef>,
        at: Option<V>,
        dir: Option<Dir>,
        own: Option<String>,
        sink: f64,
        align_normal: bool,
    },
}

/// Vertical or bone-parametric bound for `shell` and `pattern.rows`.
#[derive(Clone, Debug)]
pub enum RegionBound {
    /// Explicit world Y coordinate in meters.
    WorldY(f64),
    /// Anchor reference with an optional additive Y offset in meters (e.g. `"pelvis@-0.8hd"` or `"coat.end@-4cm"` or `"shin.L@0.4"`).
    AnchorOffset { anchor: AnchorRef, dy: f64 },
}

#[derive(Clone, Copy, Debug)]
pub struct FlareSpec {
    /// Target end (`false` = `from` end, `true` = `to` end; default `true` / lower hem).
    pub at_end: bool,
    pub scale: f64,
    pub power: f64,
}

/// SDF cutout opening subtracted from a `shell` (e.g. front coat slit or neckline V-cut).
#[derive(Clone, Debug)]
pub enum ShellOpening {
    /// Vertical directional slit wedge/box from centerline outward along `dir`.
    Slit {
        dir: Dir,
        width: f64,
        from: Option<RegionBound>,
        to: Option<RegionBound>,
    },
    /// Axis-aligned / local box cutout centered at `center` (or anchor) with `size`.
    Box {
        center: Option<V>,
        anchor: Option<AnchorRef>,
        size: [f64; 3],
    },
    /// Cylindrical hole along `axis` with `r` and `length`.
    Cyl {
        center: Option<V>,
        anchor: Option<AnchorRef>,
        axis: Dir,
        r: f64,
        length: f64,
    },
}

#[derive(Clone, Debug)]
pub enum SinkSpec {
    /// Fraction `0..=1` of item height along its local `+Y` axis.
    Fraction(f64),
    /// Absolute depth in meters.
    Meters(f64),
}

#[derive(Clone, Debug)]
pub enum PatternMode {
    Rows {
        on: String,
        from: RegionBound,
        to: RegionBound,
        rows: usize,
        spacing: f64,
        count_per_row: Option<usize>,
        sink: SinkSpec,
        stagger: bool,
        angle_range_deg: Option<[f64; 2]>,
    },
    Grid {
        on: String,
        near: Option<AnchorRef>,
        at: Option<V>,
        u_count: usize,
        v_count: usize,
        u_spacing: f64,
        v_spacing: f64,
        up: Dir,
        sink: SinkSpec,
    },
    Along {
        on: Option<String>,
        curve: Vec<V>,
        count: Option<usize>,
        spacing: Option<f64>,
        sink: SinkSpec,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrooveProfileKind {
    V,
    U,
    Square,
    Bevel,
}

#[derive(Clone, Debug)]
pub enum GrooveTarget {
    Ring {
        at_scalar: Option<f64>,
        at_anchor: Option<String>,
        normal: Dir,
    },
    Collar {
        at_scalar: Option<f64>,
        at_anchor: Option<String>,
        axis: Dir,
        radius: Option<f64>,
        radius_tol: Option<f64>,
    },
    Line {
        from_pt: Option<V>,
        from_anchor: Option<String>,
        to_pt: Option<V>,
        to_anchor: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub struct GrooveOp {
    pub target: GrooveTarget,
    pub width: f64,
    pub depth: f64,
    pub profile: GrooveProfileKind,
}

#[derive(Clone, Debug)]
pub struct SliceOp {
    /// Local point (if `None` and `anchor` is `None`, uses part local origin `V(0,0,0)` or bbox center for presets).
    pub point: Option<V>,
    pub anchor: Option<String>,
    /// Keep half-space `(p - pt) · normal >= 0`.
    pub normal_dir: Option<Dir>,
    pub normal_vec: Option<V>,
    /// True for named bbox-centered presets (`upper_half`, `lower_half`, etc.).
    pub use_bbox_center: bool,
    pub cap: bool,
}

#[derive(Clone, Debug)]
pub enum FinishOp {
    Slice(SliceOp),
    Groove(GrooveOp),
}

/// Discriminated union of all Stage-1 part shapes.
#[derive(Clone, Debug)]
pub enum ShapeSpec {
    Relief(std::sync::Arc<RawMesh>),
    Socket,
    Box {
        size: [f64; 3],
        bevel: f64,
        segs: usize,
    },
    Sphere {
        r: f64,
        scale: [f64; 3],
        segs: usize,
        rings: usize,
    },
    Cyl {
        r_bottom: f64,
        r_top: f64,
        h: f64,
        axis: Dir,
        segs: usize,
    },
    Cone {
        r_bottom: f64,
        r_top: f64,
        h: f64,
        axis: Dir,
        segs: usize,
    },
    Torus {
        r: f64,
        tube: f64,
        axis: Dir,
        arc_deg: f64,
        segs: usize,
        tube_segs: usize,
    },
    Ring {
        r_outer: f64,
        r_inner: f64,
        h: f64,
        axis: Dir,
        segs: usize,
    },
    Tube {
        path: Vec<V>,
        r_start: f64,
        r_end: f64,
        segs: usize,
        cap: bool,
    },
    Revolve {
        profile: Vec<[f64; 2]>,
        axis: Dir,
        segs: usize,
        angle_deg: f64,
        scale: [f64; 3],
    },
    Loft {
        along: Dir,
        sections: Vec<(f64, Vec<[f64; 2]>)>,
        closed_caps: bool,
    },
    Sweep {
        profile: Vec<[f64; 2]>,
        path: Vec<V>,
        scale_end: f64,
        twist_deg: f64,
        closed_caps: bool,
    },
    Extrude2d {
        polygon: Vec<[f64; 2]>,
        from: f64,
        to: f64,
        axis: Dir,
    },
    Skin {
        radii: BTreeMap<String, f64>,
        blend: f64,
        voxel: f64,
        max_tris: Option<usize>,
    },
    Shell {
        of: String,
        from: RegionBound,
        to: RegionBound,
        offset: f64,
        thickness: f64,
        flare: Option<FlareSpec>,
        openings: Vec<ShellOpening>,
        voxel: f64,
        max_tris: Option<usize>,
    },
    Pattern {
        mode: PatternMode,
        item: Box<ShapeSpec>,
    },
    Compound {
        items: Vec<SubShape>,
    },
}

#[derive(Clone, Debug)]
pub struct SubShape {
    pub shape: ShapeSpec,
    pub pos: V,
    pub rot_deg: Option<[f64; 3]>,
    pub scale: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestPoseKind {
    APose,
    TPose,
    Stand,
}

#[derive(Clone, Debug)]
pub struct SkeletonSpec {
    pub preset: String,
    pub pose: RestPoseKind,
    pub chest_width: Option<f64>,
    pub pelvis_width: Option<f64>,
    pub shoulder_width: Option<f64>,
    pub arm_drop_deg: Option<f64>,
    pub ground_y: f64,
    pub joint_overrides: BTreeMap<String, V>,
}

#[derive(Clone, Debug)]
pub struct PartSpec {
    pub name: String,
    pub shape: ShapeSpec,
    pub placement: PlacementSpec,
    pub align: Option<AlignSpec>,
    pub rot_deg: Option<[f64; 3]>,
    pub scale: [f64; 3],
    pub pivot: Option<String>,
    pub mat: Option<String>,
    pub deform: Option<DeformTag>,
    pub parent_bone: Option<String>,
    pub crease_deg: f64,
    pub finish: Vec<FinishOp>,
    pub mirror_x_applied: bool,
    pub canonical_sig: String,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub output: String,
    pub compact: bool,
    pub dry_run: bool,
    pub units: UnitContext,
    pub skeleton: Option<SkeletonSpec>,
    pub materials: BTreeMap<String, ResolvedMaterial>,
    pub parts: BTreeMap<String, PartSpec>,
    pub pivot: Option<AnchorRef>,
    pub measure_contacts: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: V,
    pub max: V,
}

impl Aabb {
    pub fn empty() -> Self {
        Self {
            min: V(f64::INFINITY, f64::INFINITY, f64::INFINITY),
            max: V(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
        }
    }
    pub fn from_points(pts: impl IntoIterator<Item = V>) -> Option<Self> {
        let mut b = Self::empty();
        let mut any = false;
        for p in pts {
            any = true;
            b.include(p);
        }
        any.then_some(b)
    }
    #[inline]
    pub fn include(&mut self, p: V) {
        self.min.0 = self.min.0.min(p.0);
        self.min.1 = self.min.1.min(p.1);
        self.min.2 = self.min.2.min(p.2);
        self.max.0 = self.max.0.max(p.0);
        self.max.1 = self.max.1.max(p.1);
        self.max.2 = self.max.2.max(p.2);
    }
    pub fn union(mut self, other: Self) -> Self {
        self.include(other.min);
        self.include(other.max);
        self
    }
    pub fn size(self) -> V {
        self.max - self.min
    }
    pub fn center(self) -> V {
        (self.min + self.max) * 0.5
    }
    pub fn translate(self, delta: V) -> Self {
        Self {
            min: self.min + delta,
            max: self.max + delta,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BoneJoint {
    pub name: String,
    pub parent: Option<String>,
    pub head: V,
    pub tail: V,
    pub radius_hint: f64,
}

#[derive(Clone, Debug)]
pub struct LayoutSkeleton {
    pub joints: BTreeMap<String, BoneJoint>,
    pub order: Vec<String>,
    /// Exact world-space landmarks map matching `rig` (`landmark_space: "world"`).
    pub landmarks: BTreeMap<String, V>,
    /// Joint anchors (`<joint>`, `<joint>.head`, `<joint>.tail`, `<joint>.top`, `<joint>.out`, `<joint>.grip`, etc.) -> `(pos, outward_normal)`.
    pub anchors: BTreeMap<String, (V, V)>,
    pub height_m: f64,
    pub head_unit_m: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PartFrame {
    pub origin: V,
    pub rot: Q,
    pub scale: [f64; 3],
    pub out_normal: V,
}

impl Default for PartFrame {
    fn default() -> Self {
        Self {
            origin: V::default(),
            rot: Q::default(),
            scale: [1.0, 1.0, 1.0],
            out_normal: V(0.0, 0.0, 1.0),
        }
    }
}

impl PartFrame {
    #[inline]
    pub fn transform_local(&self, p: V, mirror_x: bool) -> V {
        let mut s = V(
            p.0 * self.scale[0],
            p.1 * self.scale[1],
            p.2 * self.scale[2],
        );
        if mirror_x {
            s.0 = -s.0;
        }
        self.origin + self.rot.rot(s)
    }
    #[inline]
    pub fn transform_dir(&self, d: V, mirror_x: bool) -> V {
        let mut s = V(
            d.0 / self.scale[0].max(1e-9),
            d.1 / self.scale[1].max(1e-9),
            d.2 / self.scale[2].max(1e-9),
        );
        if mirror_x {
            s.0 = -s.0;
        }
        self.rot.rot(s).unit()
    }
}

#[derive(Clone, Debug)]
pub struct RelationEdge {
    pub part: String,
    pub kind: &'static str,
    pub target: String,
    pub target_part: Option<String>,
    pub own_anchor: String,
    pub declared_gap_m: f64,
}

#[derive(Clone, Debug)]
pub struct LayoutPart {
    pub name: String,
    pub frame: PartFrame,
    /// Local-space analytic anchors `(local_pos, local_out_normal)` before `frame`.
    pub local_anchors: BTreeMap<String, (V, V)>,
    /// World-space analytic anchors `(world_pos, world_out_normal)` after `frame` (and after top-level pivot shift).
    pub world_anchors: BTreeMap<String, (V, V)>,
    pub approx_bbox: Aabb,
    /// Direct upstream part dependencies in `parts`.
    pub deps: Vec<String>,
    /// Topological wave index (0 = roots, 1 = depends on 0, ...).
    pub wave: usize,
}

#[derive(Clone, Debug)]
pub struct LayoutPlan {
    pub order: Vec<String>,
    pub waves: Vec<Vec<String>>,
    pub parts: BTreeMap<String, LayoutPart>,
    pub relations: Vec<RelationEdge>,
    pub skeleton: Option<LayoutSkeleton>,
    /// World shift applied so top-level `pivot` sits at `(0, 0, 0)` (zero if no top-level pivot).
    pub world_shift: V,
    pub approx_total_bbox: Aabb,
}

#[derive(Clone, Debug, Default)]
pub struct RawMesh {
    pub pos: Vec<V>,
    pub nrm: Vec<V>,
    pub uv: Vec<[f32; 2]>,
    pub tris: Vec<[u32; 3]>,
}

impl RawMesh {
    pub fn aabb(&self) -> Option<Aabb> {
        Aabb::from_points(self.pos.iter().copied())
    }
    pub fn is_empty(&self) -> bool {
        self.tris.is_empty() || self.pos.is_empty()
    }
}
