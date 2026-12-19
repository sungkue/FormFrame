//! Static icon subset. References stay inside the file and expansions are bounded.
use super::*;
use path::Numbers;
use std::{collections::BTreeMap, fmt::Write};

type Attrs<'a> = BTreeMap<&'a str, &'a str>;
struct Node<'a> {
    tag: &'a str,
    attrs: Attrs<'a>,
    children: Vec<Node<'a>>,
}
fn read_attrs(mut src: &str) -> R<Attrs<'_>> {
    let mut attrs = Attrs::new();
    while !src.trim_start().is_empty() {
        let (k, v) = src
            .trim_start()
            .split_once('=')
            .ok_or("expected SVG attribute")?;
        let k = k.trim_end();
        let v = v.trim_start();
        let quote = v
            .chars()
            .next()
            .filter(|c| matches!(c, '\'' | '"'))
            .ok_or("expected quoted SVG attribute")?;
        let (value, rest) = v[1..].split_once(quote).ok_or("unclosed SVG attribute")?;
        if k.is_empty() || attrs.insert(k, value.trim()).is_some() {
            return fail("empty or duplicate SVG attribute");
        }
        src = rest;
    }
    if let Some(style) = attrs.remove("style") {
        for decl in style.split(';').filter(|s| !s.trim().is_empty()) {
            let (k, v) = decl
                .split_once(':')
                .ok_or("expected SVG style declaration")?;
            attrs.insert(k.trim(), v.trim());
        }
    }
    for &k in attrs.keys() {
        if k.starts_with("on")
            || matches!(
                k,
                "mask"
                    | "filter"
                    | "vector-effect"
                    | "marker-start"
                    | "marker-end"
                    | "marker-mid"
                    | "paint-order"
            )
            || matches!(k, "href" | "xlink:href") && !attrs[k].starts_with('#')
            || k == "stroke-miterlimit" && num(attrs[k])? != 4.
        {
            return fail(&format!("unsupported SVG attribute {k}"));
        }
    }
    Ok(attrs)
}
fn read(mut src: &str) -> R<Node<'_>> {
    let mut stack = vec![Node {
        tag: "",
        attrs: Attrs::new(),
        children: vec![],
    }];
    let mut count = 0;
    while let Some((text, rest)) = src.split_once('<') {
        if stack.last().unwrap().tag == "style" {
            stack.last_mut().unwrap().attrs.insert("css", text.trim());
        } else if !text.trim().trim_start_matches('\u{feff}').trim().is_empty()
            && !matches!(stack.last().unwrap().tag, "title" | "desc")
        {
            return fail("unexpected SVG text");
        }
        if let Some(comment) = rest.strip_prefix("!--") {
            src = comment.split_once("-->").ok_or("unclosed SVG comment")?.1;
            continue;
        }
        let (tag, rest) = rest.split_once('>').ok_or("unclosed SVG tag")?;
        src = rest;
        if tag.starts_with("?xml ") && tag.ends_with('?') {
            continue;
        }
        if let Some(close) = tag.strip_prefix('/') {
            if stack.len() < 2 || stack.last().unwrap().tag != close.trim() {
                return fail("mismatched SVG closing tag");
            }
            let child = stack.pop().unwrap();
            stack.last_mut().unwrap().children.push(child);
            continue;
        }
        count += 1;
        if count > 4096 || stack.len() > 32 {
            return fail("SVG exceeds 4096 nodes or depth 32");
        }
        let raw = tag.trim_end_matches('/');
        let i = raw.find(char::is_whitespace).unwrap_or(raw.len());
        let name = &raw[..i];
        if !matches!(
            name,
            "svg"
                | "g"
                | "title"
                | "desc"
                | "path"
                | "line"
                | "polygon"
                | "polyline"
                | "rect"
                | "circle"
                | "ellipse"
                | "defs"
                | "style"
                | "use"
                | "clipPath"
                | "linearGradient"
                | "radialGradient"
                | "stop"
        ) {
            return fail(&format!(
                "unsupported SVG element {}",
                name.chars().take(64).collect::<String>()
            ));
        }
        let node = Node {
            tag: name,
            attrs: read_attrs(&raw[i..])?,
            children: vec![],
        };
        if tag.ends_with('/') {
            stack.last_mut().unwrap().children.push(node);
        } else {
            stack.push(node);
        }
    }
    if stack.len() != 1
        || stack[0].children.len() != 1
        || stack[0].children[0].tag != "svg"
        || !src.trim().is_empty()
    {
        return fail("expected one complete SVG root");
    }
    let mut root = stack.pop().unwrap().children.pop().unwrap();
    let mut styles = vec![];
    for style in root
        .children
        .iter()
        .flat_map(|n| std::iter::once(n).chain(n.children.iter()))
        .filter(|n| n.tag == "style")
    {
        let mut css = style.get("css").unwrap_or("");
        while !css.trim().is_empty() {
            let (selectors, rest) = css.split_once('{').ok_or("invalid SVG stylesheet")?;
            let (body, rest) = rest.split_once('}').ok_or("invalid SVG stylesheet")?;
            let mut declarations = Attrs::new();
            for item in body.split(';').filter(|x| !x.trim().is_empty()) {
                let (k, v) = item
                    .split_once(':')
                    .ok_or("invalid SVG style declaration")?;
                if !matches!(
                    k.trim(),
                    "fill"
                        | "fill-opacity"
                        | "fill-rule"
                        | "opacity"
                        | "stroke"
                        | "stroke-width"
                        | "stroke-opacity"
                        | "stroke-linecap"
                        | "stroke-linejoin"
                        | "stroke-dasharray"
                        | "stroke-dashoffset"
                        | "color"
                        | "display"
                        | "visibility"
                        | "stop-color"
                        | "stop-opacity"
                        | "clip-path"
                ) {
                    return fail("unsupported SVG stylesheet property");
                }
                declarations.insert(k.trim(), v.trim());
            }
            for selector in selectors.split(',').map(str::trim) {
                let name = selector.strip_prefix(['.', '#']).unwrap_or(selector);
                if styles.len() >= 256
                    || name.is_empty()
                    || !name
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                {
                    return fail("SVG stylesheet needs up to 256 class, id or tag selectors");
                }
                let rank = if selector.starts_with('#') {
                    2
                } else if selector.starts_with('.') {
                    1
                } else {
                    0
                };
                styles.push((rank, name, declarations.clone()));
            }
            css = rest;
        }
    }
    fn cascade<'a>(node: &mut Node<'a>, styles: &[(i32, &'a str, Attrs<'a>)]) {
        for &(rank, name, ref declarations) in styles {
            let matched = match rank {
                2 => node.get("id") == Some(name),
                1 => node
                    .get("class")
                    .is_some_and(|c| c.split_ascii_whitespace().any(|k| k == name)),
                _ => node.tag == name,
            };
            if matched {
                node.attrs.extend(declarations);
            }
        }
        for c in &mut node.children {
            cascade(c, styles);
        }
    }
    if !styles.is_empty() {
        styles.sort_by_key(|s| s.0);
        cascade(&mut root, &styles);
    }
    Ok(root)
}

