// Attribute-oriented XML subset used by MarkovJunior. No DTD or external entities.
use super::R;

#[derive(Clone, Debug, Default)]
pub struct Xml {
    pub name: String,
    pub attrs: std::collections::BTreeMap<String, String>,
    pub children: Vec<Xml>,
}
impl Xml {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }
    pub fn req(&self, key: &str) -> R<&str> {
        self.attr(key)
            .ok_or_else(|| format!("<{}> requires {key}", self.name))
    }
    pub fn get<T: std::str::FromStr>(&self, key: &str, default: T) -> R<T> {
        let Some(s) = self.attr(key) else {
            return Ok(default);
        };
        s.trim()
            .parse()
            .map_err(|_| format!("invalid {key}={s:?} on <{}>", self.name))
    }
    pub fn flag(&self, key: &str, default: bool) -> R<bool> {
        let Some(s) = self.attr(key) else {
            return Ok(default);
        };
        let s = s.trim();
        if s.eq_ignore_ascii_case("true") {
            Ok(true)
        } else if s.eq_ignore_ascii_case("false") {
            Ok(false)
        } else {
            Err(format!("invalid boolean {key} on <{}>", self.name))
        }
    }
}
fn name<'a>(s: &mut &'a str) -> R<&'a str> {
    let n = s
        .bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || b"_:-.".contains(c))
        .count();
    if n == 0 || s.as_bytes()[0].is_ascii_digit() || s.starts_with(['-', '.']) {
        return Err("expected XML name".into());
    }
    let (v, rest) = s.split_at(n);
    *s = rest;
    Ok(v)
}
fn decode(mut s: &str) -> R<String> {
    let mut out = String::with_capacity(s.len());
    while let Some((before, tail)) = s.split_once('&') {
        out.push_str(before);
        let (entity, after) = tail.split_once(';').ok_or("unfinished XML entity")?;
        let ch = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "apos" => '\'',
            "quot" => '"',
            _ => {
                let (digits, base) = if let Some(x) = entity.strip_prefix("#x") {
                    (x, 16)
                } else {
                    (entity.strip_prefix('#').ok_or("unknown XML entity")?, 10)
                };
                u32::from_str_radix(digits,base).ok().and_then(char::from_u32)
                    .filter(|&c|matches!(c,'\t'|'\r'|'\n'|' '..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..))
                    .ok_or("invalid XML character")?
            }
        };
        out.push(ch);
        s = after;
    }
    out.push_str(s);
    Ok(out)
}
pub fn parse(src: &str) -> R<Xml> {
    if src.len() > 16 * 1024 * 1024 || src.bytes().any(|b| b < 32 && !matches!(b, 9 | 10 | 13)) {
        return Err("oversized XML or invalid control character".into());
    }
    let mut s = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut stack: Vec<Xml> = Vec::new();
    let mut root = None;
    let mut tokens = 0;
    while !s.is_empty() {
        let (text, rest) = s.split_once('<').unwrap_or((s, ""));
        if !text.trim().is_empty() && stack.is_empty() {
            return Err("text outside root".into());
        }
        // Some models contain free-form inline annotations ignored by XElement.Elements().
        if text.contains('&') {
            decode(text)?;
        }
        if s.len() == text.len() {
            break;
        }
        s = rest;
        if s.starts_with("!--") || s.starts_with('?') || s.starts_with("![CDATA[") {
            let end = if let Some(body) = s.strip_prefix("!--") {
                s = body;
                "-->"
            } else if s.starts_with('?') {
                "?>"
            } else {
                if stack.is_empty() {
                    return Err("CDATA outside root".into());
                }
                "]]>"
            };
            s = s.split_once(end).ok_or("unfinished XML annotation")?.1;
            continue;
        }
        let node = if let Some(mut close) = s.strip_prefix('/') {
            let tag = name(&mut close)?;
            s = close
                .trim_start()
                .strip_prefix('>')
                .ok_or("bad closing tag")?;
            let node = stack.pop().ok_or("unexpected closing tag")?;
            if node.name != tag {
                return Err(format!("expected </{}>, got </{tag}>", node.name));
            }
            node
        } else {
            if stack.len() >= 128 || tokens >= 262144 {
                return Err("XML tree too large".into());
            }
            tokens += 1;
            let mut node = Xml {
                name: name(&mut s)?.to_owned(),
                ..Xml::default()
            };
            loop {
                let old = s.len();
                s = s.trim_start();
                if s.starts_with("/>") || s.starts_with('>') {
                    break;
                }
                if old == s.len() || tokens >= 262144 {
                    return Err("bad or excessive XML attributes".into());
                }
                tokens += 1;
                let key = name(&mut s)?;
                s = s
                    .trim_start()
                    .strip_prefix('=')
                    .ok_or("expected =")?
                    .trim_start();
                let q = s
                    .chars()
                    .next()
                    .filter(|c| matches!(c, '\'' | '"'))
                    .ok_or("expected quoted value")?;
                let (raw, tail) = s[1..].split_once(q).ok_or("unclosed XML attribute")?;
                if raw.contains('<') {
                    return Err("unescaped < in attribute".into());
                }
                let value = if raw.contains(['\r', '\n', '\t']) {
                    decode(&raw.replace("\r\n", " ").replace(['\r', '\n', '\t'], " "))?
                } else {
                    decode(raw)?
                };
                if node.attrs.insert(key.to_owned(), value).is_some() {
                    return Err(format!("duplicate XML attribute {key}"));
                }
                s = tail;
            }
            if let Some(tail) = s.strip_prefix('>') {
                s = tail;
                stack.push(node);
                continue;
            }
            s = &s[2..];
            node
        };
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node)
        } else if root.replace(node).is_some() {
            return Err("multiple XML roots".into());
        }
    }
    if !stack.is_empty() {
        return Err("unclosed XML element".into());
    }
    root.ok_or_else(|| "missing XML root".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_xml() {
        let x=parse("\u{feff}<?xml version='1.0'?><one origin='True'><!--A--><rule in='&#x42;&amp;'/> 설명 </one>").unwrap();
        assert!(x.flag("origin", false).unwrap());
        assert_eq!(x.children[0].attr("in"), Some("B&"));
        assert!(parse("<a><!--><one/>--></a>").unwrap().children.is_empty());
        for invalid in [
            "<a></b>",
            "<one>",
            "<a/><b/>",
            "<!DOCTYPE a><a/>",
            "<one x='a' x='b'/>",
            "<a/><",
            "<a x='&bad;'/>",
            "<a x='&#0;'/>",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
        assert!(parse(&"<a>".repeat(200)).is_err());
    }
}
