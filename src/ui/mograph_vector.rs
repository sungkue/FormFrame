//! Authored vectors stay in height units until the final screen transform.
#[path = "mograph_vector_line.rs"]
mod line;
#[path = "mograph_vector_path.rs"]
mod path;
#[path = "mograph_vector_raster.rs"]
mod raster;
#[path = "mograph_vector_svg.rs"]
mod svg;
use super::{Affine, Surface};
use crate::{R, color, fail, json::*};
use std::{
    borrow::Cow,
    f64::consts::{FRAC_PI_2, PI, TAU},
};

type P = [f64; 2];
type Paths = Vec<Vec<P>>;
type Rgb = [u8; 3];
const LIMIT: usize = 32768;
const MAX_COORD: f64 = 1_000_000.;
const TOL: f64 = 0.000002;

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: P, t: f64) -> P {
    [a[0] * t, a[1] * t]
}
fn lerp(a: P, b: P, t: f64) -> P {
    add(mul(a, 1. - t), mul(b, t))
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - b[0] * a[1]
}
fn norm(a: P) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: P) -> P {
    mul(a, 1. / norm(a).max(1e-20))
}
fn distance(a: P, b: P) -> f64 {
    norm(sub(a, b))
}
fn closed(p: &[P]) -> bool {
    p.len() > 2 && p.first() == p.last()
}

fn keys(j: &J, names: &[&str], field: &str) -> R<()> {
    for k in j.obj()?.keys() {
        if !names.contains(&k.as_str()) {
            return fail(&format!("{field}.{k}: expected {}", names.join(", ")));
        }
    }
    Ok(())
}
fn choice<'a>(j: &'a J, values: &'a [&str], field: &str) -> R<&'a str> {
    if *j == J::Null {
        return Ok(values[0]);
    }
    let s = j.s()?;
    if !values.contains(&s) {
        return fail(&format!("{field}: expected {}", values.join(", ")));
    }
    Ok(s)
}
fn positive(x: f64, field: &str) -> R<f64> {
    if !(1e-10..=MAX_COORD).contains(&x) {
        return fail(&format!("{field}: expected a length in 1e-10..{MAX_COORD}"));
    }
    Ok(x)
}
fn point(j: &J) -> R<P> {
    let p = j.numbers::<2>()?;
    if p.iter().any(|x| x.abs() > MAX_COORD) {
        return fail("point out of range");
    }
    Ok(p)
}
fn rgb(j: &J, field: &str) -> R<Rgb> {
    Ok(color::parse(j, color::Space::Srgb8, field)?.map(|x| x.round() as u8))
}

fn rect([x, y]: P, r: P, tol: f64) -> Vec<P> {
    if r.contains(&0.) {
        return vec![[-x, -y], [x, -y], [x, y], [-x, y], [-x, -y]];
    }
    let [a, b] = [x - r[0], y - r[1]];
    let mut p = vec![[-a, -y]];
    for (i, (pt, c)) in [
        ([a, -y], [a, -b]),
        ([x, b], [a, b]),
        ([-a, y], [-a, b]),
        ([-x, -b], [-a, -b]),
    ]
    .into_iter()
    .enumerate()
    {
        p.push(pt);
        path::ellipse(
            &mut p,
            c,
            r,
            0.,
            (i as f64 - 1.) * FRAC_PI_2,
            FRAC_PI_2,
            tol,
        );
    }
    *p.last_mut().unwrap() = p[0];
    p.dedup();
    p
}

fn check_radius(r: f64, limit: f64) -> R<()> {
    if !(0.0..=limit + 1e-12).contains(&r) {
        return fail(&format!(
            "rect.radius={r}, expected 0..={limit} (min(w,h)/2 in height units)"
        ));
    }
    Ok(())
}

pub(super) fn check_radii(items: &[J], path: &str) -> R<()> {
    let mut errors = Vec::new();
    for (i, layer) in items.iter().enumerate() {
        for (suffix, spec) in [("", layer), (".mask", &layer["mask"])] {
            let v = &spec["shape"]["rect"];
            if let (J::Num(r), J::Num(w), J::Num(h)) = (&v["radius"], &v["w"], &v["h"])
                && *w > 0.
                && *h > 0.
                && let Err(e) = check_radius(*r, w.min(*h) / 2.)
            {
                errors.push(format!("{path}.{i}{suffix}.shape.{e}"));
            }
        }
    }
    crate::validate::refuse(errors)
}

