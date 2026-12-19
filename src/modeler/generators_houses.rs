//! Procedural Japanese two-storey house emitted as FormFrame `.mm` source: one local-space
//! asset, Y up, metres, centred on X/Z, ground at y=0, street facade facing +Z at z=3.
#![allow(clippy::too_many_arguments)]

use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Timber,
    Stucco,
    Modern,
}

#[derive(Clone, Copy, PartialEq)]
enum Roof {
    GableX,
    GableZ,
    Hip,
    Shed,
    Flat,
}

#[derive(Clone, Copy, PartialEq)]
enum Finish {
    Kawara,
    Slate,
    Seam,
}

#[derive(Clone, Copy)]
enum Shutter {
    None,
    Roll(f64),
    Amado(f64),
    Lattice,
    Grille,
}

/// Modeled wall construction layered over the plain wall boxes.
#[derive(Clone, Copy)]
enum Facing {
    Plain,
    /// Exposed posts and a tie rail over plaster.
    Posts,
    /// Waist-high lapped boards with battens and a cap.
    Boards,
    /// Raised plaster base course and corner pilasters.
    Bands,
    /// Broad raised plaster courses separated by grooves.
    Courses,
}

#[derive(Clone, Copy)]
enum Edge {
    X0,
    X1,
    Z0,
    Z1,
}

const WALL: usize = 0;
const WALL2: usize = 1;
const BASE: usize = 2;
const ROOF: usize = 3;
const TRIM: usize = 4;
const FRAME: usize = 5;
const WOOD: usize = 6;
const GLASS: usize = 7;
const WARM: usize = 8;
const LAMP: usize = 9;
const METAL: usize = 10;
const DARK: usize = 11;
const APPL: usize = 12;
const TILE: usize = 13;
const SHUT: usize = 14;
const NMAT: usize = 15;

struct Rng(u32);

impl Rng {
    fn new(seed: u32, style: &str) -> Self {
        let h = style.bytes().fold(0x811c_9dc5u32, |h, b| {
            (h ^ b as u32).wrapping_mul(0x0100_0193)
        });
        let mut r = Rng((seed.wrapping_mul(0x9e37_79b1) ^ h) | 1);
        for _ in 0..4 {
            r.next();
        }
        r
    }
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 8) as f64 / 16_777_216.0
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
    fn chance(&mut self, p: f64) -> bool {
        self.f() < p
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.next() as usize % xs.len()]
    }
}

fn n(v: f64) -> String {
    let s = format!("{v:.3}");
    if s == "-0.000" { "0.000".into() } else { s }
}

/// A wall plane: `dir` 0 faces +Z, 2 faces -Z, 1 faces +X, -1 faces -X; `at` is the plane coordinate.
/// Facade-local `u` runs along the wall, `nn` outward from it.
#[derive(Clone, Copy, PartialEq)]
struct Face {
    dir: i8,
    at: f64,
}

impl Face {
    fn xz(self, u: f64, nn: f64) -> (f64, f64) {
        match self.dir {
            0 => (u, self.at + nn),
            2 => (-u, self.at - nn),
            1 => (self.at + nn, -u),
            _ => (self.at - nn, u),
        }
    }
    fn u_of(self, c: f64) -> f64 {
        match self.dir {
            0 | -1 => c,
            _ => -c,
        }
    }
    fn along_x(self) -> bool {
        self.dir == 0 || self.dir == 2
    }
}

struct B {
    parts: Vec<Vec<String>>,
    /// Every window's wall and occupied [u0, u1, y0, y1], so wall relief can stop around it.
    openings: Vec<(Face, [f64; 4])>,
}

impl B {
    fn put(&mut self, m: usize, s: String) {
        self.parts[m].push(s);
    }
    fn bx(&mut self, m: usize, w: f64, h: f64, d: f64, x: f64, y: f64, z: f64) {
        self.put(
            m,
            format!(
                "box({},{},{},segs=1) | move({},{},{})",
                n(w),
                n(h),
                n(d),
                n(x),
                n(y),
                n(z)
            ),
        );
    }
    fn bxr(&mut self, m: usize, w: f64, h: f64, d: f64, rx: f64, rz: f64, x: f64, y: f64, z: f64) {
        self.put(
            m,
            format!(
                "box({},{},{},segs=1) | rot({},0,{}) | move({},{},{})",
                n(w),
                n(h),
                n(d),
                n(rx),
                n(rz),
                n(x),
                n(y),
                n(z)
            ),
        );
    }
    fn cy(&mut self, m: usize, r: f64, h: f64, axis: &str, x: f64, y: f64, z: f64) {
        self.put(
            m,
            format!(
                "cyl({},{},segs=8,axis=\"{axis}\") | move({},{},{})",
                n(r),
                n(h),
                n(x),
                n(y),
                n(z)
            ),
        );
    }
    fn fb(&mut self, m: usize, f: Face, u: f64, y: f64, nn: f64, wu: f64, h: f64, dn: f64) {
        let (x, z) = f.xz(u, nn);
        if f.along_x() {
            self.bx(m, wu, h, dn, x, y, z)
        } else {
            self.bx(m, dn, h, wu, x, y, z)
        }
    }
    fn fc(&mut self, m: usize, f: Face, u: f64, y: f64, nn: f64, r: f64, len: f64, along: char) {
        let (x, z) = f.xz(u, nn);
        let axis = match (along, f.along_x()) {
            ('y', _) => "y",
            ('u', true) | ('n', false) => "x",
            _ => "z",
        };
        self.cy(m, r, len, axis, x, y, z)
    }
}

fn quad(x0: f64, x1: f64, z0: f64, z1: f64) -> String {
    format!(
        "[({},{}),({},{}),({},{}),({},{})]",
        n(x0),
        n(z0),
        n(x1),
        n(z0),
        n(x1),
        n(z1),
        n(x0),
        n(z1)
    )
}

/// Right-angled prism on the rectangle, rising `rise` at the `high` edge and zero at the opposite one.
fn wedge(b: &mut B, m: usize, x0: f64, x1: f64, z0: f64, z1: f64, y: f64, rise: f64, high: Edge) {
    let e = 0.01;
    let (a0, a1, c0, c1) = match high {
        Edge::X0 => (x0, x0 + e, z0, z1),
        Edge::X1 => (x1 - e, x1, z0, z1),
        Edge::Z0 => (x0, x1, z0, z0 + e),
        Edge::Z1 => (x0, x1, z1 - e, z1),
    };
    b.put(
        m,
        format!(
            "loft([(0,{}),({},{})]) | move(0,{},0)",
            quad(x0, x1, z0, z1),
            n(rise),
            quad(a0, a1, c0, c1),
            n(y)
        ),
    );
}

/// One pitched roof plane. `u` is the horizontal coordinate across the slope (z when `ax`, else x),
/// `v` runs along the ridge. Top surface passes through (`u0`, `top`) and falls by `sl` per metre in
/// direction `a`; the plane spans horizontal distance `h0..l` from `u0`.
struct Slope {
    ax: bool,
    cx: f64,
    vc: f64,
    u0: f64,
    a: f64,
    top: f64,
    sl: f64,
    h0: f64,
    l: f64,
    len_v: f64,
}