fn num(s: &str) -> R<f64> {
    let value = s.trim_end_matches("px").parse::<f64>()?;
    if !value.is_finite() || value.abs() > MAX_COORD {
        return fail("SVG number out of range");
    }
    Ok(value)
}
fn fraction(s: &str) -> R<f64> {
    if let Some(p) = s.strip_suffix('%') {
        Ok(num(p)? / 100.)
    } else {
        num(s)
    }
}
fn list(s: &str) -> R<Vec<f64>> {
    let mut it = Numbers(s);
    let mut values = vec![];
    while it.peek().is_some() {
        values.push(it.number()?);
        if values.len() > 2 * LIMIT {
            return fail("too many SVG coordinates");
        }
    }
    Ok(values)
}
type Matrix = [f64; 6];
fn affine([a, b, c, d, e, f]: Matrix) -> Affine {
    Affine { a, b, c, d, e, f }
}
fn apply(m: Matrix, p: P) -> P {
    affine(m).apply(p)
}
fn concat(m: Matrix, n: Matrix) -> Matrix {
    let Affine { a, b, c, d, e, f } = affine(n).then(affine(m));
    [a, b, c, d, e, f]
}
fn transform(mut m: Matrix, mut input: &str) -> R<Matrix> {
    while !input.trim().is_empty() {
        let (name, tail) = input.split_once('(').ok_or("invalid SVG transform")?;
        let (args, tail) = tail.split_once(')').ok_or("invalid SVG transform")?;
        let values = list(args)?;
        let t = match (
            name.trim_matches(|c: char| c == ',' || c.is_ascii_whitespace()),
            values.as_slice(),
        ) {
            ("matrix", [a, b, c, d, e, f]) => [*a, *b, *c, *d, *e, *f],
            ("translate", [x]) => [1., 0., 0., 1., *x, 0.],
            ("translate", [x, y]) => [1., 0., 0., 1., *x, *y],
            ("scale", [s]) => [*s, 0., 0., *s, 0., 0.],
            ("scale", [x, y]) => [*x, 0., 0., *y, 0., 0.],
            ("rotate", [a] | [a, _, _]) => {
                let (s, c) = a.to_radians().sin_cos();
                let (x, y) = if values.len() == 3 {
                    (values[1], values[2])
                } else {
                    (0., 0.)
                };
                [c, s, -s, c, x - c * x + s * y, y - s * x - c * y]
            }
            ("skewX", [a]) => [1., 0., a.to_radians().tan(), 1., 0., 0.],
            ("skewY", [a]) => [1., a.to_radians().tan(), 0., 1., 0., 0.],
            _ => return fail("invalid SVG transform or arity"),
        };
        m = concat(m, t);
        if m.iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD) {
            return fail("SVG transform out of range");
        }
        input = tail;
    }
    Ok(m)
}
fn similarity([a, b, c, d, _, _]: Matrix) -> R<f64> {
    let u = [a, b];
    let v = [c, d];
    let s = norm(u);
    if (norm(v) - s).abs() > 1e-8 * s || dot(u, v).abs() > 1e-8 * s * s {
        return fail("SVG stroke or radial gradient needs a uniform scale");
    }
    Ok(s)
}