fn shape(j: &J) -> R<Paths> {
    if j.obj()?.len() != 1 {
        return fail("shape takes one of rect, ellipse, polygon, star, line");
    }
    let (kind, v) = j.obj()?.first_key_value().unwrap();
    let mut p = vec![];
    match kind.as_str() {
        "rect" | "ellipse" => {
            let radius = kind == "rect";
            keys(
                v,
                if radius {
                    &["w", "h", "radius"]
                } else {
                    &["w", "h"]
                },
                kind,
            )?;
            let x = positive(v["w"].f()?, "shape.w")? / 2.;
            let y = positive(v["h"].f()?, "shape.h")? / 2.;
            if radius {
                let r = v["radius"].opt_f(0.)?;
                check_radius(r, x.min(y))?;
                p = rect([x, y], [r; 2], TOL);
            } else {
                p.push([0., -y]);
                path::ellipse(&mut p, [0.; 2], [x, y], 0., -FRAC_PI_2, TAU, TOL);
                *p.last_mut().unwrap() = p[0];
            }
        }
        "star" | "polygon" => {
            let star = kind == "star";
            keys(
                v,
                if star {
                    &["r", "n", "inner"]
                } else {
                    &["r", "n"]
                },
                kind,
            )?;
            let n = v["n"].u()?;
            if !(3..=1024).contains(&n) {
                return fail("shape.n must be 3..1024");
            }
            let n = if star { 2 * n } else { n };
            let r = positive(v["r"].f()?, "shape.r")?;
            let inner = if star {
                positive(v["inner"].f()?, "star.inner")?
            } else {
                r
            };
            if inner > r {
                return fail("star.inner must be <= r");
            }
            for i in 0..n {
                let (s, c) = (TAU * i as f64 / n as f64).sin_cos();
                p.push(mul([s, -c], if i % 2 == 0 { r } else { inner }));
            }
            p.push(p[0]);
        }
        "line" => {
            keys(v, &["from", "to"], kind)?;
            p.push(point(&v["from"])?);
            p.push(point(&v["to"])?);
            if p[0] == p[1] {
                return fail("line endpoints coincide");
            }
        }
        _ => return fail("shape takes one of rect, ellipse, polygon, star, line"),
    }
    Ok(vec![p])
}

enum Fill {
    Solid(Rgb),
    Gradient(Gradient),
}
struct Gradient {
    origin: P,
    axis: P,
    radial: bool,
    stops: Vec<(f64, Rgb)>,
}
impl Fill {
    fn parse(j: &J) -> R<Self> {
        let radial = j["radial"] != J::Null;
        if !radial && j["linear"].obj().is_err() {
            return Ok(Self::Solid(rgb(j, "fill")?));
        }
        let k = if radial { "radial" } else { "linear" };
        keys(j, &[k], "fill")?;
        let v = &j[k];
        let (origin, axis) = if radial {
            keys(v, &["center", "r", "stops"], "fill.radial")?;
            (
                point(&v["center"])?,
                [positive(v["r"].f()?, "fill.radial.r")?, 0.],
            )
        } else {
            keys(v, &["from", "to", "stops"], "fill.linear")?;
            let a = point(&v["from"])?;
            (a, sub(point(&v["to"])?, a))
        };
        let l2 = dot(axis, axis);
        if l2 < 1e-20 {
            return fail("gradient has zero length");
        }
        let raw = v["stops"].items()?;
        if !(2..=256).contains(&raw.len()) {
            return fail("gradient needs 2..256 stops");
        }
        let mut stops = Vec::new();
        let mut prev = 0.;
        for s in raw {
            let [u, c] = s.items()? else {
                return fail("expected [u,color] gradient stop");
            };
            let u = u.f()?;
            if !(prev..=1.).contains(&u) {
                return fail("gradient stops must be ordered in 0..1");
            }
            stops.push((u, rgb(c, "gradient stop")?));
            prev = u;
        }
        Ok(Self::Gradient(Gradient {
            origin,
            axis: mul(axis, 1. / l2),
            radial,
            stops,
        }))
    }
}
impl Gradient {
    fn color(&self, p: P) -> Rgb {
        let v = sub(p, self.origin);
        let t = if self.radial {
            norm(v) * self.axis[0]
        } else {
            dot(v, self.axis)
        };
        let i = self.stops.partition_point(|(u, _)| *u <= t);
        if i == 0 {
            return self.stops[0].1;
        }
        let (a, x) = self.stops[i - 1];
        if i == self.stops.len() {
            return x;
        }
        let (b, y) = self.stops[i];
        let t = (t - a) / (b - a);
        std::array::from_fn(|k| (x[k] as f64 * (1. - t) + y[k] as f64 * t).round() as u8)
    }
}

