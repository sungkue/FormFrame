use crate::{R, fail, json::*};
use std::{fs::File, io::Read};
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};
pub type Dependency = (PathBuf, SystemTime, u64);
const LIMIT: usize = 128 << 20;
fn uri(
    parent: &Path,
    s: &str,
    deps: &mut Vec<Dependency>,
    digest: Option<&mut crate::batch::sha256::Hash>,
) -> R<Vec<u8>> {
    if let Some(data) = s.strip_prefix("data:") {
        let (media, enc) = data.split_once(',').ok_or("invalid data URI")?;
        if !media.to_ascii_lowercase().ends_with(";base64") {
            return fail("expected base64 data URI");
        }
        let mut out = Vec::with_capacity(enc.len() * 3 / 4);
        let (mut bits, mut carry) = (0, 0u32);
        for c in enc.bytes() {
            if matches!(c, b' ' | b'\t' | b'\r' | b'\n') {
                continue;
            }
            let n = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => break,
                _ => return fail("bad base64 data"),
            };
            carry = (carry << 6) | u32::from(n);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((carry >> bits) as u8)
            }
        }
        return Ok(out);
    }
    let file = external_path(parent, s)?;
    let stat = file.metadata()?;
    deps.push((file.clone(), stat.modified()?, stat.len()));
    let data = read_file(&file, LIMIT as u64)?;
    if let Some(hash) = digest {
        hash.add_source(&[&data])?;
    }
    Ok(data)
}

pub(crate) fn resource_dir(path: &Path) -> R<PathBuf> {
    Ok(path
        .canonicalize()?
        .parent()
        .ok_or("missing model parent")?
        .to_owned())
}