impl Slope {
    fn at(&self, u: f64, v: f64) -> (f64, f64) {
        if self.ax {
            (self.cx + self.vc + v, u)
        } else {
            (self.cx + u, self.vc + v)
        }
    }
    fn pt(&self, hd: f64, lift: f64) -> (f64, f64) {
        let th = self.sl.atan();
        (
            self.u0 + self.a * (hd + lift * th.sin()),
            self.top - hd * self.sl + lift * th.cos(),
        )
    }
    fn tilt(&self, b: &mut B, m: usize, du: f64, h: f64, dv: f64, hd: f64, lift: f64, v: f64) {
        let (u, y) = self.pt(hd, lift);
        let (x, z) = self.at(u, v);
        let deg = self.a * self.sl.atan().to_degrees();
        if self.ax {
            b.bxr(m, dv, h, du, deg, 0.0, x, y, z)
        } else {
            b.bxr(m, du, h, dv, 0.0, -deg, x, y, z)
        }
    }
    fn straight(&self, b: &mut B, m: usize, du: f64, h: f64, dv: f64, u: f64, y: f64) {
        let (x, z) = self.at(u, 0.0);
        if self.ax {
            b.bx(m, dv, h, du, x, y, z)
        } else {
            b.bx(m, du, h, dv, x, y, z)
        }
    }
    fn len(&self) -> f64 {
        (self.l - self.h0) / self.sl.atan().cos()
    }
    /// Slab, surface relief, eave fascia and gutter; returns the gutter's (u, y).
    fn side(&self, b: &mut B, fin: Finish, t: f64, gm: usize) -> (f64, f64) {
        let c = self.sl.atan().cos();
        let len = self.len();
        let mid = (self.h0 + self.l) / 2.0;
        self.tilt(b, ROOF, len, t, self.len_v, mid, -t / 2.0, 0.0);
        let ribs = |b: &mut B, sp: f64, w: f64, h: f64| {
            let k = (self.len_v / sp) as usize;
            for i in 0..k {
                let v = self.len_v * ((i as f64 + 0.5) / k as f64 - 0.5);
                self.tilt(b, ROOF, len, h, w, mid, h / 2.0, v);
            }
        };
        let courses = |b: &mut B, sp: f64, w: f64, h: f64| {
            for j in 1..(len / sp) as usize {
                self.tilt(
                    b,
                    ROOF,
                    w,
                    h,
                    self.len_v,
                    self.h0 + j as f64 * sp * c,
                    h / 2.0,
                    0.0,
                );
            }
        };
        match fin {
            Finish::Kawara => {
                ribs(b, 0.265, 0.1, 0.045);
                courses(b, 0.28, 0.05, 0.065);
            }
            Finish::Slate => courses(b, 0.23, 0.03, 0.02),
            Finish::Seam => ribs(b, 0.42, 0.025, 0.035),
        }
        let axis = if self.ax { "x" } else { "z" };
        if fin == Finish::Kawara {
            let (u, y) = self.pt(self.l, 0.03);
            let (x, z) = self.at(u, 0.0);
            b.cy(ROOF, 0.05, self.len_v, axis, x, y, z);
        }
        let ye = self.top - self.l * self.sl;
        let ue = self.u0 + self.a * self.l;
        let tv = t / c;
        self.straight(
            b,
            TRIM,
            0.035,
            tv + 0.1,
            self.len_v + 0.02,
            ue + self.a * 0.0175,
            ye + 0.01 - (tv + 0.1) / 2.0,
        );
        let (ug, yg) = (ue + self.a * 0.09, ye - tv + 0.01);
        let (x, z) = self.at(ug, 0.0);
        b.cy(gm, 0.055, self.len_v, axis, x, yg, z);
        (ug, yg)
    }
    /// Exposed rafters under the slab; walls hide all but the eaves.
    fn rafters(&self, b: &mut B, t: f64) {
        let k = (self.len_v / 0.5) as usize;
        for i in 0..k {
            self.tilt(
                b,
                WOOD,
                self.len() - 0.04,
                0.07,
                0.05,
                (self.h0 + self.l) / 2.0,
                -t - 0.035,
                self.len_v * ((i as f64 + 0.5) / k as f64 - 0.5),
            );
        }
    }
    fn barges(&self, b: &mut B, t: f64) {
        for e in [-1.0, 1.0] {
            let v = e * (self.len_v / 2.0 + 0.02);
            self.tilt(
                b,
                TRIM,
                self.len() + 0.03,
                t + 0.14,
                0.04,
                (self.h0 + self.l) / 2.0,
                -t / 2.0 - 0.04,
                v,
            );
        }
    }
}

/// Glazed opening with frame, sill and shutter hardware; returns the occupied [u0, u1, y0, y1].
fn window(
    b: &mut B,
    f: Face,
    u: f64,
    y0: f64,
    w: f64,
    h: f64,
    panes: usize,
    lit: bool,
    sh: Shutter,
    shoji: bool,
    tob: usize,
) -> [f64; 4] {
    let yc = y0 + h / 2.0;
    b.fb(if lit { WARM } else { GLASS }, f, u, yc, 0.012, w, h, 0.024);
    for s in [-1.0, 1.0] {
        b.fb(
            FRAME,
            f,
            u,
            yc + s * (h / 2.0 + 0.025),
            0.04,
            w + 0.1,
            0.05,
            0.08,
        );
        b.fb(FRAME, f, u + s * (w / 2.0 + 0.025), yc, 0.04, 0.05, h, 0.08);
    }
    let pw = w / panes as f64;
    for i in 1..panes {
        let nn = if i % 2 == 1 { 0.05 } else { 0.035 };
        b.fb(
            FRAME,
            f,
            u - w / 2.0 + pw * i as f64,
            yc,
            nn,
            0.045,
            h,
            0.03,
        );
    }
    b.fb(METAL, f, u, y0 - 0.065, 0.06, w + 0.16, 0.025, 0.12);
    if shoji {
        for i in 1..3 {
            b.fb(WOOD, f, u, y0 + h * i as f64 / 3.0, 0.03, w, 0.018, 0.012);
        }
        for i in 0..panes {
            b.fb(
                WOOD,
                f,
                u - w / 2.0 + pw * (i as f64 + 0.5),
                yc,
                0.03,
                0.018,
                h,
                0.012,
            );
        }
    }
    let (mut u0, mut u1, mut y1) = (u - w / 2.0 - 0.1, u + w / 2.0 + 0.1, y0 + h + 0.1);
    match sh {
        Shutter::None => {}
        Shutter::Roll(fr) => {
            b.fb(SHUT, f, u, y0 + h + 0.18, 0.13, w + 0.22, 0.26, 0.26);
            for s in [-1.0, 1.0] {
                b.fb(SHUT, f, u + s * (w / 2.0 + 0.06), yc, 0.05, 0.06, h, 0.1);
            }
            let hh = h * fr;
            if hh > 0.05 {
                let top = y0 + h + 0.05;
                b.fb(SHUT, f, u, top - hh / 2.0, 0.07, w + 0.06, hh, 0.015);
                let k = ((hh / 0.1) as usize).min(14);
                for i in 1..=k {
                    b.fb(
                        DARK,
                        f,
                        u,
                        top - i as f64 * hh / (k + 1) as f64,
                        0.079,
                        w + 0.05,
                        0.008,
                        0.004,
                    );
                }
            }
            u0 -= 0.05;
            u1 += 0.05;
            y1 = y0 + h + 0.33;
        }
        Shutter::Amado(side) => {
            let tw = pw + 0.1;
            let c = u + side * (w / 2.0 + 0.05 + tw / 2.0);
            b.fb(tob, f, c, yc + 0.02, 0.11, tw, h + 0.25, 0.22);
            for i in 1..4 {
                b.fb(
                    DARK,
                    f,
                    c - tw / 2.0 + tw * i as f64 / 4.0,
                    yc + 0.02,
                    0.222,
                    0.012,
                    h + 0.2,
                    0.004,
                );
            }
            for y in [y0 + h + 0.08, y0 - 0.02] {
                b.fb(
                    tob,
                    f,
                    u + side * tw / 2.0,
                    y,
                    0.08,
                    w + tw + 0.1,
                    0.05,
                    0.16,
                );
            }
            if side > 0.0 {
                u1 += tw + 0.05
            } else {
                u0 -= tw + 0.05
            }
            y1 = y0 + h + 0.2;
        }
        Shutter::Lattice => {
            let k = ((w / 0.075) as usize).max(2);
            for i in 0..=k {
                b.fb(
                    WOOD,
                    f,
                    u - w / 2.0 + w * i as f64 / k as f64,
                    yc,
                    0.11,
                    0.025,
                    h + 0.08,
                    0.04,
                );
            }
            for s in [-1.0, 1.0] {
                b.fb(
                    WOOD,
                    f,
                    u,
                    yc + s * (h / 2.0 + 0.065),
                    0.1,
                    w + 0.14,
                    0.05,
                    0.1,
                );
                b.fb(
                    WOOD,
                    f,
                    u + s * (w / 2.0 + 0.07),
                    yc,
                    0.09,
                    0.05,
                    h + 0.18,
                    0.18,
                );
            }
            u0 -= 0.05;
            u1 += 0.05;
            y1 = y0 + h + 0.15;
        }
        Shutter::Grille => {
            let k = ((h / 0.11) as usize).max(3);
            for i in 1..k {
                b.fb(
                    FRAME,
                    f,
                    u,
                    y0 + h * i as f64 / k as f64,
                    0.11,
                    w + 0.06,
                    0.02,
                    0.02,
                );
            }
            for s in [-1.0, 1.0] {
                b.fb(
                    FRAME,
                    f,
                    u + s * (w / 2.0 + 0.03),
                    yc,
                    0.065,
                    0.03,
                    h + 0.06,
                    0.13,
                );
            }
        }
    }
    let open = [u0, u1, y0 - 0.1, y1];
    b.openings.push((f, open));
    open
}