pub(super) struct Vector {
    paths: Paths,
    segments: Vec<(Paths, Paths)>,
    knots: Option<[usize; 3]>,
    length: f64,
    fill: Option<Fill>,
    even_odd: bool,
    stroke: Option<line::Stroke>,
    outline: Paths,
    bbox: [f64; 4],
}

fn bounds<'a>(paths: impl Iterator<Item = &'a Vec<P>>) -> Option<[f64; 4]> {
    extrema(paths.flatten().copied())
}
fn extrema(points: impl Iterator<Item = P>) -> Option<[f64; 4]> {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for [x, y] in points {
        b = [x.min(b[0]), y.min(b[1]), x.max(b[2]), y.max(b[3])];
    }
    (b[0] <= b[2]).then_some(b)
}

fn geographic(p: &J) -> R<Paths> {
    keys(
        p,
        &[
            "geojson",
            "projection",
            "center_deg",
            "world_h",
            "rule",
            "point_r",
        ],
        "path",
    )?;
    let mercator = choice(
        &p["projection"],
        &["mercator", "equirectangular"],
        "path.projection",
    )? == "mercator";
    let [lon0, lat0] = if p["center_deg"] == J::Null {
        [0., 0.]
    } else {
        p["center_deg"].numbers()?
    };
    let scale = positive(p["world_h"].opt_f(1.)?, "world_h")? / TAU;
    let radius = positive(p["point_r"].opt_f(0.005)?, "point_r")?;
    let y = |lat: f64| -> R<f64> {
        if lat.abs() > 90. || (mercator && lat.abs() >= 90.) {
            return fail("path latitude outside projection domain");
        }
        let a = lat.to_radians();
        Ok(if mercator { a.tan().asinh() } else { a })
    };
    if lon0.abs() > 180. {
        return fail("center longitude outside -180..180");
    }
    let y0 = y(lat0)?;
    let mut paths = vec![];
    let mut count = 0;
    let mut draw = |row: &J, point: bool, ring: bool| -> R<()> {
        let coords = if point {
            std::slice::from_ref(row)
        } else {
            row.items()?
        };
        count += if point { 33 } else { coords.len() };
        if count > LIMIT || coords.is_empty() {
            return fail("empty GeoJSON contour or exceeded vertex budget");
        }
        let mut line = vec![];
        let mut prev = lon0;
        for pos in coords {
            let v = pos.items()?;
            if !(2..=3).contains(&v.len()) || v[0].f()?.abs() > 180. {
                return fail("GeoJSON expects [longitude,latitude,altitude?] in degrees");
            }
            let lon = v[0].f()?;
            let mut d = (lon - prev + 180.).rem_euclid(360.) - 180.;
            if d == -180. && lon > prev {
                d = 180.;
            }
            prev += d;
            let xy = [
                (prev - lon0).to_radians() * scale,
                (y0 - y(v[1].f()?)?) * scale,
            ];
            if xy.iter().any(|x| x.abs() > MAX_COORD) {
                return fail("projected coordinate exceeds path range");
            }
            if point {
                for i in 0..32 {
                    let (s, c) = (TAU * i as f64 / 32.).sin_cos();
                    line.push(add(xy, [radius * c, radius * s]));
                }
                line.push(line[0]);
            } else {
                line.push(xy);
            }
        }
        if ring {
            if line.len() < 4 || distance(line[0], *line.last().unwrap()) > 1e-9 {
                return fail("GeoJSON polygon needs closed non-winding rings");
            }
            *line.last_mut().unwrap() = line[0];
        }
        line.dedup();
        paths.push(line);
        Ok(())
    };
    let data = &p["geojson"];
    let features = if data["type"].s()? == "FeatureCollection" {
        data["features"].items()?
    } else {
        std::slice::from_ref(data)
    };
    for feature in features {
        let g = if feature["type"].s()? == "Feature" {
            &feature["geometry"]
        } else {
            feature
        };
        let c = &g["coordinates"];
        match g["type"].s()? {
            "Point" => draw(c, true, false)?,
            "MultiPoint" => {
                for v in c.items()? {
                    draw(v, true, false)?;
                }
            }
            "LineString" => draw(c, false, false)?,
            "MultiLineString" => {
                for v in c.items()? {
                    draw(v, false, false)?;
                }
            }
            "Polygon" => {
                for v in c.items()? {
                    draw(v, false, true)?;
                }
            }
            "MultiPolygon" => {
                for poly in c.items()? {
                    for v in poly.items()? {
                        draw(v, false, true)?;
                    }
                }
            }
            _ => {
                return fail(
                    "path.geojson supports Point, LineString, Polygon and their Multi forms",
                );
            }
        }
    }
    if paths.is_empty() {
        return fail("no GeoJSON contours");
    }
    Ok(paths)
}