fn color(s: &str) -> R<J> {
    let c = match s {
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "blue" => "#0000ff",
        "green" => "#008000",
        "gray" | "grey" => "#808080",
        "yellow" => "#ffff00",
        x if x.len() == 4 && x.starts_with('#') && x.is_ascii() => {
            let expanded = x[1..].chars().flat_map(|c| [c, c]).collect::<String>();
            return color(&format!("#{expanded}"));
        }
        x if x.starts_with("rgb(") && x.ends_with(')') => {
            let v = nums(list(&x[4..x.len() - 1])?);
            rgb(&v, "svg.color")?;
            return Ok(v);
        }
        _ => s,
    };
    let value = st(c);
    rgb(&value, "svg.color")?;
    Ok(value)
}

impl<'a> Node<'a> {
    fn get(&self, k: &str) -> Option<&'a str> {
        self.attrs.get(k).copied()
    }
    fn n(&self, k: &str, d: f64) -> R<f64> {
        self.get(k).map_or(Ok(d), num)
    }
    fn geometry(&self, tol: f64) -> R<Paths> {
        if !self.children.is_empty()
            && self
                .children
                .iter()
                .any(|n| !matches!(n.tag, "title" | "desc"))
        {
            return fail("unsupported nested SVG graphic");
        }
        let mut p = vec![];
        match self.tag {
            "path" => return path::parse(self.get("d").ok_or("path requires d")?, tol),
            "line" => p.extend([
                [self.n("x1", 0.)?, self.n("y1", 0.)?],
                [self.n("x2", 0.)?, self.n("y2", 0.)?],
            ]),
            "polyline" | "polygon" => {
                let mut it = Numbers(self.get("points").ok_or("expected points")?);
                while it.peek().is_some() {
                    p.push(it.pair()?);
                    if p.len() >= LIMIT {
                        return fail("too many SVG points");
                    }
                }
                if p.len() < 2 {
                    return fail("SVG needs two or more points");
                }
                if self.tag == "polygon" {
                    p.push(p[0]);
                }
            }
            "circle" | "ellipse" => {
                let c = [self.n("cx", 0.)?, self.n("cy", 0.)?];
                let r = if self.tag == "circle" {
                    [positive(self.n("r", 0.)?, "r")?; 2]
                } else {
                    [
                        positive(self.n("rx", 0.)?, "rx")?,
                        positive(self.n("ry", 0.)?, "ry")?,
                    ]
                };
                p.push(add(c, [r[0], 0.]));
                path::ellipse(&mut p, c, r, 0., 0., TAU, tol);
                *p.last_mut().unwrap() = p[0];
            }
            "rect" => {
                let size = [
                    positive(self.n("width", 0.)?, "width")? * 0.5,
                    positive(self.n("height", 0.)?, "height")? * 0.5,
                ];
                let center = add(size, [self.n("x", 0.)?, self.n("y", 0.)?]);
                let radii = [
                    self.n("rx", self.n("ry", 0.)?)?.min(size[0]),
                    self.n("ry", self.n("rx", 0.)?)?.min(size[1]),
                ];
                if radii.iter().any(|x| *x < 0.) {
                    return fail("negative SVG radius");
                }
                p = rect(size, radii, tol)
                    .into_iter()
                    .map(|x| add(x, center))
                    .collect();
            }
            _ => return fail(&format!("unexpected SVG {}", self.tag)),
        }
        Ok(vec![p])
    }

    fn gradient(&self, mat: Matrix, paths: &Paths) -> R<J> {
        if !(2..=256).contains(&self.children.len()) {
            return fail("SVG gradient needs 2..256 stops");
        }
        let mut m = match self.get("gradientUnits").unwrap_or("objectBoundingBox") {
            "objectBoundingBox" => {
                let [x, y, r, b] = bounds(paths.iter()).ok_or("empty gradient geometry")?;
                concat(mat, [r - x, 0., 0., b - y, x, y])
            }
            "userSpaceOnUse" => mat,
            _ => return fail("unsupported gradientUnits"),
        };
        m = transform(m, self.get("gradientTransform").unwrap_or(""))?;
        let mut stops = vec![];
        for child in &self.children {
            if child.tag != "stop" || child.n("stop-opacity", 1.)? != 1. {
                return fail("SVG gradients need opaque stop elements");
            }
            let offset = fraction(child.get("offset").unwrap_or("0"))?;
            stops.push(arr([
                J::Num(offset),
                color(child.get("stop-color").unwrap_or("black"))?,
            ]));
        }
        if self.get("spreadMethod").is_some_and(|s| s != "pad") {
            return fail("only SVG pad gradients are supported");
        }
        let axis = |key: &str, d: f64| -> R<f64> {
            let Some(x) = self.get(key) else {
                return Ok(d);
            };
            if x.ends_with('%') && self.get("gradientUnits") == Some("userSpaceOnUse") {
                return fail("use absolute gradient coordinates with userSpaceOnUse");
            }
            fraction(x)
        };
        if self.tag == "radialGradient" {
            let c = [axis("cx", 0.5)?, axis("cy", 0.5)?];
            if axis("fx", c[0])? != c[0] || axis("fy", c[1])? != c[1] {
                return fail("off-center radial gradient is unsupported");
            }
            Ok(obj([(
                "radial",
                obj([
                    ("center", nums(apply(m, c))),
                    ("r", J::Num(axis("r", 0.5)? * similarity(m)?)),
                    ("stops", arr(stops)),
                ]),
            )]))
        } else {
            let a = [axis("x1", 0.)?, axis("y1", 0.)?];
            let b = [axis("x2", 1.)?, axis("y2", 0.)?];
            let from = apply(m, a);
            let [x, y] = sub(b, a);
            let [u, v, w, z, _, _] = m;
            let normal = [x * z - y * v, y * u - x * w];
            let to = add(
                from,
                mul(
                    normal,
                    (u * z - v * w) * (x * x + y * y) / dot(normal, normal).max(1e-32),
                ),
            );
            Ok(obj([(
                "linear",
                obj([
                    ("from", nums(from)),
                    ("to", nums(to)),
                    ("stops", arr(stops)),
                ]),
            )]))
        }
    }
}