fn choose_shutter(
    r: &mut Rng,
    st: Style,
    door: bool,
    room_l: f64,
    room_r: f64,
    w: f64,
    panes: usize,
) -> Shutter {
    let opts: &[u8] = match st {
        Style::Timber => &[0, 1, 1, 2, 3],
        Style::Stucco => &[0, 2, 2, 4],
        Style::Modern => &[0, 0, 2, 4],
    };
    match r.pick(opts) {
        0 => Shutter::None,
        1 if room_l.max(room_r) > w / panes as f64 + 0.3 => {
            Shutter::Amado(if room_r >= room_l { 1.0 } else { -1.0 })
        }
        3 if !door => Shutter::Lattice,
        4 if !door => Shutter::Grille,
        _ => Shutter::Roll(if r.chance(0.35) {
            0.0
        } else {
            r.range(0.12, 0.9)
        }),
    }
}

/// Vertical cladding battens/ribs across a wall region, interrupted by openings.
fn cladding(
    b: &mut B,
    m: usize,
    f: Face,
    u0: f64,
    u1: f64,
    ya: f64,
    yb: f64,
    sp: f64,
    wu: f64,
    dn: f64,
    holes: &[[f64; 4]],
) {
    let k = ((u1 - u0) / sp).round().max(1.0) as usize;
    for i in 0..k {
        let u = u0 + (u1 - u0) * (i as f64 + 0.5) / k as f64;
        let cuts = holes.iter().filter(|hl| u > hl[0] && u < hl[1]);
        for (a, c) in clear_spans(ya, yb, cuts.map(|hl| (hl[2], hl[3]))) {
            b.fb(m, f, u, (a + c) / 2.0, dn / 2.0, wu, c - a, dn);
        }
    }
}

/// The parts of `a..c` left outside every cut, dropping slivers next to a cut.
fn clear_spans(a: f64, c: f64, cuts: impl Iterator<Item = (f64, f64)>) -> Vec<(f64, f64)> {
    cuts.fold(vec![(a, c)], |segs, (lo, hi)| {
        segs.into_iter()
            .flat_map(|(a, c)| [(a, c.min(lo)), (a.max(hi), c)])
            .filter(|(a, c)| c - a > 0.08)
            .collect()
    })
}

/// Horizontal relief strip centred on `y`, interrupted by openings.
fn rail(
    b: &mut B,
    m: usize,
    f: Face,
    u0: f64,
    u1: f64,
    y: f64,
    h: f64,
    dn: f64,
    holes: &[[f64; 4]],
) {
    let cuts = holes
        .iter()
        .filter(|hl| y + h / 2.0 > hl[2] && y - h / 2.0 < hl[3]);
    for (a, c) in clear_spans(u0, u1, cuts.map(|hl| (hl[0], hl[1]))) {
        b.fb(m, f, (a + c) / 2.0, y, dn / 2.0, c - a, h, dn);
    }
}

fn downpipe(b: &mut B, m: usize, f: Face, u: f64, y_top: f64, reach: f64) {
    b.fc(m, f, u, y_top / 2.0, 0.045, 0.035, y_top, 'y');
    if reach > 0.09 {
        b.fc(
            m,
            f,
            u,
            y_top,
            (0.045 + reach) / 2.0,
            0.03,
            reach - 0.045,
            'n',
        );
    }
    for y in [0.9, y_top * 0.55, y_top - 0.4] {
        b.fb(m, f, u, y, 0.03, 0.05, 0.03, 0.06);
    }
}