impl Vector {
    pub(super) fn parse(j: &J) -> R<Self> {
        let p = &j["path"];
        let mut paths = match p {
            J::Null => shape(&j["shape"])?,
            J::Str(d) => path::parse(d, TOL)?,
            _ if p["geojson"] != J::Null => geographic(p)?,
            _ => {
                keys(p, &["d", "rule"], "path")?;
                path::parse(p["d"].s()?, TOL)?
            }
        };
        let even_odd = choice(&p["rule"], &["nonzero", "evenodd"], "path.rule")? == "evenodd";
        let spec = &j["morph"];
        let mut targets = vec![];
        let align = choice(&spec["align"], &["index", "arc", "nearest"], "morph.align")?;
        let reverse = spec["reverse"] != J::Null && spec["reverse"].flag()?;
        if reverse && align == "nearest" {
            return fail("morph.reverse and nearest alignment both set contour direction");
        }
        if *spec != J::Null {
            keys(spec, &["d", "progress", "via", "align", "reverse"], "morph")?;
            let via = spec["via"].list()?;
            if via.len() > 15 {
                return fail("morph.via accepts up to 15 intermediate paths");
            }
            for d in via.iter().chain([&spec["d"]]) {
                targets.push(path::parse(d.s()?, TOL)?);
            }
        }
        let r = j["round_corners"].opt_f(0.)?;
        let offset = j["offset_path"].opt_f(0.)?;
        if !(0.0..=MAX_COORD).contains(&r) || offset.abs() > MAX_COORD {
            return fail("round_corners or offset_path out of range");
        }
        for data in std::iter::once(&mut paths).chain(targets.iter_mut()) {
            let mut count = 0;
            for p in data {
                if offset != 0. {
                    *p = line::offset(p, offset);
                    p.dedup();
                }
                if r > 0. {
                    *p = line::corners(p, r)?;
                    p.dedup();
                }
                count += p.len();
                if p.len() < 2 || count > LIMIT {
                    return fail("contour collapsed or exceeded vertex budget");
                }
            }
        }
        line::check(&paths)?;
        let mut counts = [0; 3];
        let mut segments = Vec::new();
        let mut prev = paths.clone();
        for mut t in targets {
            if t.len() != paths.len() {
                return fail("morph requires the same number of contours");
            }
            let mut from = prev;
            for (a, b) in from.iter_mut().zip(&mut t) {
                if reverse {
                    b.reverse();
                }
                counts[0] += a.len();
                counts[1] += b.len();
                line::align(a, b, align)?;
                counts[2] += a.len();
                if counts[2] > 4 * LIMIT {
                    return fail("morph exceeds aligned vertex budget");
                }
            }
            line::check(&from)?;
            line::check(&t)?;
            prev = t.clone();
            segments.push((from, t));
        }
        let knots = (counts[0] != counts[2] || counts[1] != counts[2]).then_some(counts);
        let stroke = (j["stroke"] != J::Null)
            .then(|| line::Stroke::parse(&j["stroke"]))
            .transpose()?;
        let fill = match &j["fill"] {
            J::Null if stroke.is_none() => Some(Fill::Solid([255; 3])),
            J::Null | J::Bool(false) => None,
            J::Str(s) if s == "none" => None,
            c => Some(Fill::parse(c)?),
        };
        if fill.is_none() && stroke.is_none() {
            return fail("vector needs fill or stroke");
        }
        let mut outline = vec![];
        if let Some(stroke) = &stroke {
            stroke.check(&paths)?;
            for (from, t) in &segments {
                stroke.check(from)?;
                stroke.check(t)?;
            }
            outline = stroke.outline(&paths, None);
        }
        let bbox = bounds(paths.iter().chain(&outline)).ok_or("empty vector")?;
        let length = paths.iter().map(|p| line::length(p)).sum();
        Ok(Self {
            paths,
            segments,
            knots,
            length,
            fill,
            even_odd,
            stroke,
            outline,
            bbox,
        })
    }

