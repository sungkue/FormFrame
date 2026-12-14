use crate::{R, fail};
use std::{
    collections::BTreeMap,
    ops::{Index, IndexMut},
};

#[derive(Clone, Debug, PartialEq, Default)]
pub enum J {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(BTreeMap<String, J>),
}
impl Index<&str> for J {
    type Output = J;
    fn index(&self, k: &str) -> &J {
        if let J::Obj(a) = self {
            a.get(k).unwrap_or(&J::Null)
        } else {
            &J::Null
        }
    }
}
impl IndexMut<&str> for J {
    fn index_mut(&mut self, k: &str) -> &mut J {
        if let J::Obj(a) = self {
            a.entry(k.into()).or_default()
        } else {
            panic!("expected JSON object")
        }
    }
}
impl J {
    /// Unlike mutable indexing, looking up an optional field does not insert a null.
    pub(crate) fn get_mut(&mut self, key: &str) -> Option<&mut J> {
        match self {
            Self::Obj(fields) => fields.get_mut(key),
            _ => None,
        }
    }

    /// What a value is, for "expected X, got Y" errors: kind plus a short preview of scalars.
    pub(crate) fn got(&self) -> String {
        match self {
            Self::Null => "null".into(),
            Self::Bool(x) => format!("boolean {x}"),
            Self::Num(x) => format!("number {x}"),
            Self::Str(x) if x.chars().count() > 32 => {
                format!("string {:?}...", x.chars().take(32).collect::<String>())
            }
            Self::Str(x) => format!("string {x:?}"),
            Self::Arr(a) => format!("array of {} items", a.len()),
            Self::Obj(_) => "object".into(),
        }
    }
    fn expected<T>(&self, what: &str) -> R<T> {
        fail(&format!("expected {what}, got {}", self.got()))
    }
    pub fn items(&self) -> R<&[J]> {
        match self {
            Self::Arr(x) => Ok(x),
            _ => self.expected("array"),
        }
    }
    pub fn obj(&self) -> R<&BTreeMap<String, J>> {
        match self {
            Self::Obj(x) => Ok(x),
            _ => self.expected("object"),
        }
    }
    pub fn s(&self) -> R<&str> {
        match self {
            Self::Str(x) => Ok(x),
            _ => self.expected("string"),
        }
    }
    pub fn f(&self) -> R<f64> {
        match self {
            Self::Num(x) => Ok(*x),
            _ => self.expected("finite number"),
        }
    }
    pub fn u(&self) -> R<usize> {
        match self {
            Self::Num(x) if *x >= 0. && x.fract() == 0. && *x <= u32::MAX as f64 => Ok(*x as usize),
            _ => self.expected("unsigned integer"),
        }
    }
    pub fn flag(&self) -> R<bool> {
        match self {
            Self::Bool(x) => Ok(*x),
            Self::Num(x) if *x == 0. || *x == 1. => Ok(*x == 1.),
            _ => self.expected("boolean"),
        }
    }
    pub fn opt_u(&self, d: usize) -> R<usize> {
        if *self == J::Null { Ok(d) } else { self.u() }
    }
    pub fn opt_f(&self, d: f64) -> R<f64> {
        if *self == J::Null { Ok(d) } else { self.f() }
    }
    pub fn list(&self) -> R<&[J]> {
        if *self == J::Null {
            Ok(&[])
        } else {
            self.items()
        }
    }
    pub fn push(&mut self, v: J) -> R<usize> {
        if *self == J::Null {
            *self = arr([])
        }
        if let Self::Arr(a) = self {
            a.push(v);
            Ok(a.len() - 1)
        } else {
            fail("expected array")
        }
    }
    pub fn numbers<const N: usize>(&self) -> R<[f64; N]> {
        let a = self.items()?;
        if a.len() != N {
            return fail(&format!("expected {N} numbers, got {} items", a.len()));
        }
        let mut res = [0.; N];
        for (v, x) in res.iter_mut().zip(a) {
            *v = x.f()?
        }
        Ok(res)
    }
    pub fn footprint(&self) -> usize {
        let inline = std::mem::size_of::<Self>();
        match self {
            Self::Str(s) => inline + s.capacity(),
            Self::Arr(a) => {
                inline
                    + (a.capacity() - a.len()) * inline
                    + a.iter().map(Self::footprint).sum::<usize>()
            }
            Self::Obj(o) => {
                inline
                    + o.iter()
                        .map(|(k, v)| 64 + k.capacity() + v.footprint())
                        .sum::<usize>()
            }
            _ => inline,
        }
    }
    /// Every number as the value it holds: files, IPC frames, hashes.
    pub fn dump(&self) -> String {
        let mut s = String::new();
        self.encode(&mut s, false);
        s
    }
    /// The text of a reply, read by an LLM: a non-integer at 6 significant digits, never coarser than
    /// 0.001 (a frame time or a far position keeps its value), in its shortest form (`0.5`,
    /// `1.7e-6`), -0 as 0; an integer (id, frame, count, bytes) exact. Under an
    /// `adjusted` key every number stays exact, so a `got` never prints equal to its `used`.
    /// Executable loop beats keep their timing and playback rate in phase when reused as input.
    pub fn reply_text(&self) -> String {
        let mut s = String::new();
        self.encode(&mut s, true);
        s
    }
    fn encode(&self, s: &mut String, round: bool) {
        use std::fmt::Write;
        match self {
            Self::Null => s.push_str("null"),
            Self::Bool(x) => s.push_str(if *x { "true" } else { "false" }),
            Self::Num(x) if round && x.fract() != 0. => {
                let decimals = (5 - x.abs().log10().floor() as i32).max(3) as usize;
                let x: f64 = format!("{x:.decimals$}").parse().unwrap_or(*x);
                let (plain, sci) = (format!("{x}"), format!("{x:e}"));
                s.push_str(if sci.len() < plain.len() {
                    &sci
                } else {
                    &plain
                })
            }
            Self::Num(x) if round => write!(s, "{}", x + 0.).unwrap(),
            Self::Num(x) => write!(s, "{x}").unwrap(),
            Self::Str(x) => {
                s.push('"');
                for c in x.chars() {
                    match c {
                        '"' => s.push_str("\\\""),
                        '\\' => s.push_str("\\\\"),
                        '\n' => s.push_str("\\n"),
                        '\r' => s.push_str("\\r"),
                        '\t' => s.push_str("\\t"),
                        c if c < ' ' => write!(s, "\\u{:04x}", c as u32).unwrap(),
                        c => s.push(c),
                    }
                }
                s.push('"')
            }
            Self::Arr(a) => {
                s.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        s.push(',')
                    }
                    v.encode(s, round)
                }
                s.push(']')
            }
            Self::Obj(a) => {
                s.push('{');
                let cycle = round
                    && a.get("loop") == Some(&Self::Bool(true))
                    && a.contains_key("clip")
                    && a.contains_key("speed");
                for (i, (k, v)) in a.iter().enumerate() {
                    if i > 0 {
                        s.push(',')
                    }
                    st(k).encode(s, false);
                    s.push(':');
                    let timing = cycle && matches!(k.as_str(), "t0" | "t1" | "speed");
                    v.encode(s, round && k != "adjusted" && !timing)
                }
                s.push('}')
            }
        }
    }
}
pub fn st(s: &str) -> J {
    J::Str(s.into())
}
pub fn num(x: usize) -> J {
    J::Num(x as f64)
}
pub fn arr(a: impl IntoIterator<Item = J>) -> J {
    J::Arr(a.into_iter().collect())
}
pub fn nums(a: impl IntoIterator<Item = f64>) -> J {
    arr(a.into_iter().map(J::Num))
}
pub fn obj<const N: usize>(a: [(&str, J); N]) -> J {
    J::Obj(a.into_iter().map(|(k, v)| (k.into(), v)).collect())
}
pub fn parse(b: &[u8]) -> R<J> {
    parse_with(b, |p| p.value(0))
}
pub(crate) fn parse_with(b: &[u8], read: impl FnOnce(&mut Parser<'_>) -> R<J>) -> R<J> {
    let src = std::str::from_utf8(b)
        .map_err(|e| {
            format!(
                "not JSON text: invalid UTF-8 at byte {} (a binary file where a JSON file is expected?)",
                e.valid_up_to()
            )
        })?
        .trim_start_matches('\u{feff}');
    if src.trim().is_empty() {
        return fail("empty input: expected a JSON value");
    }
    let mut p = Parser(src);
    let parsed = read(&mut p).and_then(|j| {
        p.0 = p.0.trim_start();
        if p.0.is_empty() {
            Ok(j)
        } else {
            fail("trailing JSON")
        }
    });
    parsed.map_err(|e| {
        let before = &src[..src.len() - p.0.len()];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        format!("invalid JSON at line {line}, column {column}: {e}").into()
    })
}
pub(crate) struct Parser<'a>(&'a str);
impl Parser<'_> {
    fn take(&mut self, s: &str) -> bool {
        self.0 = self.0.trim_start();
        if let Some(t) = self.0.strip_prefix(s) {
            self.0 = t;
            true
        } else {
            false
        }
    }
    fn hex(&mut self) -> R<u32> {
        let s = self.0.get(..4).ok_or("bad unicode escape")?;
        let n = u32::from_str_radix(s, 16)?;
        self.0 = &self.0[4..];
        Ok(n)
    }
    fn string(&mut self) -> R<String> {
        if !self.take("\"") {
            return fail("expected quoted string");
        }
        let mut s = String::new();
        loop {
            let i = self.0.find(['"', '\\']).ok_or("unterminated string")?;
            let raw = &self.0[..i];
            if raw.bytes().any(|b| b < 32) {
                return fail("control in string");
            }
            s.push_str(raw);
            let delim = self.0.as_bytes()[i];
            self.0 = &self.0[i + 1..];
            if delim == b'"' {
                return Ok(s);
            }
            let c = *self.0.as_bytes().first().ok_or("bad escape")?;
            self.0 = self.0.get(1..).ok_or("bad escape")?;
            s.push(match c {
                b'"' => '"',
                b'\\' => '\\',
                b'/' => '/',
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\x08',
                b'f' => '\x0c',
                b'u' => {
                    let mut n = self.hex()?;
                    if (0xd800..=0xdbff).contains(&n) {
                        self.0 = self.0.strip_prefix("\\u").ok_or("bad surrogate")?;
                        let low = self.hex()?;
                        if !(0xdc00..=0xdfff).contains(&low) {
                            return fail("bad surrogate");
                        }
                        n = 0x10000 + ((n - 0xd800) << 10) + low - 0xdc00
                    }
                    char::from_u32(n).ok_or("bad unicode")?
                }
                _ => return fail("bad escape"),
            })
        }
    }
    pub(crate) fn fields(
        &mut self,
        d: usize,
        mut read: impl FnMut(&mut Self, &str, &BTreeMap<String, J>) -> R<J>,
    ) -> R<J> {
        if d > 100 || !self.take("{") {
            return self.value(d);
        }
        let mut m = BTreeMap::new();
        if !self.take("}") {
            loop {
                let k = self.string()?;
                if !self.take(":") {
                    return fail("missing colon");
                }
                let v = read(self, &k, &m)?;
                if m.insert(k, v).is_some() {
                    return fail("duplicate JSON key");
                }
                if self.take("}") {
                    break;
                }
                if !self.take(",") {
                    return fail("missing comma");
                }
            }
        }
        Ok(J::Obj(m))
    }
    pub(crate) fn elements(
        &mut self,
        d: usize,
        mut read: impl FnMut(&mut Self, usize) -> R<()>,
    ) -> R<usize> {
        if d > 100 {
            return fail("JSON nesting limit");
        }
        if !self.take("[") {
            return fail("expected array");
        }
        let mut n = 0;
        if !self.take("]") {
            loop {
                read(self, n)?;
                n += 1;
                if self.take("]") {
                    break;
                }
                if !self.take(",") {
                    return fail("missing comma");
                }
            }
        }
        Ok(n)
    }
    pub(crate) fn skip(&mut self, d: usize) -> R<()> {
        if d > 100 {
            return fail("JSON nesting limit");
        }
        // Short decimal tokens emitted by dump are always finite. Anything
        // outside this subset, including exponents, takes the regular parser.
        let bytes = self.0.as_bytes();
        let mut n = usize::from(bytes.first() == Some(&b'-'));
        if bytes.get(n).is_some_and(u8::is_ascii_digit) {
            while bytes.get(n).is_some_and(u8::is_ascii_digit) {
                n += 1;
            }
            if bytes.get(n) == Some(&b'.') && bytes.get(n + 1).is_some_and(u8::is_ascii_digit) {
                n += 1;
                while bytes.get(n).is_some_and(u8::is_ascii_digit) {
                    n += 1;
                }
            }
            if n <= 64 && matches!(bytes.get(n), Some(b',' | b']' | b'}')) {
                self.0 = &self.0[n..];
                return Ok(());
            }
        }
        match self.0.trim_start().as_bytes().first() {
            Some(b'[') => self.elements(d, |p, _| p.skip(d + 1)).map(drop),
            Some(b'{') => self
                .fields(d, |p, _, _| {
                    p.skip(d + 1)?;
                    Ok(J::Null)
                })
                .map(drop),
            _ => self.value(d).map(drop),
        }
    }
    pub(crate) fn value(&mut self, d: usize) -> R<J> {
        if d > 100 {
            return fail("JSON nesting limit");
        }
        self.0 = self.0.trim_start();
        if self.0.starts_with('{') {
            return self.fields(d, |p, _, _| p.value(d + 1));
        }
        if self.0.starts_with('[') {
            let mut a = vec![];
            self.elements(d, |p, _| {
                a.push(p.value(d + 1)?);
                Ok(())
            })?;
            return Ok(J::Arr(a));
        }
        if self.0.starts_with('"') {
            return Ok(J::Str(self.string()?));
        }
        for (k, v) in [
            ("true", J::Bool(true)),
            ("false", J::Bool(false)),
            ("null", J::Null),
        ] {
            if self.take(k) {
                return Ok(v);
            }
        }
        let n = self
            .0
            .find(|c: char| !matches!(c, '0'..='9' | 'e' | 'E' | '-' | '+' | '.'))
            .unwrap_or(self.0.len());
        if n == 0 {
            return match self.0.chars().next() {
                Some(c) => fail(&format!("unexpected character '{c}'")),
                None => fail("unexpected end of input"),
            };
        }
        let v = self.0[..n].parse::<f64>()?;
        if !v.is_finite() {
            return fail("nonfinite number");
        }
        self.0 = &self.0[n..];
        Ok(J::Num(v))
    }
}