pub(crate) fn external_path(parent: &Path, s: &str) -> R<PathBuf> {
    let mut bytes = vec![];
    let mut i = 0;
    while i < s.len() {
        if s.as_bytes()[i] == b'%' {
            let hex = s.get(i + 1..i + 3).ok_or("bad URI escaping")?;
            bytes.push(u8::from_str_radix(hex, 16)?);
            i += 3
        } else {
            bytes.push(s.as_bytes()[i]);
            i += 1
        }
    }
    let file = parent.join(String::from_utf8(bytes)?).canonicalize()?;
    if !file.starts_with(parent) {
        return fail("resource outside model directory");
    }
    Ok(file)
}
pub fn append(bin: &mut Vec<u8>, data: &[u8]) -> R<usize> {
    let n = bin.len().next_multiple_of(4);
    if n + data.len() > LIMIT {
        return fail("combined model buffers exceed 128 MiB");
    }
    bin.resize(n, 0);
    bin.extend_from_slice(data);
    Ok(n)
}
pub fn pack(
    doc: &mut J,
    mut binary: Vec<u8>,
    path: &Path,
    mut digest: Option<&mut crate::batch::sha256::Hash>,
) -> R<(Vec<u8>, Vec<Dependency>)> {
    let mut dir = None;
    let mut deps = vec![];
    let mut read_uri = |s: &str| {
        let parent = match &dir {
            Some(parent) => parent,
            None => dir.insert(resource_dir(path)?),
        };
        uri(parent, s, &mut deps, digest.as_deref_mut())
    };
    let mut offsets = vec![];
    for (i, b) in doc["buffers"].items()?.iter().enumerate() {
        let len = b["byteLength"].u()?;
        if b["uri"] == J::Null {
            if i != 0 || binary.len() < len {
                return fail("missing model buffer");
            }
            offsets.push(0)
        } else {
            let data = read_uri(b["uri"].s()?)?;
            if data.len() < len {
                return fail("short external buffer");
            }
            offsets.push(append(&mut binary, &data[..len])?)
        }
    }
    if let J::Arr(views) = &mut doc["bufferViews"] {
        for v in views {
            let start = *offsets.get(v["buffer"].u()?).ok_or("bad buffer index")?;
            v["byteOffset"] = num(start + v["byteOffset"].opt_u(0)?);
            v["buffer"] = num(0)
        }
    }
    for i in 0..doc["images"].list()?.len() {
        let image = &doc["images"].items()?[i];
        let Ok(s) = image["uri"].s() else { continue };
        let data = read_uri(s)?;
        let mime = if data.starts_with(b"\x89PNG") {
            "image/png"
        } else if data.starts_with(&[255, 216, 255]) {
            "image/jpeg"
        } else if data.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else if data.starts_with(b"\xabKTX 20") {
            "image/ktx2"
        } else {
            return fail("unsupported image encoding");
        };
        let offset = append(&mut binary, &data)?;
        let view = doc["bufferViews"].push(obj([
            ("buffer", num(0)),
            ("byteOffset", num(offset)),
            ("byteLength", num(data.len())),
        ]))?;
        if let J::Arr(a) = &mut doc["images"]
            && let J::Obj(props) = &mut a[i]
        {
            props.remove("uri");
            props.insert("mimeType".into(), st(mime));
            props.insert("bufferView".into(), num(view));
        }
    }
    for i in 0..doc["accessors"].list()?.len() {
        let a = &doc["accessors"].items()?[i];
        if a["sparse"] == J::Null && a["bufferView"] != J::Null {
            continue;
        }
        let channels = match a["type"].s()? {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return fail("unsupported sparse matrix type"),
        };
        let size = match a["componentType"].u()? {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return fail("bad sparse component"),
        };
        let stride = size * channels;
        let n = a["count"].u()?;
        if n > LIMIT / stride || n * stride + binary.len() > LIMIT {
            return fail("sparse allocation exceeds budget");
        }
        let mut dense = vec![0; n * stride];
        let get = |a: &J| -> R<(&[u8], &J)> {
            let v = doc["bufferViews"]
                .items()?
                .get(a["bufferView"].u()?)
                .ok_or("invalid view")?;
            let start = v["byteOffset"].opt_u(0)?;
            let bytes = binary
                .get(start..start + v["byteLength"].u()?)
                .ok_or("invalid view range")?
                .get(a["byteOffset"].opt_u(0)?..)
                .ok_or("invalid byte offset")?;
            Ok((bytes, v))
        };
        if a["bufferView"] != J::Null {
            let (src, v) = get(a)?;
            let step = v["byteStride"].opt_u(stride)?;
            for (i, row) in dense.chunks_exact_mut(stride).enumerate() {
                row.copy_from_slice(
                    src.get(i * step..i * step + stride)
                        .ok_or("short sparse base")?,
                )
            }
        }
        let sp = &a["sparse"];
        if *sp != J::Null {
            let (idx, _) = get(&sp["indices"])?;
            let (vals, _) = get(&sp["values"])?;
            let nb = match sp["indices"]["componentType"].u()? {
                5121 => 1,
                5123 => 2,
                5125 => 4,
                _ => return fail("bad sparse index type"),
            };
            let mut prev = None;
            for k in 0..sp["count"].u()? {
                let id = idx
                    .get(k * nb..(k + 1) * nb)
                    .ok_or("short sparse indices")?
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (*b as usize) << (8 * i))
                    .sum::<usize>();
                if id >= n || prev.is_some_and(|p| p >= id) {
                    return fail("invalid sparse indices");
                }
                prev = Some(id);
                dense[id * stride..(id + 1) * stride].copy_from_slice(
                    vals.get(k * stride..(k + 1) * stride)
                        .ok_or("short sparse values")?,
                )
            }
        }
        let off = append(&mut binary, &dense)?;
        let view = doc["bufferViews"].push(obj([
            ("buffer", num(0)),
            ("byteOffset", num(off)),
            ("byteLength", num(dense.len())),
        ]))?;
        if let J::Arr(arr) = &mut doc["accessors"]
            && let J::Obj(m) = &mut arr[i]
        {
            m.remove("sparse");
            m.remove("byteOffset");
            m.insert("bufferView".into(), num(view));
        }
    }
    doc["buffers"] = arr([obj([("byteLength", num(binary.len()))])]);
    Ok((binary, deps))
}

pub fn read_file(p: &Path, limit: u64) -> R<Vec<u8>> {
    let f = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let size = f.metadata()?.len();
    if size > limit {
        return fail(&format!(
            "{}: input exceeds memory budget ({size} bytes, limit {limit})",
            p.display()
        ));
    }
    let mut b = vec![];
    f.take(limit + 1).read_to_end(&mut b)?;
    if b.len() as u64 > limit {
        return fail(&format!("{}: input grew beyond limit", p.display()));
    }
    Ok(b)
}