    pub(super) fn length(&self) -> f64 {
        self.length
    }
    pub(super) fn bytes(&self) -> usize {
        let allocated = |p: &Paths| {
            p.capacity() * size_of::<Vec<P>>()
                + p.iter()
                    .map(|v| v.capacity() * size_of::<P>())
                    .sum::<usize>()
        };
        let stops = match &self.fill {
            Some(Fill::Gradient(g)) => g.stops.capacity() * size_of::<(f64, Rgb)>(),
            _ => 0,
        };
        size_of::<Self>()
            + allocated(&self.paths)
            + allocated(&self.outline)
            + self.segments.capacity() * size_of::<(Paths, Paths)>()
            + self
                .segments
                .iter()
                .map(|(a, b)| allocated(a) + allocated(b))
                .sum::<usize>()
            + self.stroke.as_ref().map_or(0, line::Stroke::bytes)
            + stops
    }
    pub(super) fn resampled(&self) -> Option<[usize; 3]> {
        self.knots
    }
    pub(super) fn point(&self, u: f64) -> (P, f64) {
        line::point(&self.paths, u.clamp(0., 1.) * self.length)
    }
    pub(super) fn point_at(&self, u: f64, morph: f64) -> (P, f64) {
        if self.segments.is_empty() || morph <= 0. {
            return self.point(u);
        }
        let paths = self.contour([0., 1., 0.], morph);
        let len = paths.iter().map(|p| line::length(p)).sum::<f64>();
        line::point(&paths, u.clamp(0., 1.) * len)
    }
    pub(super) fn bounds(&self) -> [f64; 4] {
        self.bbox
    }