pub(super) fn generate(seed: u32, style: &str) -> String {
    let st = match style {
        "timber" => Style::Timber,
        "modern" => Style::Modern,
        _ => Style::Stucco,
    };
    let mut r = Rng::new(seed, style);
    let tag = format!(
        "{}{seed}",
        match st {
            Style::Timber => "t",
            Style::Stucco => "s",
            Style::Modern => "m",
        }
    );
    let mut b = B {
        parts: vec![Vec::new(); NMAT],
        openings: Vec::new(),
    };

    // Massing: main two-storey block plus a side wing recessed from the street for the entry.
    let w_all = r.range(6.4, 7.3);
    let hp = 0.4;
    let h1 = r.range(2.75, 3.0);
    let f2 = hp + h1;
    let h_top = f2 + h1 - 0.05;
    let s = if r.chance(0.5) { 1.0 } else { -1.0 };
    let ww = r.range(2.0, 2.8);
    let rz = r.range(0.55, 1.4);
    let zw = 3.0 - rz;
    let roof = match st {
        Style::Timber => r.pick(&[Roof::GableX, Roof::GableX, Roof::GableZ, Roof::Hip]),
        Style::Stucco => r.pick(&[Roof::GableX, Roof::Hip, Roof::Hip, Roof::Shed, Roof::GableZ]),
        Style::Modern => r.pick(&[Roof::Shed, Roof::Shed, Roof::Flat, Roof::GableZ]),
    };
    let fin = match st {
        Style::Timber => Finish::Kawara,
        Style::Stucco if r.chance(0.3) => Finish::Kawara,
        Style::Stucco => Finish::Slate,
        Style::Modern => Finish::Seam,
    };
    let wing_two = r.chance(0.45);
    let hw = if wing_two { h_top } else { f2 + 0.3 };
    let xi = s * (w_all / 2.0 - ww);
    let xo = s * w_all / 2.0;
    let (mx0, mx1) = if s > 0.0 {
        (-w_all / 2.0, xi)
    } else {
        (xi, w_all / 2.0)
    };
    let (wx0, wx1) = (xi.min(xo), xi.max(xo));
    let mw = mx1 - mx0;
    let mcx = (mx0 + mx1) / 2.0;
    let wcx = (xi + xo) / 2.0;
    let accent = r.pick(&[0u8, 1, 1, 2]);
    let wing_m = if accent == 2 { WALL2 } else { WALL };
    let gm = if st == Style::Stucco { METAL } else { TRIM };
    let tob = if st == Style::Timber { WOOD } else { SHUT };

    let mut mats = vec![(String::new(), "#000000", 0.0, 0.5); NMAT];
    mats[WALL] = (
        format!("plaster_{tag}_a"),
        match st {
            Style::Timber => r.pick(&["#d9cfbd", "#cfc6b4", "#e0d6c3"]),
            Style::Stucco => r.pick(&["#d6cab4", "#c9c3b6", "#e2dccf", "#bfb19a", "#d3c2a6"]),
            Style::Modern => r.pick(&["#e4e2dd", "#b9b8b4", "#d8d4cc", "#9c9a96"]),
        },
        0.0,
        0.92,
    );
    mats[WALL2] = match st {
        Style::Timber => (
            format!("h_{tag}_cedar"),
            r.pick(&["#3a2a20", "#4a3526", "#2b2420"]),
            0.0,
            0.8,
        ),
        Style::Stucco => (
            format!("plaster_{tag}_b"),
            r.pick(&["#a59c90", "#8d8478", "#cdbfa8", "#7f766c"]),
            0.0,
            0.9,
        ),
        Style::Modern => (
            format!("h_{tag}_siding"),
            r.pick(&["#3d4044", "#2e3033", "#5a5d60"]),
            0.55,
            0.42,
        ),
    };
    mats[BASE] = (
        format!("h_{tag}_base"),
        r.pick(&["#8b877e", "#7d7a74", "#918d85"]),
        0.0,
        0.95,
    );
    mats[ROOF] = match fin {
        Finish::Kawara => (
            format!("h_{tag}_kawara"),
            r.pick(&["#41454c", "#4b4f57", "#3a3d42"]),
            0.15,
            0.45,
        ),
        Finish::Slate => (
            format!("h_{tag}_slate"),
            r.pick(&["#3c3d40", "#4a3c34", "#2f3a36"]),
            0.05,
            0.6,
        ),
        Finish::Seam => (
            format!("h_{tag}_seam"),
            r.pick(&["#5d6064", "#3a3c3f", "#6e6f6c"]),
            0.6,
            0.38,
        ),
    };
    mats[TRIM] = match st {
        Style::Timber => (format!("h_{tag}_trim"), "#2d241e", 0.0, 0.7),
        Style::Stucco => (
            format!("h_{tag}_trim"),
            r.pick(&["#3a3835", "#e9e6df", "#5b4a3c"]),
            0.1,
            0.6,
        ),
        Style::Modern => (format!("h_{tag}_trim"), "#232427", 0.3, 0.5),
    };
    mats[FRAME] = (
        format!("h_{tag}_sash"),
        match st {
            Style::Timber => r.pick(&["#3a3029", "#4a4038"]),
            Style::Stucco => r.pick(&["#3d3a36", "#a8a9a6", "#2b2a29"]),
            Style::Modern => r.pick(&["#1f2022", "#2b2b2c"]),
        },
        0.45,
        0.35,
    );
    mats[WOOD] = (
        format!("h_{tag}_wood"),
        match st {
            Style::Timber => "#6e4c33",
            Style::Stucco => "#7a5a3e",
            Style::Modern => "#8a6a4a",
        },
        0.0,
        0.65,
    );
    mats[GLASS] = (format!("hglass_{tag}"), "#1d2530", 0.85, 0.06);
    mats[WARM] = (
        format!("winh_{tag}_room"),
        r.pick(&["#ffb15e", "#ffc47f", "#ffd59e"]),
        0.0,
        0.5,
    );
    mats[LAMP] = (format!("winh_{tag}_lamp"), "#ffe3b3", 0.0, 0.4);
    mats[METAL] = (format!("h_{tag}_metal"), "#8e8f8c", 0.6, 0.4);
    mats[DARK] = (format!("h_{tag}_dark"), "#1a1a1b", 0.2, 0.6);
    mats[APPL] = (format!("h_{tag}_appliance"), "#d2d1ca", 0.1, 0.55);
    mats[TILE] = (
        format!("h_{tag}_tile"),
        r.pick(&["#5a5753", "#6c655c", "#3f3e3c"]),
        0.0,
        0.7,
    );
    mats[SHUT] = (
        format!("h_{tag}_shutter"),
        r.pick(&["#6f7172", "#8a8478", "#4c4a47"]),
        0.5,
        0.45,
    );

    // Walls, plinth, flashing bands, corner boards.
    if accent == 1 {
        b.bx(WALL2, mw, f2 - hp, 6.0, mcx, (hp + f2) / 2.0, 0.0);
        b.bx(WALL, mw, h_top - f2, 6.0, mcx, (f2 + h_top) / 2.0, 0.0);
    } else {
        b.bx(WALL, mw, h_top - hp, 6.0, mcx, (hp + h_top) / 2.0, 0.0);
    }
    b.bx(
        wing_m,
        ww,
        hw - hp,
        3.0 + zw,
        wcx,
        (hp + hw) / 2.0,
        (zw - 3.0) / 2.0,
    );
    b.bx(BASE, mw + 0.04, hp, 6.04, mcx, hp / 2.0, 0.0);
    b.bx(
        BASE,
        ww + 0.04,
        hp,
        3.04 + zw,
        wcx,
        hp / 2.0,
        (zw - 3.0) / 2.0,
    );
    b.bx(TRIM, mw + 0.06, 0.035, 6.06, mcx, hp + 0.015, 0.0);
    b.bx(
        TRIM,
        ww + 0.06,
        0.035,
        3.06 + zw,
        wcx,
        hp + 0.015,
        (zw - 3.0) / 2.0,
    );
    if accent == 1 || st == Style::Timber {
        b.bx(TRIM, mw + 0.05, 0.09, 6.05, mcx, f2, 0.0);
    }
    if st != Style::Stucco {
        for x in [mx0, mx1] {
            b.bx(TRIM, 0.07, h_top - hp, 0.07, x, (hp + h_top) / 2.0, 3.0);
        }
        b.bx(TRIM, 0.07, hw - hp, 0.07, xo, (hp + hw) / 2.0, zw);
    }
    // Underfloor vents in the plinth.
    for i in 0..2 {
        let x = mx0 + mw * (0.25 + 0.5 * i as f64);
        b.bx(DARK, 0.3, 0.1, 0.02, x, 0.22, 3.025);
    }

    let fm = Face { dir: 0, at: 3.0 };
    let fwf = Face { dir: 0, at: zw };
    let mut holes_m: Vec<[f64; 4]> = Vec::new();
    let mut holes_w: Vec<[f64; 4]> = Vec::new();
    let mut ac_done = false;

    // Ground floor living-room opening.
    let tall = r.chance(0.6);
    let gw = r.range(1.6, 2.7).min(mw - 1.0);
    let gp = if gw > 2.1 { 4 } else { 2 };
    let gu = mcx + (r.f() - 0.5) * (mw - gw - 1.0).max(0.0);
    let (gy, gh) = if tall {
        (hp + 0.05, 2.0)
    } else {
        (hp + 0.8, 1.2)
    };
    let sh = choose_shutter(
        &mut r,
        st,
        tall,
        gu - gw / 2.0 - mx0 - 0.05,
        mx1 - gu - gw / 2.0 - 0.05,
        gw,
        gp,
    );
    let lit = r.chance(0.45);
    holes_m.push(window(
        &mut b,
        fm,
        gu,
        gy,
        gw,
        gh,
        gp,
        lit,
        sh,
        lit && st == Style::Timber && !tall,
        tob,
    ));
    if tall {
        if st == Style::Timber || r.chance(0.3) {
            // Wooden deck (engawa) on a recessed dark base.
            b.bx(DARK, gw + 0.3, hp - 0.1, 0.8, gu, (hp - 0.1) / 2.0, 3.42);
            for i in 0..6 {
                b.bx(
                    WOOD,
                    gw + 0.4,
                    0.04,
                    0.14,
                    gu,
                    hp - 0.08,
                    3.08 + 0.15 * i as f64,
                );
            }
        } else {
            b.bx(
                BASE,
                gw + 0.2,
                hp - 0.15,
                0.45,
                gu,
                (hp - 0.15) / 2.0,
                3.245,
            );
        }
    }

    // Upper floor street elevation.
    let pattern = match st {
        Style::Modern => r.pick(&[0u8, 2, 2, 1, 3]),
        Style::Timber => r.pick(&[0u8, 0, 1, 1, 3]),
        Style::Stucco => r.pick(&[0u8, 0, 1, 3]),
    };
    match pattern {
        0 => {
            let bw = r.range(2.6, 4.6).min(mw - 0.5);
            let bcx = mcx + (r.f() - 0.5) * (mw - 0.5 - bw);
            let bd = r.range(0.85, 1.25);
            let zb = 3.0 + bd;
            let dw = (bw - 0.9).min(r.range(1.6, 2.4));
            let du = bcx + (r.f() - 0.5) * (bw - 0.9 - dw);
            let dp = if dw > 2.1 { 4 } else { 2 };
            let sh = choose_shutter(
                &mut r,
                st,
                true,
                du - dw / 2.0 - mx0 - 0.05,
                mx1 - du - dw / 2.0 - 0.05,
                dw,
                dp,
            );
            let lit = r.chance(0.4);
            window(&mut b, fm, du, f2 + 0.02, dw, 2.0, dp, lit, sh, false, tob);
            let solid = st == Style::Modern || (st == Style::Stucco && r.chance(0.5));
            if solid {
                b.bx(WALL, bw, 0.2, bd, bcx, f2 - 0.15, 3.0 + bd / 2.0);
                b.bx(WALL, bw, 1.3, 0.12, bcx, f2 + 0.4, zb - 0.06);
                b.bx(TRIM, bw + 0.03, 0.04, 0.15, bcx, f2 + 1.07, zb - 0.06);
                for e in [-1.0, 1.0] {
                    let x = bcx + e * (bw / 2.0 - 0.06);
                    b.bx(
                        WALL,
                        0.12,
                        1.3,
                        bd - 0.12,
                        x,
                        f2 + 0.4,
                        3.0 + (bd - 0.12) / 2.0,
                    );
                    b.bx(
                        TRIM,
                        0.15,
                        0.04,
                        bd - 0.12,
                        x,
                        f2 + 1.07,
                        3.0 + (bd - 0.12) / 2.0,
                    );
                }
            } else {
                let (rm, sp, bwid) = if st == Style::Timber {
                    (WOOD, 0.12, 0.07)
                } else {
                    (FRAME, 0.11, 0.025)
                };
                b.bx(
                    if st == Style::Timber { WOOD } else { WALL },
                    bw,
                    0.2,
                    bd,
                    bcx,
                    f2 - 0.15,
                    3.0 + bd / 2.0,
                );
                b.bx(TRIM, bw + 0.02, 0.22, 0.03, bcx, f2 - 0.15, zb + 0.015);
                for y in [f2 + 1.0, f2 + 0.05] {
                    b.bx(rm, bw, 0.05, 0.07, bcx, y, zb - 0.035);
                }
                let k = (bw / sp) as usize;
                for i in 0..k {
                    let x = bcx - bw / 2.0 + bw * (i as f64 + 0.5) / k as f64;
                    b.bx(rm, bwid, 0.95, 0.025, x, f2 + 0.525, zb - 0.035);
                }
                let k2 = ((bd - 0.07) / sp) as usize;
                for e in [-1.0, 1.0] {
                    let x = bcx + e * (bw / 2.0 - 0.035);
                    b.bx(rm, 0.06, 1.05, 0.06, x, f2 + 0.475, zb - 0.03);
                    b.bx(rm, 0.07, 0.05, bd, x, f2 + 1.0, 3.0 + bd / 2.0);
                    for i in 0..k2 {
                        let z = 3.0 + (bd - 0.07) * (i as f64 + 0.5) / k2 as f64;
                        b.bx(rm, 0.025, 0.95, bwid, x, f2 + 0.525, z);
                    }
                }
            }
            if st == Style::Timber || r.chance(0.4) {
                for e in [-1.0, 1.0] {
                    let x = bcx + e * (bw / 2.0 - 0.08);
                    b.bx(
                        if st == Style::Timber { WOOD } else { FRAME },
                        0.1,
                        f2 - 0.25,
                        0.1,
                        x,
                        (f2 - 0.25) / 2.0,
                        zb - 0.08,
                    );
                    b.bx(BASE, 0.2, 0.08, 0.2, x, 0.04, zb - 0.08);
                }
            }
            // Laundry pole on wall brackets.
            for e in [-1.0, 1.0] {
                b.bx(
                    METAL,
                    0.03,
                    0.03,
                    0.6,
                    bcx + e * (bw / 2.0 - 0.3),
                    f2 + 2.15,
                    3.3,
                );
            }
            b.cy(METAL, 0.018, bw - 0.4, "x", bcx, f2 + 2.13, 3.55);
            // Outdoor AC unit on the balcony floor if it clears the door.
            let side_room = (bw - dw) / 2.0 - (du - bcx).abs();
            if side_room > 0.95 {
                let e = if du > bcx { -1.0 } else { 1.0 };
                let x = bcx + e * (bw / 2.0 - 0.55);
                b.bx(APPL, 0.78, 0.55, 0.28, x, f2 + 0.255, 3.16);
                b.cy(DARK, 0.19, 0.012, "z", x - 0.1, f2 + 0.255, 3.305);
                b.bx(APPL, 0.08, 0.5, 0.08, x + 0.3, f2 + 0.78, 3.04);
                ac_done = true;
            }
        }
        1 => {
            let fit = |w: f64| w.min(mw * 0.4);
            let (wa, wb) = (fit(r.range(0.9, 1.7)), fit(r.range(0.7, 1.5)));
            let ha = r.range(1.0, 1.35);
            let (yb, hb) = if r.chance(0.35) {
                (f2 + 1.3, 0.6)
            } else {
                (f2 + 0.85, ha)
            };
            let ua = mx0 + mw * 0.27;
            let ub = mx1 - mw * 0.27;
            for (u, w, y0, h, rl, rr) in [
                (ua, wa, f2 + 0.85, ha, ua - wa / 2.0 - mx0, 0.0),
                (ub, wb, yb, hb, 0.0, mx1 - ub - wb / 2.0),
            ] {
                let p = if w > 1.2 { 2 } else { 1 };
                let sh = choose_shutter(&mut r, st, false, rl - 0.05, rr - 0.05, w, p);
                let lit = r.chance(0.4);
                window(
                    &mut b,
                    fm,
                    u,
                    y0,
                    w,
                    h,
                    p,
                    lit,
                    sh,
                    lit && st == Style::Timber,
                    tob,
                );
            }
        }
        2 => {
            let w = mw - r.range(0.8, 1.5);
            let h = r.range(0.5, 0.85);
            let y0 = f2 + 1.3;
            let lit = r.chance(0.4);
            window(
                &mut b,
                fm,
                mcx,
                y0,
                w,
                h,
                (w / 0.9).ceil() as usize,
                lit,
                Shutter::None,
                false,
                tob,
            );
            b.bx(TRIM, w + 0.3, 0.05, 0.5, mcx, y0 + h + 0.14, 3.25);
        }
        _ => {
            let w = r.range(0.45, 0.8);
            let h = if r.chance(0.5) { w } else { 1.15 };
            let gap = (mw / 3.0).min(1.4);
            let sh = if r.chance(0.5) {
                Shutter::Grille
            } else {
                Shutter::None
            };
            for i in 0..3 {
                let lit = r.chance(0.35);
                window(
                    &mut b,
                    fm,
                    mcx + (i as f64 - 1.0) * gap,
                    f2 + 1.0,
                    w,
                    h,
                    1,
                    lit,
                    sh,
                    false,
                    tob,
                );
            }
        }
    }

    // Recessed entry on the wing: porch, door with side light, lamp, intercom, mailbox.
    let e = if r.chance(0.5) { 1.0 } else { -1.0 };
    let du = wcx + e * (ww / 2.0 - 0.35 - 0.46);
    let su = du - e * 0.68;
    let (yd0, dh) = (0.28, 2.1);
    let door_m = if st == Style::Modern && r.chance(0.5) {
        SHUT
    } else {
        WOOD
    };
    b.bx(
        BASE,
        ww - 0.1,
        0.25,
        rz + 0.35,
        wcx,
        0.125,
        zw + (rz + 0.35) / 2.0,
    );
    b.bx(
        TILE,
        ww - 0.16,
        0.02,
        rz + 0.3,
        wcx,
        0.255,
        zw + (rz + 0.3) / 2.0,
    );
    b.bx(BASE, 1.2, 0.12, 0.35, du, 0.06, 3.525);
    b.bx(TILE, 1.16, 0.02, 0.32, du, 0.125, 3.525);
    b.fb(door_m, fwf, du, yd0 + dh / 2.0, 0.03, 0.92, dh, 0.06);
    for i in [-1.0, 0.0, 1.0] {
        b.fb(
            DARK,
            fwf,
            du + i * 0.2,
            yd0 + dh / 2.0,
            0.061,
            0.008,
            dh - 0.25,
            0.004,
        );
    }
    b.fc(METAL, fwf, du - e * 0.34, yd0 + 1.0, 0.11, 0.016, 0.9, 'y');
    for y in [yd0 + 0.6, yd0 + 1.4] {
        b.fb(METAL, fwf, du - e * 0.34, y, 0.08, 0.02, 0.02, 0.05);
    }
    let hall_lit = r.chance(0.5);
    b.fb(
        if hall_lit { WARM } else { GLASS },
        fwf,
        su,
        yd0 + dh / 2.0,
        0.012,
        0.3,
        dh,
        0.024,
    );
    let (ul, ur) = (
        (du - 0.46).min(su - 0.15) - 0.05,
        (du + 0.46).max(su + 0.15) + 0.05,
    );
    b.fb(
        FRAME,
        fwf,
        (ul + ur) / 2.0,
        yd0 + dh + 0.03,
        0.05,
        ur - ul,
        0.06,
        0.1,
    );
    for u in [ul + 0.025, ur - 0.025, du - e * 0.495] {
        b.fb(FRAME, fwf, u, yd0 + dh / 2.0, 0.05, 0.05, dh, 0.1);
    }
    let lu = du + e * 0.63;
    b.fb(TRIM, fwf, lu, 2.05, 0.02, 0.12, 0.22, 0.04);
    b.fb(
        if r.chance(0.75) { LAMP } else { APPL },
        fwf,
        lu,
        2.05,
        0.08,
        0.09,
        0.18,
        0.09,
    );
    b.fb(APPL, fwf, lu, 1.45, 0.02, 0.1, 0.17, 0.035);
    b.fb(DARK, fwf, lu, 1.5, 0.04, 0.05, 0.04, 0.004);
    b.fb(FRAME, fwf, lu, 1.0, 0.06, 0.24, 0.32, 0.12);
    b.fb(DARK, fwf, lu, 1.1, 0.121, 0.18, 0.015, 0.004);
    holes_w.push([ul.min(lu - 0.2), ur.max(lu + 0.2), 0.2, yd0 + dh + 0.15]);
    let far_edge = wcx - e * ww / 2.0;
    let near_edge = if e > 0.0 { ul } else { ur };
    if (near_edge - far_edge).abs() > 0.75 {
        let lit = r.chance(0.3);
        holes_w.push(window(
            &mut b,
            fwf,
            (near_edge + far_edge) / 2.0,
            1.0,
            0.35,
            1.0,
            1,
            lit,
            Shutter::Grille,
            false,
            tob,
        ));
    }
    if wing_two {
        // Entry canopy on brackets; the 1-storey wing gets a lean-to that shelters the door instead.
        let cu = (ul + ur) / 2.0;
        let cy = yd0 + dh + 0.3;
        let (cx, _) = fwf.xz(cu, 0.0);
        b.bx(TRIM, 1.7, 0.08, 0.95, cx, cy, zw + 0.475);
        for k in [-1.0, 1.0] {
            b.bxr(
                TRIM,
                0.04,
                0.5,
                0.04,
                45.0,
                0.0,
                cx + k * 0.7,
                cy - 0.04 - 0.177,
                zw + 0.177,
            );
        }
        let w = r.range(0.6, (ww - 0.9).min(1.4));
        let u = wcx + (r.f() - 0.5) * (ww - w - 0.6);
        let sh = choose_shutter(&mut r, st, false, 0.0, 0.0, w, 2);
        let lit = r.chance(0.4);
        holes_w.push(window(
            &mut b,
            fwf,
            u,
            f2 + 0.9,
            w,
            r.range(0.9, 1.2),
            2,
            lit,
            sh,
            false,
            tob,
        ));
    }

    // Cladding relief on accent walls.
    let clad = match st {
        Style::Timber => Some((TRIM, 0.4, 0.045, 0.02)),
        Style::Modern => Some((WALL2, 0.2, 0.02, 0.015)),
        Style::Stucco => None,
    };
    if let Some((m, sp, wu, dn)) = clad {
        if accent == 1 {
            cladding(
                &mut b,
                m,
                fm,
                mx0 + 0.05,
                mx1 - 0.05,
                hp + 0.04,
                f2 - 0.05,
                sp,
                wu,
                dn,
                &holes_m,
            );
        }
        if accent == 2 {
            cladding(
                &mut b,
                m,
                fwf,
                wx0 + 0.05,
                wx1 - 0.05,
                hp + 0.04,
                hw - 0.05,
                sp,
                wu,
                dn,
                &holes_w,
            );
        }
    }

    // Side elevations: small windows, water heater, AC, meter.
    let fo = Face {
        dir: if s > 0.0 { -1 } else { 1 },
        at: -s * w_all / 2.0,
    };
    let fwo = Face {
        dir: if s > 0.0 { 1 } else { -1 },
        at: xo,
    };
    {
        let z = r.range(-1.2, 1.6);
        let lit = r.chance(0.35);
        let sh = if r.chance(0.5) {
            Shutter::Grille
        } else {
            Shutter::None
        };
        window(
            &mut b,
            fo,
            fo.u_of(z),
            hp + 0.95,
            r.range(0.6, 0.9),
            1.0,
            2,
            lit,
            sh,
            false,
            tob,
        );
        let z = r.range(-1.8, 1.4);
        let w = r.range(0.8, 1.6);
        let sh = choose_shutter(&mut r, st, false, 0.0, 0.0, w, 2);
        let lit = r.chance(0.35);
        window(
            &mut b,
            fo,
            fo.u_of(z),
            f2 + 0.85,
            w,
            1.1,
            2,
            lit,
            sh,
            false,
            tob,
        );
        let u = fo.u_of(-2.2);
        b.fb(APPL, fo, u, 0.95, 0.2, 0.6, 1.8, 0.4);
        b.fc(METAL, fo, u + 0.2, 0.4, 0.41, 0.02, 0.5, 'y');
        if !ac_done {
            let u = fo.u_of(2.0);
            b.fb(BASE, fo, u, 0.05, 0.25, 0.95, 0.1, 0.45);
            b.fb(APPL, fo, u, 0.4, 0.2, 0.8, 0.6, 0.3);
            b.fc(DARK, fo, u - 0.1, 0.4, 0.355, 0.19, 0.012, 'n');
            b.fb(
                APPL,
                fo,
                fo.u_of(2.3),
                (0.6 + f2 + 1.0) / 2.0,
                0.04,
                0.08,
                f2 + 0.4,
                0.08,
            );
        }
        let lit = r.chance(0.3);
        window(
            &mut b,
            fwo,
            fwo.u_of(-2.1),
            hp + 1.0,
            0.6,
            0.9,
            1,
            lit,
            Shutter::Grille,
            false,
            tob,
        );
        if wing_two {
            let lit = r.chance(0.35);
            window(
                &mut b,
                fwo,
                fwo.u_of(-0.9),
                f2 + 0.9,
                0.8,
                1.0,
                2,
                lit,
                Shutter::None,
                false,
                tob,
            );
        }
        b.fb(APPL, fwo, fwo.u_of(zw - 0.9), 1.55, 0.06, 0.28, 0.4, 0.12);
    }

    // Wall construction and opening heads. A separate stream keeps each seed's massing and colors.
    let mut dr = Rng::new(seed ^ 0x5bd1_e995, style);
    let facing = match st {
        Style::Timber if accent == 1 => dr.pick(&[Facing::Posts, Facing::Posts, Facing::Plain]),
        Style::Timber => dr.pick(&[Facing::Posts, Facing::Boards, Facing::Plain]),
        Style::Stucco => dr.pick(&[Facing::Bands, Facing::Courses, Facing::Plain]),
        Style::Modern => dr.pick(&[Facing::Courses, Facing::Boards, Facing::Plain]),
    };
    let head = match st {
        Style::Timber => Some((WOOD, dr.range(0.14, 0.26))),
        Style::Stucco => Some((WALL2, dr.range(0.06, 0.09))),
        Style::Modern => None,
    };
    let openings = std::mem::take(&mut b.openings);
    if let Some((m, dn)) = head {
        for &(f, [u0, u1, _, y1]) in &openings {
            let u = (u0 + u1) / 2.0;
            b.fb(m, f, u, y1 + 0.02, 0.02, u1 - u0, 0.04, 0.04);
            b.fb(m, f, u, y1 + 0.055, dn / 2.0, u1 - u0 + 0.08, 0.03, dn);
        }
    }
    let relief = 0.03;
    let (front0, front1) = (mx0 - relief, mx1 + relief);
    let (ua, ub) = (fwo.u_of(-3.0), fwo.u_of(zw));
    let (side0, side1) = (ua.min(ub), ua.max(ub));
    let main_m = if accent == 1 { WALL2 } else { WALL };
    // Accent walls outside stucco already carry cladding. Fields: face, wall, u0, u1, upper storey.
    let mut panels = vec![
        (fm, WALL, front0, front1, true),
        (fo, WALL, -3.0, 3.0, true),
    ];
    if accent != 1 || st == Style::Stucco {
        panels.push((fm, main_m, front0, front1, false));
        panels.push((fo, main_m, -3.0, 3.0, false));
    }
    if accent != 2 || st == Style::Stucco {
        panels.push((fwo, wing_m, side0, side1, false));
        if wing_two {
            panels.push((fwo, wing_m, side0, side1, true));
            panels.push((fwf, wing_m, wx0 - relief, wx1 + relief, true));
        }
    }
    for (f, m, u0, u1, upper) in panels {
        let (ya, yb) = if upper {
            (f2 + 0.045, h_top - 0.05)
        } else {
            (hp + 0.04, f2 - 0.05)
        };
        let holes: Vec<[f64; 4]> = openings
            .iter()
            .filter(|(of, _)| *of == f)
            .map(|(_, hl)| *hl)
            .collect();
        match facing {
            Facing::Plain => {}
            Facing::Boards if upper => {}
            Facing::Courses if upper && st != Style::Modern => {}
            Facing::Posts => {
                cladding(&mut b, TRIM, f, u0, u1, ya, yb, 1.1, 0.09, relief, &holes);
                rail(&mut b, TRIM, f, u0, u1, ya + 0.6, 0.07, relief, &holes);
            }
            Facing::Boards => {
                for j in 0..4 {
                    let y = ya + 0.075 + 0.15 * j as f64;
                    rail(&mut b, WOOD, f, u0, u1, y, 0.14, 0.02, &holes);
                }
                cladding(
                    &mut b,
                    TRIM,
                    f,
                    u0,
                    u1,
                    ya,
                    ya + 0.6,
                    0.9,
                    0.04,
                    relief,
                    &holes,
                );
                rail(&mut b, TRIM, f, u0, u1, ya + 0.62, 0.04, 0.04, &holes);
            }
            Facing::Bands => {
                rail(&mut b, WALL2, f, u0, u1, ya + 0.08, 0.16, relief, &holes);
                for u in [u0, u1 - 0.18] {
                    cladding(
                        &mut b,
                        WALL2,
                        f,
                        u,
                        u + 0.18,
                        ya,
                        yb,
                        0.18,
                        0.18,
                        relief,
                        &holes,
                    );
                }
            }
            Facing::Courses => {
                let pitch = if st == Style::Modern { 0.9 } else { 0.45 };
                let k = ((yb - ya) / pitch).round();
                let p = (yb - ya) / k;
                for j in 0..k as usize {
                    let y = ya + p * (j as f64 + 0.5);
                    rail(&mut b, m, f, u0, u1, y, p - 0.02, 0.015, &holes);
                }
            }
        }
    }

    // Roofs.
    let (rcx, rw) = if wing_two { (0.0, w_all) } else { (mcx, mw) };
    let (rx0, rx1) = (rcx - rw / 2.0, rcx + rw / 2.0);
    let wall_at = |x: f64| if x > wx0 && x < wx1 { zw } else { 3.0 };
    let (o, og) = match st {
        Style::Timber => (r.range(0.6, 0.8), r.range(0.45, 0.6)),
        Style::Stucco => (r.range(0.45, 0.65), r.range(0.35, 0.5)),
        Style::Modern => (r.range(0.1, 0.35), r.range(0.1, 0.3)),
    };
    let t = if st == Style::Timber { 0.2 } else { 0.15 };
    let sl = match (st, roof) {
        (_, Roof::Shed) => r.range(0.12, 0.3),
        (Style::Timber, _) => r.range(0.45, 0.6),
        (Style::Stucco, _) => r.range(0.35, 0.5),
        (Style::Modern, _) => r.range(0.3, 0.45),
    };
    let c = sl.atan().cos();
    let front_pipes = |b: &mut B, ug: f64, y_top: f64| {
        for x in [rx0 + 0.15, rx1 - 0.15] {
            let zf = wall_at(x);
            downpipe(b, gm, Face { dir: 0, at: zf }, x, y_top, ug - zf);
        }
    };
    match roof {
        Roof::GableX | Roof::GableZ => {
            let ax = roof == Roof::GableX;
            let (span, len_v) = if ax { (6.0, rw) } else { (rw, 6.0) };
            let half = span / 2.0;
            let top = h_top + half * sl + t / c;
            let mut gut = [(0.0, 0.0); 2];
            for (i, a) in [-1.0, 1.0].into_iter().enumerate() {
                let sp = Slope {
                    ax,
                    cx: rcx,
                    vc: 0.0,
                    u0: 0.0,
                    a,
                    top,
                    sl,
                    h0: 0.0,
                    l: half + o,
                    len_v: len_v + 2.0 * og,
                };
                gut[i] = sp.side(&mut b, fin, t, gm);
                sp.barges(&mut b, t);
                if st == Style::Timber {
                    sp.rafters(&mut b, t);
                }
            }
            let lv = len_v + 2.0 * og + 0.04;
            let (rax, ridge) = if ax {
                ("x", (lv, 0.24, 0.34))
            } else {
                ("z", (0.34, 0.24, lv))
            };
            b.bx(ROOF, ridge.0, ridge.1, ridge.2, rcx, top, 0.0);
            if fin == Finish::Kawara {
                b.cy(ROOF, 0.1, lv, rax, rcx, top + 0.12, 0.0);
            }
            let tip = if ax {
                format!("rect2d({},0.01)", n(rw))
            } else {
                "rect2d(0.01,6)".to_string()
            };
            b.put(
                WALL,
                format!(
                    "loft([(0,rect2d({},6)),({},{tip})]) | move({},{},0)",
                    n(rw),
                    n(half * sl),
                    n(rcx),
                    n(h_top)
                ),
            );
            if ax {
                front_pipes(&mut b, gut[1].0, gut[1].1 - 0.06);
            } else {
                let vy = h_top + half * sl * 0.42;
                b.bx(TRIM, 0.55, 0.38, 0.05, rcx, vy, 3.025);
                for k in [-1.0, 0.0, 1.0] {
                    b.bx(DARK, 0.45, 0.025, 0.03, rcx, vy + k * 0.1, 3.06);
                }
                for (i, a) in [-1.0, 1.0].into_iter().enumerate() {
                    let wing_side = a == s;
                    if wing_side && !wing_two {
                        continue;
                    }
                    let f = Face {
                        dir: a as i8,
                        at: rcx + a * rw / 2.0,
                    };
                    let z = if wing_side { zw - 0.25 } else { 2.6 };
                    downpipe(&mut b, gm, f, f.u_of(z), gut[i].1 - 0.06, o + 0.09);
                }
            }
        }
        Roof::Hip => {
            let (ex, ez) = (rw / 2.0 + o, 3.0 + o);
            let base = h_top + 0.2;
            b.bx(TRIM, 2.0 * ex, 0.2, 2.0 * ez, rcx, h_top + 0.1, 0.0);
            let run = rw.min(6.0) / 2.0 + o;
            let rise = run * sl;
            let rl = (rw - 6.0).abs();
            let long_x = rw >= 6.0;
            let tip = if long_x {
                format!("rect2d({},0.01)", n(rl + 0.01))
            } else {
                format!("rect2d(0.01,{})", n(rl + 0.01))
            };
            b.put(
                ROOF,
                format!(
                    "loft([(0,rect2d({},{})),({},{tip})]) | move({},{},0)",
                    n(2.0 * ex),
                    n(2.0 * ez),
                    n(rise),
                    n(rcx),
                    n(base)
                ),
            );
            let deg = sl.atan().to_degrees();
            let k = (run / c / if fin == Finish::Kawara { 0.28 } else { 0.25 }) as usize;
            for j in 1..k {
                let d = run * j as f64 / k as f64;
                let y = base + d * sl;
                let (hx, hz) = (ex - d, ez - d);
                for a in [-1.0, 1.0] {
                    b.bxr(ROOF, 2.0 * hx, 0.03, 0.06, a * deg, 0.0, rcx, y, a * hz);
                    b.bxr(
                        ROOF,
                        0.06,
                        0.03,
                        2.0 * hz,
                        0.0,
                        -a * deg,
                        rcx + a * hx,
                        y,
                        0.0,
                    );
                }
            }
            for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let p0 = (rcx + sx * ex, base, sz * ez);
                let p1 = if long_x {
                    (rcx + sx * rl / 2.0, base + rise, 0.0)
                } else {
                    (rcx, base + rise, sz * rl / 2.0)
                };
                let d = (p1.0 - p0.0, p1.1 - p0.1, p1.2 - p0.2);
                let len = (d.0 * d.0 + d.1 * d.1 + d.2 * d.2).sqrt();
                b.put(
                    ROOF,
                    format!(
                        "box({},0.1,0.12,segs=1) | aim((1,0,0),({},{},{})) | move({},{},{})",
                        n(len),
                        n(d.0),
                        n(d.1),
                        n(d.2),
                        n((p0.0 + p1.0) / 2.0),
                        n((p0.1 + p1.1) / 2.0),
                        n((p0.2 + p1.2) / 2.0)
                    ),
                );
            }
            if rl > 0.05 {
                let (w, d) = if long_x {
                    (rl + 0.1, 0.2)
                } else {
                    (0.2, rl + 0.1)
                };
                b.bx(ROOF, w, 0.12, d, rcx, base + rise, 0.0);
            }
            for a in [-1.0, 1.0] {
                b.cy(
                    gm,
                    0.055,
                    2.0 * ex,
                    "x",
                    rcx,
                    h_top + 0.06,
                    a * (ez + 0.055),
                );
                b.cy(
                    gm,
                    0.055,
                    2.0 * ez,
                    "z",
                    rcx + a * (ex + 0.055),
                    h_top + 0.06,
                    0.0,
                );
            }
            front_pipes(&mut b, ez + 0.055, h_top);
        }
        Roof::Shed => {
            let d = if st == Style::Modern && r.chance(0.5) {
                -1.0
            } else {
                1.0
            };
            let top = h_top + 6.0 * sl + t / c;
            let sp = Slope {
                ax: true,
                cx: rcx,
                vc: 0.0,
                u0: -3.0 * d,
                a: d,
                top,
                sl,
                h0: -o,
                l: 6.0 + o,
                len_v: rw + 2.0 * og,
            };
            let (ug, yg) = sp.side(&mut b, fin, t, gm);
            let (uh, yh) = sp.pt(-o, 0.0);
            sp.straight(
                &mut b,
                TRIM,
                0.035,
                t / c + 0.1,
                rw + 2.0 * og + 0.02,
                uh - d * 0.0175,
                yh + 0.01 - (t / c + 0.1) / 2.0,
            );
            sp.barges(&mut b, t);
            wedge(
                &mut b,
                WALL,
                rx0,
                rx1,
                -3.0,
                3.0,
                h_top,
                6.0 * sl,
                if d > 0.0 { Edge::Z0 } else { Edge::Z1 },
            );
            if d > 0.0 {
                front_pipes(&mut b, ug, yg - 0.06);
            } else {
                for x in [rx0 + 0.15, rx1 - 0.15] {
                    let f = Face { dir: 2, at: -3.0 };
                    downpipe(&mut b, gm, f, -x, yg - 0.06, -ug - 3.0);
                }
                let hgt = (6.0 * sl - 0.4).min(0.75);
                if hgt > 0.3 {
                    let w = mw - 1.0;
                    let lit = r.chance(0.4);
                    window(
                        &mut b,
                        fm,
                        mcx,
                        h_top + 0.12,
                        w,
                        hgt,
                        (w / 1.0).ceil() as usize,
                        lit,
                        Shutter::None,
                        false,
                        tob,
                    );
                }
            }
        }
        Roof::Flat => {}
    }
    if roof == Roof::Flat {
        let ph = if wing_two { 0.5 } else { 0.45 };
        for (x0, x1, z1, h, m, p) in [
            (mx0, mx1, 3.0, h_top, WALL, 0.55),
            (wx0, wx1, zw, hw, wing_m, ph),
        ] {
            let (cx, cz, w, dz) = ((x0 + x1) / 2.0, (z1 - 3.0) / 2.0, x1 - x0, z1 + 3.0);
            b.bx(m, w, p, dz, cx, h + p / 2.0, cz);
            b.bx(TRIM, w + 0.06, 0.05, dz + 0.06, cx, h + p + 0.025, cz);
        }
        for (f, u, y) in [
            (
                fm,
                if s > 0.0 { mx0 + 0.15 } else { mx1 - 0.15 },
                h_top + 0.35,
            ),
            (fwf, xo - s * 0.15, hw + 0.3),
        ] {
            downpipe(&mut b, gm, f, u, y, 0.16);
            b.fb(TRIM, f, u, y + 0.04, 0.08, 0.14, 0.1, 0.16);
        }
    } else if !wing_two {
        // Lean-to over the single-storey wing, sloping away from the main block.
        let slw = r.range(0.22, 0.4);
        let ows = r.range(0.3, 0.5);
        let owf = (rz - 0.08).clamp(0.25, 1.2);
        let tw = 0.14;
        let cw = slw.atan().cos();
        let top = hw + ww * slw + tw / cw;
        let len_v = zw + owf + 3.3;
        let sp = Slope {
            ax: false,
            cx: xi,
            vc: (zw + owf - 3.3) / 2.0,
            u0: 0.0,
            a: s,
            top,
            sl: slw,
            h0: 0.0,
            l: ww + ows,
            len_v,
        };
        let (_, yg) = sp.side(&mut b, fin, tw, gm);
        sp.barges(&mut b, tw);
        if st == Style::Timber {
            sp.rafters(&mut b, tw);
        }
        b.bx(TRIM, 0.06, 0.08, len_v, xi + s * 0.03, top + 0.02, sp.vc);
        wedge(
            &mut b,
            wing_m,
            wx0,
            wx1,
            -3.0,
            zw,
            hw,
            ww * slw,
            if s > 0.0 { Edge::X0 } else { Edge::X1 },
        );
        downpipe(&mut b, gm, fwo, fwo.u_of(zw - 0.2), yg - 0.06, ows + 0.09);
        if owf > 0.75 {
            let y = hw + 0.12 * slw;
            b.bx(
                if st == Style::Timber { WOOD } else { FRAME },
                0.1,
                y - 0.25,
                0.1,
                xo - s * 0.12,
                0.25 + (y - 0.25) / 2.0,
                zw + owf - 0.15,
            );
        }
    }

    let mut out = String::new();
    for (m, parts) in b.parts.iter().enumerate() {
        let (name, col, me, ro) = &mats[m];
        let role = match (m, st) {
            (WALL, _) | (WALL2, Style::Stucco) => Some("plaster"),
            (WALL2 | TRIM, Style::Timber) | (WOOD, _) => Some("timber"),
            (BASE, _) => Some("concrete"),
            (ROOF, _) if fin == Finish::Seam => Some("metal"),
            (ROOF | TILE, _) => Some("tile"),
            (WALL2 | TRIM, Style::Modern) | (FRAME | METAL | SHUT, _) => Some("metal"),
            (GLASS, _) => Some("glass"),
            (WARM, _) => Some("interior_window"),
            _ => None,
        };
        let tail = role.map_or(String::new(), |r| format!(",role=\"{r}\""));
        // Grain goes on the bare primitive so UVs follow the part's own axes, not world space.
        let parts: Vec<String> = parts
            .iter()
            .map(|p| match role {
                Some("timber") if p.starts_with("box(") || p.starts_with("cyl(") => {
                    // Local primitive signature survives reordering and instance transforms.
                    let id = p
                        .bytes()
                        .fold(seed, |h, b| h.wrapping_mul(16777619) ^ u32::from(b));
                    p.replacen(") | ", &format!(") | grain_uv({id}) | "), 1)
                }
                _ => p.clone(),
            })
            .collect();
        for (j, chunk) in parts.chunks(40).enumerate() {
            let _ = writeln!(
                out,
                "{name}_{j} = merge([{}]) | mat(\"{name}\",color=\"{col}\",metallic={me:.2},roughness={ro:.2}{tail})",
                chunk.join(",")
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{clear_spans, generate};

    #[test]
    fn wall_relief_stops_at_openings() {
        let cut = |cuts: &[(f64, f64)]| clear_spans(0.0, 4.0, cuts.iter().copied());
        assert_eq!(cut(&[]), [(0.0, 4.0)]);
        assert_eq!(cut(&[(1.0, 2.0)]), [(0.0, 1.0), (2.0, 4.0)]);
        assert_eq!(cut(&[(1.0, 2.0), (1.5, 3.0)]), [(0.0, 1.0), (3.0, 4.0)]);
        assert_eq!(cut(&[(5.0, 6.0)]), [(0.0, 4.0)]);
        assert!(cut(&[(0.05, 5.0)]).is_empty());
    }

    #[test]
    fn houses_are_deterministic_well_formed_and_light() {
        for style in ["timber", "stucco", "modern"] {
            for seed in 0..60 {
                let src = generate(seed, style);
                assert_eq!(src, generate(seed, style));
                let mut names = std::collections::HashSet::new();
                for line in src.lines() {
                    let (id, expr) = line.split_once(" = ").expect("IDENT = expr");
                    assert!(
                        id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                        "{id}"
                    );
                    assert!(names.insert(id.to_string()), "duplicate {id}");
                    assert!(expr.starts_with("merge(["));
                    assert!(!expr.contains("NaN") && !expr.contains("inf"), "{line}");
                    if expr.contains("grain_uv(") {
                        assert!(expr.contains("role=\"timber\""), "{line}");
                        // Grain must sit directly on the box/cyl primitive, before any rot/move.
                        assert_eq!(
                            expr.matches("grain_uv(").count(),
                            expr.matches("segs=1) | grain_uv(").count()
                                + expr.matches("\") | grain_uv(").count(),
                            "{line}"
                        );
                    }
                }
                assert!(src.contains("plaster_"));
                assert!(src.contains("role=\"plaster\"") && src.contains("role=\"concrete\""));
                if style == "timber" {
                    assert!(src.contains("segs=1) | grain_uv("), "{style} {seed}");
                }
                let tris = src.matches("box(").count() * 12
                    + src.matches("cyl(").count() * 32
                    + src.matches("loft(").count() * 12;
                assert!(tris < 10_000, "{style} {seed}: {tris}");
            }
        }
        assert_ne!(generate(1, "stucco"), generate(2, "stucco"));
    }
}