struct Scene<'a> {
    gradients: BTreeMap<&'a str, &'a Node<'a>>,
    ids: BTreeMap<&'a str, &'a Node<'a>>,
    visits: usize,
    refs: Vec<&'a str>,
    vertices: usize,
}
impl<'a> Scene<'a> {
    fn emit(&mut self, node: &'a Node<'a>, parent: Matrix, inherited: &Attrs<'a>) -> R<Vec<J>> {
        if matches!(
            node.tag,
            "defs" | "title" | "desc" | "linearGradient" | "radialGradient" | "style" | "clipPath"
        ) || node.get("display") == Some("none")
        {
            return Ok(vec![]);
        }
        self.visits += 1;
        if self.visits > 8192 {
            return fail("SVG exceeds reference expansion budget");
        }
        let m = transform(parent, node.get("transform").unwrap_or(""))?;
        let mut attrs = inherited.clone();
        for k in [
            "fill",
            "fill-rule",
            "fill-opacity",
            "stroke",
            "stroke-linecap",
            "stroke-linejoin",
            "stroke-width",
            "stroke-dasharray",
            "stroke-dashoffset",
            "stroke-opacity",
            "color",
            "visibility",
        ] {
            if let Some(v) = node.get(k) {
                attrs.insert(k, v);
            }
        }
        let get = |k: &str, default: &'a str| attrs.get(k).copied().unwrap_or(default);
        let opacity = fraction(node.get("opacity").unwrap_or("1"))?;
        if !(0.0..=1.).contains(&opacity) {
            return fail("SVG opacity out of range");
        }
        let mut layers = vec![];
        if node.tag == "use" {
            let id = node
                .get("href")
                .or_else(|| node.get("xlink:href"))
                .and_then(|x| x.strip_prefix('#'))
                .ok_or("SVG use needs a local #id")?;
            let target = *self.ids.get(id).ok_or("missing SVG use reference")?;
            if self.refs.len() >= 8 || self.refs.contains(&id) {
                return fail("recursive SVG use or depth exceeds eight references");
            }
            if matches!(
                target.tag,
                "svg" | "defs" | "clipPath" | "style" | "linearGradient" | "radialGradient"
            ) {
                return fail("SVG use expects a graphic or group");
            }
            let shift = [1., 0., 0., 1., node.n("x", 0.)?, node.n("y", 0.)?];
            self.refs.push(id);
            layers = self.emit(target, concat(m, shift), &attrs)?;
            self.refs.pop();
        } else if matches!(node.tag, "svg" | "g") {
            for child in &node.children {
                if child.tag == "svg" {
                    return fail("nested SVG roots are unsupported");
                }
                layers.extend(self.emit(child, m, &attrs)?);
            }
        } else if get("visibility", "visible") == "visible" {
            let scale = norm([m[0], m[1]]).max(norm([m[2], m[3]]));
            let paths = node.geometry((TOL / scale.max(1e-6)).max(1e-10))?;
            self.vertices += paths.iter().map(Vec::len).sum::<usize>();
            if self.vertices > 4 * LIMIT {
                return fail("SVG exceeds flattened vertex budget");
            }
            let mut d = String::new();
            for p in &paths {
                for (i, &pt) in p.iter().enumerate() {
                    let [x, y] = apply(m, pt);
                    let command = if i == 0 { 'M' } else { 'L' };
                    write!(d, "{command}{x} {y}").unwrap();
                }
            }
            let resolve = |name| {
                if name == "currentColor" {
                    get("color", "black")
                } else {
                    name
                }
            };
            let fill = resolve(get("fill", "black"));
            if !matches!(fill, "none" | "transparent") && node.tag != "line" {
                let paint = if let Some(id) =
                    fill.strip_prefix("url(#").and_then(|s| s.strip_suffix(')'))
                {
                    let gradient = self.gradients.get(id).ok_or("missing SVG gradient")?;
                    self.vertices += gradient.children.len();
                    gradient.gradient(m, &paths)?
                } else {
                    color(fill)?
                };
                let path = obj([("d", st(&d)), ("rule", st(get("fill-rule", "nonzero")))]);
                layers.push(obj([
                    ("path", path),
                    ("fill", paint),
                    ("opacity", J::Num(fraction(get("fill-opacity", "1"))?)),
                ]));
            }
            let stroke = resolve(get("stroke", "none"));
            if !matches!(stroke, "none" | "transparent") && num(get("stroke-width", "1"))? != 0. {
                let scale = similarity(m)?;
                let width = positive(num(get("stroke-width", "1"))?, "stroke-width")? * scale;
                let mut v = obj([
                    ("w", J::Num(width)),
                    ("color", color(stroke)?),
                    ("cap", st(get("stroke-linecap", "butt"))),
                    ("join", st(get("stroke-linejoin", "miter"))),
                ]);
                if get("stroke-dasharray", "none") != "none" {
                    let dash = list(get("stroke-dasharray", ""))?;
                    if dash.len() > 256 {
                        return fail("SVG stroke-dasharray takes at most 256 lengths");
                    }
                    self.vertices += dash.len();
                    v["dash"] = nums(dash.iter().map(|x| x * scale));
                    v["dash_offset"] = J::Num(num(get("stroke-dashoffset", "0"))? * scale);
                }
                layers.push(obj([
                    ("path", st(&d)),
                    ("stroke", v),
                    ("opacity", J::Num(fraction(get("stroke-opacity", "1"))?)),
                ]));
            }
        }
        let clip = node.get("clip-path").filter(|x| *x != "none");
        if (opacity != 1. || clip.is_some()) && !layers.is_empty() {
            let mut group = obj([
                ("group", obj([("layers", arr(layers))])),
                ("opacity", J::Num(opacity)),
            ]);
            if let Some(url) = clip {
                let id = url
                    .strip_prefix("url(#")
                    .and_then(|s| s.strip_suffix(')'))
                    .ok_or("SVG clip-path requires url(#id)")?;
                let clip = *self.ids.get(id).ok_or("missing SVG clip-path target")?;
                if clip.tag != "clipPath"
                    || clip
                        .get("clipPathUnits")
                        .is_some_and(|s| s != "userSpaceOnUse")
                    || clip.children.len() != 1
                {
                    return fail("SVG clipPath requires one user-space geometry");
                }
                let child = &clip.children[0];
                let mat = transform(
                    transform(m, clip.get("transform").unwrap_or(""))?,
                    child.get("transform").unwrap_or(""),
                )?;
                let scale = norm([mat[0], mat[1]]).max(norm([mat[2], mat[3]]));
                let mut d = String::new();
                for p in child.geometry(TOL / scale.max(1e-6))? {
                    self.vertices += p.len();
                    if self.vertices > 4 * LIMIT {
                        return fail("SVG clip exceeds vertex budget");
                    }
                    for (i, pt) in p.into_iter().enumerate() {
                        let [x, y] = apply(mat, pt);
                        let cmd = if i == 0 { 'M' } else { 'L' };
                        write!(&mut d, "{cmd}{x} {y}").unwrap();
                    }
                }
                let rule = child
                    .get("clip-rule")
                    .or_else(|| clip.get("clip-rule"))
                    .unwrap_or("nonzero");
                group["mask"] = obj([("path", obj([("d", st(&d)), ("rule", st(rule))]))]);
            }
            return Ok(vec![group]);
        }
        Ok(layers)
    }
}
pub(super) fn parse(src: &str) -> R<Vec<J>> {
    let root = read(src)?;
    let [x, y, w, h] = if let Some(v) = root.get("viewBox") {
        list(v)?
            .try_into()
            .map_err(|_| "expected four SVG viewBox values")?
    } else {
        [0., 0., root.n("width", 0.)?, root.n("height", 0.)?]
    };
    if h < 1e-6 || w <= 0. {
        return fail("SVG needs a positive viewBox or width and height");
    }
    let mat = [
        1. / h,
        0.,
        0.,
        1. / h,
        -(x + w * 0.5) / h,
        -(y + h * 0.5) / h,
    ];
    let mut scene = Scene {
        gradients: BTreeMap::new(),
        ids: BTreeMap::new(),
        refs: vec![],
        visits: 0,
        vertices: 0,
    };
    fn collect<'a>(node: &'a Node<'a>, ids: &mut BTreeMap<&'a str, &'a Node<'a>>) -> R<()> {
        if let Some(id) = node.get("id")
            && ids.insert(id, node).is_some()
        {
            return fail("duplicate SVG id");
        }
        for child in &node.children {
            collect(child, ids)?;
        }
        Ok(())
    }
    collect(&root, &mut scene.ids)?;
    for node in root
        .children
        .iter()
        .flat_map(|n| std::iter::once(n).chain(n.children.iter()))
    {
        if matches!(node.tag, "linearGradient" | "radialGradient") {
            let id = node.get("id").ok_or("SVG gradient needs id")?;
            if scene.gradients.insert(id, node).is_some() {
                return fail("duplicate SVG gradient id");
            }
        }
    }
    let result = scene.emit(&root, mat, &Attrs::new())?;
    if result.is_empty() {
        return fail("SVG contains no painted graphics");
    }
    Ok(result)
}