    fn contour(&self, trim: [f64; 3], morph: f64) -> Cow<'_, Paths> {
        let progress = morph.clamp(0., 1.) * self.segments.len() as f64;
        let i = (progress.ceil() as usize).saturating_sub(1);
        let u = progress - i as f64;
        let paths = match self.segments.get(i) {
            Some((_, t)) if u >= 1. => Cow::Borrowed(t),
            Some((from, t)) if u > 0. => Cow::Owned(
                from.iter()
                    .zip(t)
                    .map(|(a, b)| {
                        let mut p: Vec<P> = a.iter().zip(b).map(|(&x, &y)| lerp(x, y, u)).collect();
                        p.dedup();
                        p
                    })
                    .collect(),
            ),
            _ => Cow::Borrowed(&self.paths),
        };
        if trim[0] <= 0. && trim[1] >= 1. {
            paths
        } else {
            Cow::Owned(line::trim(&paths, trim))
        }
    }

    fn outline(&self, p: &Paths, dash_offset: f64) -> Cow<'_, Paths> {
        if let Some(s) = &self.stroke
            && (s.dashed() || !std::ptr::eq(p, &self.paths))
        {
            return Cow::Owned(s.outline(p, Some(dash_offset)));
        }
        Cow::Borrowed(&self.outline)
    }

    pub(super) fn bounds_at(
        &self,
        trim: [f64; 3],
        morph: f64,
        dash_offset: f64,
    ) -> Option<[f64; 4]> {
        if trim[0] >= trim[1] {
            return None;
        }
        if trim[0] <= 0.
            && trim[1] >= 1.
            && (self.segments.is_empty() || morph <= 0.)
            && !self.stroke.as_ref().is_some_and(line::Stroke::dashed)
            && (self.stroke.is_some() || self.paths.iter().all(|p| p.len() >= 3))
        {
            return Some(self.bbox);
        }
        self.projected_bounds(Affine::identity(), trim, morph, dash_offset)
    }

    fn projected_bounds(
        &self,
        m: Affine,
        trim: [f64; 3],
        morph: f64,
        dash_offset: f64,
    ) -> Option<[f64; 4]> {
        let p = self.contour(trim, morph);
        let outline = self.outline(&p, dash_offset);
        extrema(
            p.iter()
                .filter(|v| self.fill.is_some() && v.len() >= 3)
                .chain(outline.iter())
                .flatten()
                .map(|&pt| m.apply(pt)),
        )
    }

    pub(super) fn screen_bounds(
        &self,
        m: Affine,
        trim: [f64; 3],
        morph: f64,
        dash_offset: f64,
    ) -> Option<[f64; 4]> {
        if trim[0] >= trim[1] || m.inverse().is_none() {
            return None;
        }
        if m.b == 0. && m.c == 0. {
            return self.bounds_at(trim, morph, dash_offset).map(|r| m.rect(r));
        }
        self.projected_bounds(m, trim, morph, dash_offset)
    }

    pub(super) fn paint(
        &self,
        s: &mut Surface,
        m: Affine,
        trim: [f64; 3],
        dash_offset: f64,
        morph: f64,
        color: Option<Rgb>,
    ) {
        if trim[0] >= trim[1] {
            return;
        }
        let p = self.contour(trim, morph);
        if let Some(fill) = &self.fill {
            let solid = color.map(Fill::Solid);
            let paint = match fill {
                Fill::Solid(_) => solid.as_ref().unwrap_or(fill),
                _ => fill,
            };
            raster::paint(s, m, &p, paint, self.even_odd);
        }
        if let Some(stroke) = &self.stroke {
            let rgb = if self.fill.is_none() {
                color.unwrap_or(stroke.color)
            } else {
                stroke.color
            };
            let outline = self.outline(&p, dash_offset);
            raster::paint(s, m, &outline, &Fill::Solid(rgb), false);
        }
    }
}

pub(super) fn text_contour(d: &str) -> R<Vec<[f64; 2]>> {
    let mut p = path::parse(d, TOL)?;
    if p.len() != 1 {
        return fail("text path needs exactly one contour");
    }
    line::check(&p)?;
    Ok(p.pop().unwrap())
}

pub(super) fn svg(path: &str) -> R<Vec<J>> {
    let bytes = crate::buffers::read_file(std::path::Path::new(path), 2_097_152)?;
    svg::parse(std::str::from_utf8(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(src: &str) -> R<Vector> {
        Vector::parse(&parse(src.as_bytes())?)
    }

    #[test]
    fn rounded_shapes_and_masks_report_limits_together() -> R<()> {
        let ui = parse(
            br#"{"layers":[
                {"shape":{"rect":{"w":0.1,"h":0.011111,"radius":0.005556}}},
                {"shape":{"rect":{"w":0.25,"h":0.1,"radius":0.05}},
                 "mask":{"shape":{"rect":{"w":0.125,"h":0.4,"radius":0.063}}}}
            ]}"#,
        )?;
        let error = super::super::Graph::parse(&ui, 960, 540, 24., [0.; 4], false, 8 << 20)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("2 errors"), "{error}");
        assert!(error.contains("ui.layers.0.shape.rect.radius=0.005556, expected 0..=0.0055555"));
        assert!(error.contains("ui.layers.1.mask.shape.rect.radius=0.063, expected 0..=0.0625"));
        Ok(())
    }

    #[test]
    fn length_trim_tangent_and_correspondence() -> R<()> {
        let v = build(
            r#"{"path":"M0 0 h3v4","stroke":{"w":0.1},"morph":{"d":"M0 0 L2 0 L5 0 V4","progress":1}}"#,
        )?;
        assert_eq!(v.length(), 7.);
        assert_eq!(v.point(0.5), ([3., 0.5], 90.));
        assert_eq!(v.bounds_at([0., 0., 0.], 0., 0.), None);
        assert!((v.bounds_at([0., 0.25, 0.], 0., 0.).unwrap()[2] - 1.75).abs() < 1e-9);
        assert_eq!(v.resampled(), Some([3, 4, 5]));
        assert!((v.point_at(0.5, 1.).0[0] - 4.5).abs() < 1e-9);
        let m = Affine {
            a: 1.,
            b: 1.,
            c: -1.,
            d: 1.,
            e: 0.,
            f: 0.,
        };
        let b = v.screen_bounds(m, [0., 1., 0.], 0., 0.).unwrap();
        assert!((b[0] + 1.05).abs() < 1e-9 && (b[2] - 3.1).abs() < 1e-9);
        assert_eq!(v.contour([0., 1., 0.], 1.)[0].last(), Some(&[5., 4.]));
        let arc = build(r#"{"path":"M1,0 A1,1,0,011,2","stroke":{"w":0.01}}"#)?;
        assert!((arc.length() - PI).abs() < 0.00001);
        assert!(distance(arc.point(0.5).0, [2., 1.]) < 0.00001);
        let mixed = path::parse(
            "m.1-.2 c0 .1 .1 .1 .1 0s.1-.1.1 0q.1 .1 .2 0t.2 0 H.2 V1e-2z m1,0 1,1",
            TOL,
        )?;
        assert_eq!(mixed.len(), 2);
        assert!(closed(&mixed[0]));
        assert_eq!(mixed[1], [[1.1, -0.2], [2.1, 0.8]]);
        Ok(())
    }

    #[test]
    fn multi_stage_morph_and_svg_local_references() -> R<()> {
        let v = build(
            r#"{"path":"M0 0H1V1H0Z","morph":{"via":["M2 2H0V0H2Z"],"align":"nearest","d":"M3 3V0H0V3Z"}}"#,
        )?;
        let b = v.bounds_at([0., 1., 0.], 0.75, 0.).unwrap();
        assert_eq!(b, [0., 0., 2.5, 2.5]);
        assert_eq!(v.point_at(0., 0.75).0, [0., 0.]);
        let layers = svg::parse(
            r##"<svg viewBox="0 0 10 10"><style>.spot{fill:#ff0000;}</style><defs><circle id="spot" class="spot" cx="3" cy="3" r="2"/><clipPath id="c"><rect width="10" height="5"/></clipPath></defs><g clip-path="url(#c)"><use href="#spot" x="2" y="2"/></g></svg>"##,
        )?;
        let child = &layers[0]["group"]["layers"].items()?[0];
        assert_eq!(child["fill"], st("#ff0000"));
        let mask = Vector::parse(&layers[0]["mask"])?;
        assert_eq!(mask.bounds(), [-0.5, -0.5, 0.5, 0.]);
        let circle = Vector::parse(child)?;
        assert!((circle.bounds()[0] + 0.2).abs() < 1e-9);
        assert!(svg::parse(r##"<svg viewBox="0 0 1 1"><use id="a" href="#a"/></svg>"##).is_err());
        Ok(())
    }
    #[test]
    fn render_dashes_caps_and_gradient() -> R<()> {
        let v = build(
            r#"{"shape":{"line":{"from":[-0.4,0],"to":[0.4,0]}},"stroke":{"w":0.08,"cap":"round","dash":[0.1,0.1]}}"#,
        )?;
        let mut m = Affine::identity();
        m.a = 100.;
        m.d = 100.;
        m.e = 50.;
        m.f = 50.;
        let render = |v: &Vector, phase| {
            let mut s = Surface::new([0., 0., 100., 100.], 100, 100);
            v.paint(&mut s, m, [0., 1., 0.], phase, 0., None);
            let mut area = 0.;
            let mut mid = vec![];
            s.each(|_, y, p| {
                area += p[3] as f64;
                if y == 50 {
                    mid.push(*p);
                }
            });
            (area, mid)
        };
        let (area, a) = render(&v, 0.);
        assert!((v.bounds_at([0., 1., 0.], 0., 0.).unwrap()[2] - 0.34).abs() < 1e-5);
        assert!((v.bounds_at([0., 1., 0.], 0., 0.1).unwrap()[2] - 0.44).abs() < 1e-5);
        assert!((area - 4. * (80. + 16. * PI)).abs() < 0.1);
        assert_eq!(a[15][3], 1.);
        assert_eq!(a[25][3], 0.);
        let (_, b) = render(&v, 0.1);
        assert_eq!(b[15][3], 0.);
        assert_eq!(b[25][3], 1.);
        let box_layer = build(
            r##"{"shape":{"rect":{"w":1,"h":1,"radius":0.1}},"fill":{"linear":{"from":[-0.5,0],"to":[0.5,0],"stops":[[0,"#ff0000"],[1,"#0000ff"]]}}}"##,
        )?;
        let (area, row) = render(&box_layer, 0.);
        assert!((area - (9600. + 100. * PI)).abs() < 0.1);
        assert!(row[0][0] > 0.99 && row[99][2] > 0.99);
        Ok(())
    }

    #[test]
    fn svg_normalizes_transforms_and_restricts_input() -> R<()> {
        let layers = svg::parse(
            r##"<svg viewBox="0 0 24 24"><defs><linearGradient id="g"><stop offset="0%" stop-color="#f00"/><stop offset="100%" stop-color="#fff"/></linearGradient></defs><g transform="translate(12,12) rotate(90)"><rect x="-6" y="-3" width="12" height="6" fill="url(#g)"/><circle r="3" fill="none" style="stroke:currentColor;stroke-width:2"/></g></svg>"##,
        )?;
        assert_eq!(layers.len(), 2);
        let r = Vector::parse(&layers[0])?;
        assert!(
            r.bounds()
                .iter()
                .zip([-0.125, -0.25, 0.125, 0.25])
                .all(|(a, b)| (a - b).abs() < 1e-10)
        );
        let c = Vector::parse(&layers[1])?;
        assert!((c.length() - TAU / 8.).abs() < 1e-5);
        for d in [
            "Z",
            "M1,2Z0",
            "M0 0Q1.5",
            "M1 1A1 1 0 20 1 2",
            "M1 2L- 1",
            "M0 0L1e999 0",
            "M1 1Ü",
        ] {
            assert!(path::parse(d, TOL).is_err(), "{d}");
        }
        for doc in [
            "<svg><script/></svg>",
            "<!DOCTYPE svg><svg/>",
            "<svg><g></svg>",
            "<svg><image href='x'/></svg>",
        ] {
            assert!(svg::parse(doc).is_err());
        }
        assert!(build(r#"{"shape":{"rect":{"w":1,"h":1,"rdaius":0.1}}}"#).is_err());
        assert!(build(r#"{"path":"M0 0L1 0","stroke":{"w":0.01,"dash":[0.0000001]}}"#).is_err());
        assert!(build(r#"{"shape":{"rect":{"w":1e100,"h":0.1}}}"#).is_err());
        assert!(build(r#"{"shape":{"ellipse":{"w":1,"h":1}},"stroke":{"w":0.01,"cap":"round","dash":[0.0005]}}"#).is_err());
        assert!(build(r#"{"shape":{"star":{"n":4294967295,"r":1,"inner":0.5}}}"#).is_err());
        let zigzag = format!("M0 0{}", "L1 1L0 0".repeat(1024));
        assert!(Vector::parse(&obj([("path", st(&zigzag))])).is_err());
        let long = format!("M0 0{}", "h1".repeat(LIMIT));
        assert!(path::parse(&long, TOL).is_err());
        assert!(svg::parse(r#"<svg viewBox="0 0 1 1e-160"><circle r="1"/></svg>"#).is_err());
        let large = build(r#"{"shape":{"rect":{"w":1e6,"h":1e6}}}"#)?;
        let mut clipped = Surface::new([0., 0., 16., 16.], 16, 16);
        large.paint(&mut clipped, Affine::identity(), [0., 1., 0.], 0., 0., None);
        clipped.each(|_, _, p| assert_eq!(*p, [1.; 4]));
        Ok(())
    }
}
