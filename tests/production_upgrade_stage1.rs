use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_formframe")
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "formframe_p1_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_json(job: &str) -> String {
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(job.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(BTreeMap<String, Val>),
}

impl Val {
    fn get(&self, k: &str) -> &Val {
        match self {
            Val::Obj(m) => m.get(k).unwrap_or(&Val::Null),
            _ => &Val::Null,
        }
    }
    fn as_f64(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            _ => panic!("expected number, got {self:?}"),
        }
    }
    fn as_u64(&self) -> u64 {
        self.as_f64().round() as u64
    }
    fn as_str(&self) -> &str {
        match self {
            Val::Str(s) => s,
            _ => panic!("expected str, got {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => panic!("expected arr, got {self:?}"),
        }
    }
    fn as_arr_or_empty(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => &[],
        }
    }
    fn str_or_empty(&self) -> &str {
        match self {
            Val::Str(s) => s,
            _ => "",
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn str(&mut self) -> String {
        self.i += 1;
        let mut s = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                break;
            }
            if c == b'\\' {
                let esc = self.b[self.i];
                self.i += 1;
                match esc {
                    b'"' => s.push(b'"'),
                    b'\\' => s.push(b'\\'),
                    b'/' => s.push(b'/'),
                    b'n' => s.push(b'\n'),
                    b'r' => s.push(b'\r'),
                    b't' => s.push(b'\t'),
                    _ => s.push(esc),
                }
            } else {
                s.push(c);
            }
        }
        String::from_utf8(s).unwrap()
    }
    fn val(&mut self) -> Val {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                self.ws();
                if self.b[self.i] == b'}' {
                    self.i += 1;
                    return Val::Obj(m);
                }
                loop {
                    self.ws();
                    let k = self.str();
                    self.ws();
                    assert_eq!(self.b[self.i], b':');
                    self.i += 1;
                    let v = self.val();
                    m.insert(k, v);
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    } else {
                        assert_eq!(self.b[self.i], b'}');
                        self.i += 1;
                        break;
                    }
                }
                Val::Obj(m)
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b[self.i] == b']' {
                    self.i += 1;
                    return Val::Arr(a);
                }
                loop {
                    a.push(self.val());
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    } else {
                        assert_eq!(self.b[self.i], b']');
                        self.i += 1;
                        break;
                    }
                }
                Val::Arr(a)
            }
            b'"' => Val::Str(self.str()),
            b't' => {
                self.i += 4;
                Val::Bool(true)
            }
            b'f' => {
                self.i += 5;
                Val::Bool(false)
            }
            b'n' => {
                self.i += 4;
                Val::Null
            }
            _ => {
                let start = self.i;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_digit()
                        || matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    self.i += 1;
                }
                Val::Num(std::str::from_utf8(&self.b[start..self.i]).unwrap().parse().unwrap())
            }
        }
    }
}

fn parse_json(s: &str) -> Val {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
    };
    let root = p.val();
    let res = root.get("result");
    if *res != Val::Null {
        res.clone()
    } else {
        root
    }
}

fn result_slice(s: &str) -> &str {
    if let Some(idx) = s.find(r#""result":"#) {
        let rest = &s[idx + 9..];
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        for (i, ch) in rest.char_indices() {
            if in_str {
                if esc {
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '{' | '[' => depth += 1,
                '}' | ']' => {
                    depth -= 1;
                    if depth == 0 {
                        return &rest[..=i];
                    }
                }
                _ => {}
            }
        }
    }
    s
}

fn decode_png_rgb24(path: &Path) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .output()
        .unwrap();
    assert!(out.status.success(), "ffmpeg decode failed for {path:?}");
    out.stdout
}

fn encode_solid_jpeg_16x16(rgb: [u8; 3]) -> Vec<u8> {
    // Valid baseline SOF0 16x16 JFIF using DQT[0]=8 and single DC/AC tables.
    let [r, g, b] = [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64];
    let y = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 255.0).round() as i32 - 128;
    let cb = (128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b)
        .clamp(0.0, 255.0)
        .round() as i32
        - 128;
    let cr = (128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b)
        .clamp(0.0, 255.0)
        .round() as i32
        - 128;

    let mut out = vec![0xFF, 0xD8];
    // APP0 JFIF
    out.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00,
        0x01, 0x00, 0x00,
    ]);
    // DQT: id=0, qt[0]=8 (exact for uniform 8*(val-128) DC)
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    out.push(8);
    out.extend(std::iter::repeat_n(8u8, 63));
    // SOF0 16x16 3 components 4:4:4 (1x1 sampling)
    out.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x11, 8, 0, 16, 0, 16, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0,
    ]);
    // DHT DC table 0: standard luminance DC symbols 0..8
    let dc_bits: [u8; 16] = [0, 1, 5, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let dc_vals: [u8; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
    out.extend_from_slice(&[0xFF, 0xC4, 0x00, (3 + 16 + dc_vals.len()) as u8, 0x00]);
    out.extend_from_slice(&dc_bits);
    out.extend_from_slice(&dc_vals);
    // DHT AC table 0: 1 symbol 0x00 (EOB, 1-bit code 0)
    out.extend_from_slice(&[0xFF, 0xC4, 0x00, 20, 0x10, 1]);
    out.extend(std::iter::repeat_n(0u8, 15));
    out.push(0x00);
    // SOS
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x0C, 3, 1, 0x00, 2, 0x00, 3, 0x00, 0, 63, 0]);

    let dc_code = |diff: i32| -> (u32, u8) {
        let mut mag = diff.unsigned_abs();
        let mut cat = 0u8;
        while mag > 0 {
            cat += 1;
            mag >>= 1;
        }
        match cat {
            0 => (0b00, 2),
            1 => (0b010, 3),
            2 => (0b011, 3),
            3 => (0b100, 3),
            4 => (0b101, 3),
            5 => (0b110, 3),
            6 => (0b1110, 4),
            7 => (0b11110, 5),
            8 => (0b111110, 6),
            _ => unreachable!(),
        }
    };
    let dc_extra = |diff: i32| -> (u32, u8) {
        let mut mag = diff.unsigned_abs();
        let mut cat = 0u8;
        while mag > 0 {
            cat += 1;
            mag >>= 1;
        }
        if cat == 0 {
            return (0, 0);
        }
        let bits = if diff >= 0 {
            diff as u32
        } else {
            ((diff - 1) & ((1 << cat) - 1)) as u32
        };
        (bits, cat)
    };

    let mut bit_buf = 0u32;
    let mut bit_cnt = 0u8;
    let mut push_bits = |val: u32, len: u8| {
        for shift in (0..len).rev() {
            bit_buf = (bit_buf << 1) | ((val >> shift) & 1);
            bit_cnt += 1;
            if bit_cnt == 8 {
                let byte = bit_buf as u8;
                out.push(byte);
                if byte == 0xFF {
                    out.push(0x00);
                }
                bit_buf = 0;
                bit_cnt = 0;
            }
        }
    };

    let mut prev = [0i32; 3];
    let target = [y, cb, cr];
    for _mcu in 0..4 {
        for c in 0..3 {
            let diff = target[c] - prev[c];
            prev[c] = target[c];
            let (hc, hl) = dc_code(diff);
            push_bits(hc, hl);
            let (eb, el) = dc_extra(diff);
            push_bits(eb, el);
            // AC EOB (0x00) -> 1-bit code 0
            push_bits(0, 1);
        }
    }
    drop(push_bits);
    if bit_cnt > 0 {
        let pad = 8 - bit_cnt;
        let final_byte = ((bit_buf << pad) | ((1 << pad) - 1)) as u8;
        out.push(final_byte);
        if final_byte == 0xFF {
            out.push(0x00);
        }
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        out.push(T[b0 >> 2] as char);
        out.push(T[((b0 & 3) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 {
            T[((b1 & 15) << 2) | (b2 >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[b2 & 63] as char
        } else {
            '='
        });
    }
    out
}

fn build_glb(doc_json: &str, bin_raw: &[u8]) -> Vec<u8> {
    let mut json_bytes = doc_json.as_bytes().to_vec();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin_bytes = bin_raw.to_vec();
    while bin_bytes.len() % 4 != 0 {
        bin_bytes.push(0);
    }
    let total_len = 12 + 8 + json_bytes.len() + if bin_bytes.is_empty() { 0 } else { 8 + bin_bytes.len() };
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&0x46546C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    if !bin_bytes.is_empty() {
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E4942u32.to_le_bytes());
        out.extend_from_slice(&bin_bytes);
    }
    out
}

fn push_pad4(buf: &mut Vec<u8>) -> usize {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
    buf.len()
}

fn push_f32_slice(buf: &mut Vec<u8>, vals: &[f32]) -> (usize, usize) {
    let off = push_pad4(buf);
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (off, vals.len() * 4)
}

fn push_u16_slice(buf: &mut Vec<u8>, vals: &[u16]) -> (usize, usize) {
    let off = push_pad4(buf);
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (off, vals.len() * 2)
}

fn push_u8_slice(buf: &mut Vec<u8>, vals: &[u8]) -> (usize, usize) {
    let off = push_pad4(buf);
    buf.extend_from_slice(vals);
    (off, vals.len())
}

fn append_box_mesh(
    buf: &mut Vec<u8>,
    half: [f32; 3],
    center: [f32; 3],
) -> ((usize, usize), (usize, usize), (usize, usize), (usize, usize), [f32; 3], [f32; 3]) {
    let [hx, hy, hz] = half;
    let [cx, cy, cz] = center;
    #[rustfmt::skip]
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0., 0., 1.], [[-hx,-hy,hz], [hx,-hy,hz], [hx,hy,hz], [-hx,hy,hz]]),
        ([0., 0., -1.], [[hx,-hy,-hz], [-hx,-hy,-hz], [-hx,hy,-hz], [hx,hy,-hz]]),
        ([1., 0., 0.], [[hx,-hy,hz], [hx,-hy,-hz], [hx,hy,-hz], [hx,hy,hz]]),
        ([-1., 0., 0.], [[-hx,-hy,-hz], [-hx,-hy,hz], [-hx,hy,hz], [-hx,hy,-hz]]),
        ([0., 1., 0.], [[-hx,hy,hz], [hx,hy,hz], [hx,hy,-hz], [-hx,hy,-hz]]),
        ([0., -1., 0.], [[-hx,-hy,-hz], [hx,-hy,-hz], [hx,-hy,hz], [-hx,-hy,hz]]),
    ];
    let mut pos = Vec::new();
    let mut nrm = Vec::new();
    let mut uv = Vec::new();
    let mut idx = Vec::new();
    for (fi, (n, corners)) in faces.iter().enumerate() {
        let base = (fi * 4) as u16;
        let uvs = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
        for (vi, p) in corners.iter().enumerate() {
            pos.extend_from_slice(&[p[0] + cx, p[1] + cy, p[2] + cz]);
            nrm.extend_from_slice(n);
            uv.extend_from_slice(&uvs[vi]);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let p_bv = push_f32_slice(buf, &pos);
    let n_bv = push_f32_slice(buf, &nrm);
    let u_bv = push_f32_slice(buf, &uv);
    let i_bv = push_u16_slice(buf, &idx);
    (
        p_bv,
        n_bv,
        u_bv,
        i_bv,
        [cx - hx, cy - hy, cz - hz],
        [cx + hx, cy + hy, cz + hz],
    )
}

fn mat4_translation(t: [f32; 3]) -> [f32; 16] {
    [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., t[0], t[1], t[2], 1.,
    ]
}

#[derive(Clone, Copy)]
enum TextureSourceMode {
    GlbBufferView,
    DataUri,
    ExternalFile,
}

fn write_textured_box_asset(dir: &Path, name: &str, mode: TextureSourceMode, rgb: [u8; 3]) -> PathBuf {
    let jpg = encode_solid_jpeg_16x16(rgb);
    let mut bin = Vec::new();
    let (p_bv, n_bv, u_bv, i_bv, p_min, p_max) = append_box_mesh(&mut bin, [0.5, 0.5, 0.5], [0.0, 0.5, 0.0]);
    let img_bv = push_u8_slice(&mut bin, &jpg);

    let jpg_rel = format!("{name}_albedo.jpg");
    if matches!(mode, TextureSourceMode::ExternalFile) {
        fs::write(dir.join(&jpg_rel), &jpg).unwrap();
    }

    let (bin_uri_json, bin_chunk) = match mode {
        TextureSourceMode::GlbBufferView => (String::new(), bin.clone()),
        TextureSourceMode::DataUri | TextureSourceMode::ExternalFile => {
            let bin_name = format!("{name}.bin");
            fs::write(dir.join(&bin_name), &bin).unwrap();
            (format!(r#","uri":"{bin_name}""#), Vec::new())
        }
    };
    let image_json = match mode {
        TextureSourceMode::GlbBufferView => {
            format!(r#"{{"bufferView":4,"mimeType":"image/jpeg"}}"#)
        }
        TextureSourceMode::DataUri => {
            let b64 = base64_encode(&jpg);
            format!(r#"{{"uri":"data:image/jpeg;base64,{b64}"}}"#)
        }
        TextureSourceMode::ExternalFile => format!(r#"{{"uri":"{jpg_rel}"}}"#),
    };
    let bv_extra = if matches!(mode, TextureSourceMode::GlbBufferView) {
        format!(r#",{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#, img_bv.0, img_bv.1)
    } else {
        String::new()
    };

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0]}}],
  "nodes":[{{"name":"Panel","mesh":0}}],
  "buffers":[{{"byteLength":{}{bin_uri_json}}}],
  "bufferViews":[
    {{"buffer":0,"byteOffset":{},"byteLength":{}}},
    {{"buffer":0,"byteOffset":{},"byteLength":{}}},
    {{"buffer":0,"byteOffset":{},"byteLength":{}}},
    {{"buffer":0,"byteOffset":{},"byteLength":{}}}{bv_extra}
  ],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":24,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5126,"count":24,"type":"VEC2"}},
    {{"bufferView":3,"componentType":5123,"count":36,"type":"SCALAR"}}
  ],
  "images":[{image_json}],
  "textures":[{{"source":0}}],
  "materials":[{{
    "name":"OrangeAlbedo",
    "pbrMetallicRoughness":{{"baseColorFactor":[1,1,1,1],"baseColorTexture":{{"index":0}},"metallicFactor":0.0,"roughnessFactor":0.6}}
  }}],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}]
}}"#,
        bin.len(),
        p_bv.0,
        p_bv.1,
        n_bv.0,
        n_bv.1,
        u_bv.0,
        u_bv.1,
        i_bv.0,
        i_bv.1,
        p_min[0],
        p_min[1],
        p_min[2],
        p_max[0],
        p_max[1],
        p_max[2],
    );

    if matches!(mode, TextureSourceMode::GlbBufferView) {
        let p = dir.join(format!("{name}.glb"));
        fs::write(&p, build_glb(&doc, &bin_chunk)).unwrap();
        p
    } else {
        let p = dir.join(format!("{name}.gltf"));
        fs::write(&p, doc).unwrap();
        p
    }
}

fn esc_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "\\\\")
}

#[test]
fn gltf_jpeg_textures_and_override_material_cpu_and_gpu() {
    let tmp = TempDir::new("gltf_jpeg");
    let orange = [235, 95, 25];
    let glb = write_textured_box_asset(tmp.path(), "emb", TextureSourceMode::GlbBufferView, orange);
    let data_gltf = write_textured_box_asset(tmp.path(), "b64", TextureSourceMode::DataUri, orange);
    let ext_gltf = write_textured_box_asset(tmp.path(), "ext", TextureSourceMode::ExternalFile, orange);

    let avg_fg_orange = |png: &Path| -> (usize, f64, f64, f64) {
        let raw = decode_png_rgb24(png);
        let (mut n, mut sr, mut sg, mut sb) = (0usize, 0.0, 0.0, 0.0);
        for px in raw.chunks_exact(3) {
            if px[0] > 70 || px[1] > 70 || px[2] > 70 {
                let chroma = (px[0] as i32 - px[2] as i32).abs();
                if chroma > 40 {
                    n += 1;
                    sr += px[0] as f64;
                    sg += px[1] as f64;
                    sb += px[2] as f64;
                }
            }
        }
        let d = n.max(1) as f64;
        (n, sr / d, sg / d, sb / d)
    };

    // 1) Explicit CPU shot on GLB with embedded JPEG bufferView
    let cpu_png = tmp.path().join("emb_cpu.png");
    let out_cpu = run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","camera":{{"pos":[0,0.6,2.4],"target":[0,0.5,0],"fov_deg":40}},"floor":false,"frame":0,"width":96,"height":96,"output":"{}"}}"#,
        esc_path(&glb),
        esc_path(&cpu_png)
    ));
    assert!(out_cpu.contains(r#""renderer":"cpu""#));
    let (n, r, g, b) = avg_fg_orange(&cpu_png);
    assert!(n > 200, "expected textured orange foreground pixels on CPU, got {n}");
    assert!(r > 130.0 && r > g + 35.0 && g > b + 20.0, "expected orange JPEG color, got rgb=({r:.1},{g:.1},{b:.1})");

    // 2) Auto/GPU parity shot on GLB with embedded JPEG
    let gpu_png = tmp.path().join("emb_auto.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"auto","camera":{{"pos":[0,0.6,2.4],"target":[0,0.5,0],"fov_deg":40}},"floor":false,"frame":0,"width":96,"height":96,"output":"{}"}}"#,
        esc_path(&glb),
        esc_path(&gpu_png)
    ));
    let (gn, gr, gg, gb) = avg_fg_orange(&gpu_png);
    assert!(gn > 200, "expected textured orange foreground pixels on auto/GPU, got {gn}");
    assert!(gr > 130.0 && gr > gg + 35.0 && gg > gb + 20.0, "expected orange JPEG on auto/GPU, got rgb=({gr:.1},{gg:.1},{gb:.1})");

    // 3) look_preset="modeling_catchlight" MUST preserve original texture unless override_material=true
    // Note: modeling_catchlight key/fill/rim point from -Z toward +Z, so shoot from -Z lit side to check diffuse albedo cleanly.
    let keep_png = tmp.path().join("keep_tex.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","look_preset":"modeling_catchlight","camera":{{"pos":[0.5,0.7,-2.4],"target":[0,0.5,0],"fov_deg":40}},"floor":false,"frame":0,"width":96,"height":96,"output":"{}"}}"#,
        esc_path(&glb),
        esc_path(&keep_png)
    ));
    let (kn, kr, _, kb) = avg_fg_orange(&keep_png);
    assert!(kn > 150 && kr > kb + 40.0, "modeling_catchlight flattened original texture without override_material: kn={kn}, rgb=({kr:.1},..,{kb:.1})");

    let ovr_png = tmp.path().join("override_clay.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","look_preset":"modeling_catchlight","override_material":true,"camera":{{"pos":[0.5,0.7,-2.4],"target":[0,0.5,0],"fov_deg":40}},"floor":false,"frame":0,"width":96,"height":96,"output":"{}"}}"#,
        esc_path(&glb),
        esc_path(&ovr_png)
    ));
    let (on, _, _, _) = avg_fg_orange(&ovr_png);
    assert!(on < 40, "expected override_material:true to replace texture with clay look, got chroma pixels={on}");

    // 4) data:image/jpeg;base64 URI and external .jpg file
    for (label, path) in [("b64", &data_gltf), ("ext", &ext_gltf)] {
        let png = tmp.path().join(format!("{label}.png"));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","camera":{{"pos":[0,0.6,2.4],"target":[0,0.5,0],"fov_deg":40}},"floor":false,"frame":0,"width":80,"height":80,"output":"{}"}}"#,
            esc_path(path),
            esc_path(&png)
        ));
        let (pn, pr, pg, pb) = avg_fg_orange(&png);
        assert!(pn > 150 && pr > pg + 30.0 && pg > pb + 15.0, "{label} JPEG did not render textured color: n={pn}, rgb=({pr:.1},{pg:.1},{pb:.1})");
    }
}

fn build_mixamo_test_glb(path: &Path) {
    // Nodes:
    // 0: Armature (root) [0,0,0]
    // 1: mixamorig:Hips (local y=0.95)
    // 2: mixamorig:Spine (local y=0.20) -> world y=1.15
    // 3: mixamorig:Spine2 (local y=0.25) -> world y=1.40
    // 4: mixamorig:Head (local y=0.25) -> world y=1.65
    // 5: mixamorig:LeftUpLeg (local [-0.12, -0.05, 0]) -> world [-0.12, 0.90, 0]
    // 6: mixamorig:LeftLeg (local [0, -0.42, 0]) -> world [-0.12, 0.48, 0]
    // 7: mixamorig:LeftFoot (local [0, -0.45, 0]) -> world [-0.12, 0.03, 0]
    // 8: mixamorig:RightUpLeg (local [0.12, -0.05, 0])
    // 9: mixamorig:RightLeg (local [0, -0.42, 0])
    // 10: mixamorig:RightFoot (local [0, -0.45, 0])
    // 11: BodyMesh (skinned box roughly standing y=0..1.75)
    let mut bin = Vec::new();
    let (p_bv, n_bv, u_bv, i_bv, p_min, p_max) =
        append_box_mesh(&mut bin, [0.18, 0.45, 0.14], [0.0, 1.25, 0.0]);
    // 24 verts weighted cleanly to joints 1..=10 (skin joints index 0=Hips .. 9=RightFoot)
    let mut jnts = Vec::with_capacity(24 * 4);
    let mut wgts = Vec::with_capacity(24 * 4);
    for _ in 0..24 {
        jnts.extend_from_slice(&[0u16, 0, 0, 0]);
        wgts.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let j_bv = push_u16_slice(&mut bin, &jnts);
    let w_bv = push_f32_slice(&mut bin, &wgts);

    let rest_world = [
        [0.0f32, 0.95, 0.0],
        [0.0, 1.15, 0.0],
        [0.0, 1.40, 0.0],
        [0.0, 1.65, 0.0],
        [-0.12, 0.90, 0.0],
        [-0.12, 0.48, 0.0],
        [-0.12, 0.03, 0.0],
        [0.12, 0.90, 0.0],
        [0.12, 0.48, 0.0],
        [0.12, 0.03, 0.0],
    ];
    let mut ibms = Vec::with_capacity(10 * 16);
    for p in rest_world {
        ibms.extend_from_slice(&mat4_translation([-p[0], -p[1], -p[2]]));
    }
    let ibm_bv = push_f32_slice(&mut bin, &ibms);

    // Clip 0 ("crouch_walk"): 31 frames @ 20fps (1.5s) with C1-smooth upright crouch (f=0..=10), takeoff (f=10..=14),
    // root X/Z translation in air (f=14..=26), and landing (f=26..=30).
    let times: Vec<f32> = (0..=30).map(|f| f as f32 / 20.0).collect();
    let t_bv = push_f32_slice(&mut bin, &times);

    let smoothstep = |u: f32| -> f32 {
        let x = u.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let mut walk_hips_t = Vec::with_capacity(31 * 3);
    let mut walk_hips_r = Vec::with_capacity(31 * 4);
    for f in 0..=30 {
        let (x, y, z) = if f <= 10 {
            let s = (std::f32::consts::PI * (f as f32 / 10.0)).sin();
            (0.0, 0.95 - 0.22 * s * s, 0.0)
        } else if f <= 14 {
            let s = smoothstep((f - 10) as f32 / 4.0);
            (0.0, 0.95 + 0.08 * s, 0.0)
        } else if f <= 26 {
            let s = smoothstep((f - 14) as f32 / 12.0);
            (0.75 * s, 1.03, 0.55 * s)
        } else {
            let s = smoothstep((f - 26) as f32 / 4.0);
            (0.75, 1.03 - 0.08 * s, 0.55)
        };
        walk_hips_t.extend_from_slice(&[x, y, z]);
        walk_hips_r.extend_from_slice(&[0.0, 0.0, 0.0, 1.0]);
    }
    let wt_bv = push_f32_slice(&mut bin, &walk_hips_t);
    let wr_bv = push_f32_slice(&mut bin, &walk_hips_r);

    // Clip 1 ("real_fall"): 31 frames: Hips drops from 0.95 down to 0.20 AND Hips tilts 85 deg forward
    let mut fall_hips_t = Vec::with_capacity(31 * 3);
    let mut fall_hips_r = Vec::with_capacity(31 * 4);
    for f in 0..=30 {
        let u = f as f32 / 30.0;
        fall_hips_t.extend_from_slice(&[0.0, 0.95 - 0.75 * u * u, 0.0]);
        let half_rad = (42.5 * u * u).to_radians(); // 85 deg total rotation
        fall_hips_r.extend_from_slice(&[half_rad.sin(), 0.0, 0.0, half_rad.cos()]);
    }
    let ft_bv = push_f32_slice(&mut bin, &fall_hips_t);
    let fr_bv = push_f32_slice(&mut bin, &fall_hips_r);

    // Clip 2 ("plank_fall"): whole body topples 78 deg forward about the planted feet
    // (Armature rotates about pivot P=(0,0.03,0): t = P - R*P), so feet neither slide nor sink.
    let mut plank_t = Vec::with_capacity(31 * 3);
    let mut plank_r = Vec::with_capacity(31 * 4);
    for f in 0..=30 {
        let u = f as f32 / 30.0;
        let th = (78.0 * u * u).to_radians();
        plank_t.extend_from_slice(&[0.0, 0.03 - 0.03 * th.cos(), -0.03 * th.sin()]);
        plank_r.extend_from_slice(&[(th * 0.5).sin(), 0.0, 0.0, (th * 0.5).cos()]);
    }
    let pt_bv = push_f32_slice(&mut bin, &plank_t);
    let pr_bv = push_f32_slice(&mut bin, &plank_r);

    let bvs = [p_bv, n_bv, u_bv, i_bv, j_bv, w_bv, ibm_bv, t_bv, wt_bv, wr_bv, ft_bv, fr_bv, pt_bv, pr_bv];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(off, len)| format!(r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len}}}"#))
        .collect();

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,11]}}],
  "nodes":[
    {{"name":"Armature","children":[1]}},
    {{"name":"mixamorig:Hips","translation":[0,0.95,0],"children":[2,5,8]}},
    {{"name":"mixamorig:Spine","translation":[0,0.20,0],"children":[3]}},
    {{"name":"mixamorig:Spine2","translation":[0,0.25,0],"children":[4]}},
    {{"name":"mixamorig:Head","translation":[0,0.25,0]}},
    {{"name":"mixamorig:LeftUpLeg","translation":[-0.12,-0.05,0],"children":[6]}},
    {{"name":"mixamorig:LeftLeg","translation":[0,-0.42,0],"children":[7]}},
    {{"name":"mixamorig:LeftFoot","translation":[0,-0.45,0]}},
    {{"name":"mixamorig:RightUpLeg","translation":[0.12,-0.05,0],"children":[9]}},
    {{"name":"mixamorig:RightLeg","translation":[0,-0.42,0],"children":[10]}},
    {{"name":"mixamorig:RightFoot","translation":[0,-0.45,0]}},
    {{"name":"CharacterBody","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[1,2,3,4,5,6,7,8,9,10],"inverseBindMatrices":6}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":24,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5126,"count":24,"type":"VEC2"}},
    {{"bufferView":3,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":4,"componentType":5123,"count":24,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":24,"type":"VEC4"}},
    {{"bufferView":6,"componentType":5126,"count":10,"type":"MAT4"}},
    {{"bufferView":7,"componentType":5126,"count":31,"type":"SCALAR","min":[0],"max":[1.5]}},
    {{"bufferView":8,"componentType":5126,"count":31,"type":"VEC3"}},
    {{"bufferView":9,"componentType":5126,"count":31,"type":"VEC4"}},
    {{"bufferView":10,"componentType":5126,"count":31,"type":"VEC3"}},
    {{"bufferView":11,"componentType":5126,"count":31,"type":"VEC4"}},
    {{"bufferView":12,"componentType":5126,"count":31,"type":"VEC3"}},
    {{"bufferView":13,"componentType":5126,"count":31,"type":"VEC4"}}
  ],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2,"JOINTS_0":4,"WEIGHTS_0":5}},"indices":3}}]}}],
  "animations":[
    {{
      "name":"crouch_walk",
      "samplers":[{{"input":7,"output":8}},{{"input":7,"output":9}}],
      "channels":[
        {{"sampler":0,"target":{{"node":1,"path":"translation"}}}},
        {{"sampler":1,"target":{{"node":1,"path":"rotation"}}}}
      ]
    }},
    {{
      "name":"real_fall",
      "samplers":[{{"input":7,"output":10}},{{"input":7,"output":11}}],
      "channels":[
        {{"sampler":0,"target":{{"node":1,"path":"translation"}}}},
        {{"sampler":1,"target":{{"node":1,"path":"rotation"}}}}
      ]
    }},
    {{
      "name":"plank_fall",
      "samplers":[{{"input":7,"output":12}},{{"input":7,"output":13}}],
      "channels":[
        {{"sampler":0,"target":{{"node":0,"path":"translation"}}}},
        {{"sampler":1,"target":{{"node":0,"path":"rotation"}}}}
      ]
    }}
  ]
}}"#,
        bin.len(),
        bv_json.join(","),
        p_min[0],
        p_min[1],
        p_min[2],
        p_max[0],
        p_max[1],
        p_max[2],
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

#[test]
fn mixamo_root_motion_crouch_zero_false_alarms_and_real_fall() {
    let tmp = TempDir::new("mixamo_qa");
    let glb = tmp.path().join("mixamo.glb");
    build_mixamo_test_glb(&glb);

    let adv_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"crouch_walk","fps":20,"config":{{"floor_y":0.0}}}}"#,
        esc_path(&glb)
    ));
    let adv = parse_json(&adv_str);
    assert!(
        (adv.get("score_measured_100").as_f64() - 100.0).abs() < 1e-6,
        "expected 100% measured pass on Mixamo crouch+walk: {adv_str}"
    );
    let bl = adv.get("metrics").get("bone_length_change_pct").get("value").as_f64();
    assert!(bl < 0.05, "root motion triggered bone stretch false alarm: {bl}");
    let fall_count = adv.get("dynamics").get("com_support").get("fall_count").as_u64();
    assert_eq!(fall_count, 0, "upright crouch + walk triggered fall false alarm: {adv_str}");

    let gate_pass_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"crouch_walk","fps":20,"config":{{"floor_y":0.0}},"output_mode":"gate"}}"#,
        esc_path(&glb)
    ));
    let gate_pass = parse_json(&gate_pass_str);
    let gate_pass_slice = result_slice(&gate_pass_str);
    assert_eq!(gate_pass.get("status").as_str(), "PASS");
    assert_eq!(*gate_pass.get("failures"), Val::Null);
    assert!(gate_pass_slice.len() <= 200, "PASS gate output too large: {gate_pass_slice}");

    let fall_gate_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"real_fall","fps":30,"output_mode":"gate"}}"#,
        esc_path(&glb)
    ));
    let fall_gate = parse_json(&fall_gate_str);
    let fall_gate_slice = result_slice(&fall_gate_str);
    assert_eq!(fall_gate.get("status").as_str(), "FAIL", "real_fall gate: {fall_gate_str}");
    assert!(fall_gate_slice.len() <= 1800, "fall gate output exceeded 1800 bytes: {}", fall_gate_slice.len());
    let has_fall = fall_gate
        .get("failures")
        .as_arr()
        .iter()
        .any(|f| f.get("metric").as_str() == "fall" && f.get("focus_pos").as_arr().len() == 3);
    assert!(has_fall, "real_fall did not emit fall failure with focus_pos: {fall_gate_str}");
}

#[test]
fn first_person_camera_cull_self_head_and_third_person_gizmo_cpu_and_gpu() {
    let tmp = TempDir::new("fp_cam");
    let glb = tmp.path().join("fp_scene.glb");
    // Character nodes: 0 Hips, 1 Head (world y=1.6, z=0), 2 HeadHelmet (blue box right at Head/in front of eye), 3 TargetCube (red box at z=+2.0)
    let mut bin = Vec::new();
    let (h_p, h_n, h_u, h_i, h_min, h_max) =
        append_box_mesh(&mut bin, [0.25, 0.25, 0.25], [0.0, 0.0, 0.0]);
    let mut h_j = Vec::with_capacity(24 * 4);
    let mut h_w = Vec::with_capacity(24 * 4);
    for _ in 0..24 {
        h_j.extend_from_slice(&[0u16, 0, 0, 0]);
        h_w.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let hj_bv = push_u16_slice(&mut bin, &h_j);
    let hw_bv = push_f32_slice(&mut bin, &h_w);
    let h_ibm = push_f32_slice(&mut bin, &mat4_translation([0.0, -1.6, 0.0]));

    let (t_p, t_n, t_u, t_i, t_min, t_max) =
        append_box_mesh(&mut bin, [0.55, 0.55, 0.35], [0.0, 1.6, 2.0]);
    let bvs = [h_p, h_n, h_u, h_i, hj_bv, hw_bv, h_ibm, t_p, t_n, t_u, t_i];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(off, len)| format!(r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len}}}"#))
        .collect();

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,2,3]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,0.95,0],"children":[1]}},
    {{"name":"mixamorig:Head","translation":[0,0.65,0]}},
    {{"name":"HeadHelmet","mesh":0,"skin":0}},
    {{"name":"FrontTarget","mesh":1}}
  ],
  "skins":[{{"joints":[1],"inverseBindMatrices":6}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":24,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5126,"count":24,"type":"VEC2"}},
    {{"bufferView":3,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":4,"componentType":5123,"count":24,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":24,"type":"VEC4"}},
    {{"bufferView":6,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":7,"componentType":5126,"count":24,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":8,"componentType":5126,"count":24,"type":"VEC3"}},
    {{"bufferView":9,"componentType":5126,"count":24,"type":"VEC2"}},
    {{"bufferView":10,"componentType":5123,"count":36,"type":"SCALAR"}}
  ],
  "materials":[
    {{"name":"HelmetBlue","pbrMetallicRoughness":{{"baseColorFactor":[0.05,0.2,0.95,1.0],"metallicFactor":0.0,"roughnessFactor":0.7}}}},
    {{"name":"TargetRed","pbrMetallicRoughness":{{"baseColorFactor":[0.95,0.08,0.05,1.0],"metallicFactor":0.0,"roughnessFactor":0.7}}}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2,"JOINTS_0":4,"WEIGHTS_0":5}},"indices":3,"material":0}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":7,"NORMAL":8,"TEXCOORD_0":9}},"indices":10,"material":1}}]}}
  ]
}}"#,
        bin.len(),
        bv_json.join(","),
        h_min[0],
        h_min[1],
        h_min[2],
        h_max[0],
        h_max[1],
        h_max[2],
        t_min[0],
        t_min[1],
        t_min[2],
        t_max[0],
        t_max[1],
        t_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    for (tag, renderer_flag) in [("cpu", "cpu"), ("auto", "auto")] {
        let fp_png = tmp.path().join(format!("fp_{tag}.png"));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer_flag}","camera_mode":"first_person","camera":{{"fov_deg":60,"near_clip":0.04,"cull_self_head":true,"forward_axis":[0,0,1]}},"floor":false,"frame":0,"width":96,"height":96,"output":"{}"}}"#,
            esc_path(&glb),
            esc_path(&fp_png)
        ));
        let raw = decode_png_rgb24(&fp_png);
        let (mut red_px, mut blue_px) = (0usize, 0usize);
        for px in raw.chunks_exact(3) {
            if px[0] > px[2] + 50 && px[0] > 120 {
                red_px += 1;
            }
            if px[2] > px[0] + 50 && px[2] > 120 {
                blue_px += 1;
            }
        }
        assert!(red_px > 400 && blue_px < 10, "{tag}: self-head helmet blocked FP lens or red target missing (red={red_px}, blue={blue_px})");

        // 3rd person view without vs with show_fp_camera gizmo
        let tp_off = tmp.path().join(format!("tp_off_{tag}.png"));
        let tp_on = tmp.path().join(format!("tp_on_{tag}.png"));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer_flag}","camera":{{"pos":[3.0,1.8,0.8],"target":[0,1.4,0.8],"fov_deg":45}},"floor":false,"frame":0,"width":160,"height":120,"output":"{}"}}"#,
            esc_path(&glb),
            esc_path(&tp_off)
        ));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer_flag}","show_fp_camera":true,"camera":{{"pos":[3.0,1.8,0.8],"target":[0,1.4,0.8],"fov_deg":45}},"floor":false,"frame":0,"width":160,"height":120,"output":"{}"}}"#,
            esc_path(&glb),
            esc_path(&tp_on)
        ));
        let a = decode_png_rgb24(&tp_off);
        let b = decode_png_rgb24(&tp_on);
        let diff_px = a
            .chunks_exact(3)
            .zip(b.chunks_exact(3))
            .filter(|(p, q)| {
                (p[0] as i32 - q[0] as i32).abs()
                    + (p[1] as i32 - q[1] as i32).abs()
                    + (p[2] as i32 - q[2] as i32).abs()
                    > 45
            })
            .count();
        assert!(diff_px > 60, "{tag}: show_fp_camera gizmo drew too few pixels ({diff_px})");
    }
}

#[test]
fn standalone_inspect_cold_start_under_one_second() {
    let tmp = TempDir::new("fast_inspect");
    let glb = tmp.path().join("heavy_anim.glb");
    // Build > 6,000 verts + embedded JPEG + Mixamo nodes + 90-frame animation clip
    let mut bin = Vec::new();
    let cols = 78usize;
    let rows = 80usize; // 78*80 = 6,240 verts
    let mut pos = Vec::with_capacity(cols * rows * 3);
    let mut nrm = Vec::with_capacity(cols * rows * 3);
    for r in 0..rows {
        for c in 0..cols {
            pos.extend_from_slice(&[(c as f32 - 39.0) * 0.01, (r as f32) * 0.02, 0.0]);
            nrm.extend_from_slice(&[0.0, 0.0, 1.0]);
        }
    }
    let mut idx = Vec::new();
    for r in 0..rows - 1 {
        for c in 0..cols - 1 {
            let a = (r * cols + c) as u16;
            let b = a + 1;
            let d = a + cols as u16;
            let e = d + 1;
            idx.extend_from_slice(&[a, b, e, a, e, d]);
        }
    }
    let p_bv = push_f32_slice(&mut bin, &pos);
    let n_bv = push_f32_slice(&mut bin, &nrm);
    let i_bv = push_u16_slice(&mut bin, &idx);
    let jpg = encode_solid_jpeg_16x16([80, 180, 220]);
    let img_bv = push_u8_slice(&mut bin, &jpg);
    let times: Vec<f32> = (0..90).map(|f| f as f32 / 30.0).collect();
    let trans: Vec<f32> = (0..90).flat_map(|f| [f as f32 * 0.02, 0.95, 0.0]).collect();
    let t_bv = push_f32_slice(&mut bin, &times);
    let tr_bv = push_f32_slice(&mut bin, &trans);
    let bvs = [p_bv, n_bv, i_bv, img_bv, t_bv, tr_bv];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(off, len)| format!(r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,3]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,0.95,0],"children":[1]}},
    {{"name":"mixamorig:Spine","translation":[0,0.25,0],"children":[2]}},
    {{"name":"mixamorig:Head","translation":[0,0.4,0]}},
    {{"name":"HeavyBody","mesh":0}}
  ],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","min":[-0.39,0,0],"max":[0.38,1.58,0]}},
    {{"bufferView":1,"componentType":5126,"count":{},"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":{},"type":"SCALAR"}},
    {{"bufferView":4,"componentType":5126,"count":90,"type":"SCALAR","min":[0],"max":[2.966667]}},
    {{"bufferView":5,"componentType":5126,"count":90,"type":"VEC3"}}
  ],
  "images":[{{"bufferView":3,"mimeType":"image/jpeg"}}],
  "textures":[{{"source":0}}],
  "materials":[{{"name":"HeavyMat","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2,"material":0}}]}}],
  "animations":[{{"name":"Walk90","samplers":[{{"input":3,"output":4}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        cols * rows,
        cols * rows,
        idx.len(),
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let job = format!(r#"{{"op":"inspect","model":"{}"}}"#, esc_path(&glb));
    let t0 = Instant::now();
    let out_str = run_json(&job);
    let elapsed = t0.elapsed();
    assert!(
        elapsed.as_secs_f64() < 1.0,
        "standalone inspect cold-start took {:.3}s (> 1.0s)",
        elapsed.as_secs_f64()
    );
    let v = parse_json(&out_str);
    assert_eq!(v.get("auto_rig").get("standard").as_str(), "mixamo");
    assert_eq!(v.get("clips").as_arr()[0].get("name").as_str(), "Walk90");
    assert_eq!(v.get("textures").as_arr()[0].get("width").as_u64(), 16);
    assert_eq!(v.get("textures").as_arr()[0].get("height").as_u64(), 16);

    // Explicit deep:true still runs full mesh_health
    let deep_str = run_json(&format!(
        r#"{{"op":"inspect","model":"{}","deep":true}}"#,
        esc_path(&glb)
    ));
    let deep = parse_json(&deep_str);
    assert_ne!(*deep.get("mesh_health"), Val::Null);
}

#[test]
fn gate_output_mode_budget_and_tool_describe_schema() {
    let tmp = TempDir::new("gate_schema");
    let glb = tmp.path().join("stretch.glb");
    // Build Mixamo model whose spine stretches across frames 10..=15 & 20 so consecutive frames merge cleanly
    let mut bin = Vec::new();
    let (p_bv, n_bv, u_bv, i_bv, p_min, p_max) =
        append_box_mesh(&mut bin, [0.2, 0.8, 0.15], [0.0, 0.8, 0.0]);
    let mut jnts = Vec::with_capacity(24 * 4);
    let mut wgts = Vec::with_capacity(24 * 4);
    for _ in 0..24 {
        jnts.extend_from_slice(&[0u16, 0, 0, 0]);
        wgts.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let j_bv = push_u16_slice(&mut bin, &jnts);
    let w_bv = push_f32_slice(&mut bin, &wgts);
    let mut ibms = Vec::with_capacity(32);
    ibms.extend_from_slice(&mat4_translation([0.0, -0.95, 0.0]));
    ibms.extend_from_slice(&mat4_translation([0.0, -1.20, 0.0]));
    let ibm_bv = push_f32_slice(&mut bin, &ibms);
    let times: Vec<f32> = (0..=25).map(|f| f as f32 / 30.0).collect();
    let mut spine_t = Vec::with_capacity(26 * 3);
    for f in 0..=25 {
        let stretch = if (10..=15).contains(&f) || f == 20 { 0.32 } else { 0.0 };
        spine_t.extend_from_slice(&[0.0, 0.25 + stretch, 0.0]);
    }
    let t_bv = push_f32_slice(&mut bin, &times);
    let st_bv = push_f32_slice(&mut bin, &spine_t);
    let bvs = [p_bv, n_bv, u_bv, i_bv, j_bv, w_bv, ibm_bv, t_bv, st_bv];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(off, len)| format!(r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,2]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,0.95,0],"children":[1]}},
    {{"name":"mixamorig:Spine","translation":[0,0.25,0]}},
    {{"name":"Body","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[0,1],"inverseBindMatrices":6}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":24,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5126,"count":24,"type":"VEC2"}},
    {{"bufferView":3,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":4,"componentType":5123,"count":24,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":24,"type":"VEC4"}},
    {{"bufferView":6,"componentType":5126,"count":2,"type":"MAT4"}},
    {{"bufferView":7,"componentType":5126,"count":26,"type":"SCALAR","min":[0],"max":[0.833334]}},
    {{"bufferView":8,"componentType":5126,"count":26,"type":"VEC3"}}
  ],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2,"JOINTS_0":4,"WEIGHTS_0":5}},"indices":3}}]}}],
  "animations":[{{"name":"stretch","samplers":[{{"input":7,"output":8}}],"channels":[{{"sampler":0,"target":{{"node":1,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        p_min[0],
        p_min[1],
        p_min[2],
        p_max[0],
        p_max[1],
        p_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let gate_out = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"stretch","fps":30,"output_mode":"gate","max_issues":4}}"#,
        esc_path(&glb)
    ));
    let gate_slice = result_slice(&gate_out);
    assert!(
        gate_slice.len() <= 1800,
        "score gate output exceeded 1800 bytes ({}): {gate_slice}",
        gate_slice.len()
    );
    let g = parse_json(&gate_out);
    assert_eq!(g.get("status").as_str(), "FAIL");
    let failures = g.get("failures").as_arr();
    assert!(!failures.is_empty());
    let stretch_issue = failures
        .iter()
        .find(|f| f.get("metric").as_str() == "bone_length_change_pct")
        .expect("expected bone_length_change_pct issue");
    assert_eq!(stretch_issue.get("pair").as_str(), "mixamorig:Hips->mixamorig:Spine");
    assert_eq!(stretch_issue.get("frames").as_str(), "10-15,20");
    assert_eq!(stretch_issue.get("focus_pos").as_arr().len(), 3);

    // Clean watertight sphere for PASS mesh-qa & batch only_if_pass check
    let clean_glb = tmp.path().join("clean_sphere.glb");
    run_json(&format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":"s = sphere(0.45) | move(0, 0.45, 0)"}}"#,
        esc_path(&clean_glb)
    ));

    // mesh-qa in gate mode
    let mqa_out = run_json(&format!(
        r#"{{"op":"mesh-qa","model":"{}","output_mode":"gate"}}"#,
        esc_path(&clean_glb)
    ));
    assert!(result_slice(&mqa_out).len() <= 1800);
    let mqa = parse_json(&mqa_out);
    assert_eq!(mqa.get("status").as_str(), "PASS", "mqa_out: {mqa_out}");

    // framing-qa in gate mode
    let fqa_out = run_json(&format!(
        r#"{{"op":"framing-qa","model":"{}","clip":"stretch","fps":30,"start_frame":0,"end_frame":10,"output_mode":"gate"}}"#,
        esc_path(&glb)
    ));
    assert!(result_slice(&fqa_out).len() <= 1800);

    // batch only_if_pass compatibility with output_mode: "gate" ("PASS" vs "FAIL")
    let root_dir = tmp.path().join("batch_root");
    let out_batch = Command::new(self::bin())
        .args(["batch", "--standalone", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            let batch_job = format!(
                r#"{{"op":"batch","root_dir":"{}","output_mode":"gate","actions":[{{"name":"char","version":"v1","steps":[{{"id":"qa","op":"mesh-qa","model":"{}"}},{{"id":"render","op":"shot","model":"{}","only_if_pass":"@qa","frame":0,"width":64,"height":64}}]}}]}}"#,
                esc_path(&root_dir),
                esc_path(&clean_glb),
                esc_path(&clean_glb)
            );
            c.stdin.take().unwrap().write_all(batch_job.as_bytes()).unwrap();
            c.wait_with_output()
        })
        .unwrap();
    let b_stdout = String::from_utf8_lossy(&out_batch.stdout).into_owned();
    assert!(out_batch.status.success(), "batch failed: {b_stdout}\n{}", String::from_utf8_lossy(&out_batch.stderr));
    assert!(b_stdout.contains(r#""status":"executed""#), "only_if_pass did not accept PASS from gate mode: {b_stdout}");

    // tool describe --json schema coverage
    let desc_out = Command::new(self::bin())
        .args(["tool", "describe", "--json"])
        .output()
        .unwrap();
    assert!(desc_out.status.success());
    let desc_s = String::from_utf8_lossy(&desc_out.stdout);
    for kw in [
        "\"deep\"",
        "\"override_material\"",
        "\"camera_mode\"",
        "\"show_fp_camera\"",
        "\"cull_self_head\"",
        "\"hide_meshes\"",
        "\"output_mode\"",
        "\"max_issues\"",
        "\"first_person\"",
        "\"allow_fall\"",
        "\"allow_bone_stretch\"",
        "\"humanoid_rig\"",
    ] {
        assert!(desc_s.contains(kw), "tool describe --json missing schema option {kw}");
    }

    // Gate issues carry a short `code` next to the legacy `metric`.
    assert_eq!(stretch_issue.get("code").as_str(), "BONE_STRETCH");

    // allow_bone_stretch: listing either end of the segment exempts it; "*" exempts all.
    let stretch_gate = |extra: &str| {
        let out = run_json(&format!(
            r#"{{"op":"score","model":"{}","clip":"stretch","fps":30,"output_mode":"gate"{extra}}}"#,
            esc_path(&glb)
        ));
        (parse_json(&out), out)
    };
    let (named, named_s) = stretch_gate(r#","allow_bone_stretch":["mixamorig:Spine"]"#);
    assert!(
        !named.get("failures").as_arr_or_empty().iter().any(|f| f.get("pair").str_or_empty() == "mixamorig:Hips->mixamorig:Spine"),
        "allow_bone_stretch by name still reported Hips->Spine: {named_s}"
    );
    let (all, all_s) = stretch_gate(r#","allow_bone_stretch":["*"]"#);
    assert!(
        !all.get("failures").as_arr_or_empty().iter().any(|f| f.get("code").str_or_empty() == "BONE_STRETCH"),
        "allow_bone_stretch [\"*\"] still reported stretch: {all_s}"
    );
}

fn run_raw(job: &str) -> (bool, String) {
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(job.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn allow_fall_passes_real_fall_and_humanoid_rig_overrides_auto_map() {
    let tmp = TempDir::new("mixamo_overrides");
    let glb = tmp.path().join("mixamo.glb");
    build_mixamo_test_glb(&glb);
    let fall_job = |extra: &str| {
        format!(
            r#"{{"op":"score","model":"{}","clip":"real_fall","fps":30,"output_mode":"gate"{extra}}}"#,
            esc_path(&glb)
        )
    };

    let base_s = run_json(&fall_job(""));
    let base = parse_json(&base_s);
    assert_eq!(base.get("status").as_str(), "FAIL", "{base_s}");
    let fall = base
        .get("failures")
        .as_arr()
        .iter()
        .find(|f| f.get("code").str_or_empty() == "FALL")
        .cloned()
        .unwrap_or_else(|| panic!("real_fall gate missing FALL code: {base_s}"));
    assert_eq!(fall.get("metric").as_str(), "fall");
    assert_eq!(fall.get("target").as_str(), "mixamorig:Hips");

    // Intentional fall acting on a clean topple (feet planted): FAIL with code FALL by default,
    // PASS with allow_fall (job-level or inside config). No floor_y given: the floor plane is
    // auto-calibrated from the initial foot joints although the skin mesh is torso-only.
    let plank_job = |extra: &str| {
        format!(
            r#"{{"op":"score","model":"{}","clip":"plank_fall","fps":30,"output_mode":"gate"{extra}}}"#,
            esc_path(&glb)
        )
    };
    let plank_s = run_json(&plank_job(""));
    let plank = parse_json(&plank_s);
    assert_eq!(plank.get("status").as_str(), "FAIL", "{plank_s}");
    assert!(
        plank.get("failures").as_arr_or_empty().iter().any(|f| f.get("code").str_or_empty() == "FALL"),
        "plank_fall missing FALL: {plank_s}"
    );
    for extra in [r#","allow_fall":true"#, r#","config":{"allow_fall":true}"#] {
        let s = run_json(&plank_job(extra));
        let g = parse_json(&s);
        assert_eq!(g.get("status").as_str(), "PASS", "allow_fall{extra} did not pass: {s}");
        assert_eq!(*g.get("failures"), Val::Null);
    }

    // User role map wins over the Mixamo auto-resolver (reaches the fall detector too).
    let user_s = run_json(&fall_job(r#","humanoid_rig":{"pelvis":"mixamorig:Spine"}"#));
    let user = parse_json(&user_s);
    assert!(
        user.get("failures").as_arr_or_empty().iter().any(|f| f.get("code").str_or_empty() == "FALL"
            && f.get("target").str_or_empty() == "mixamorig:Spine"),
        "humanoid_rig pelvis override not applied: {user_s}"
    );

    // Advisory mode: no suggested patch tries to "fix" the intended loss of balance.
    let adv = |extra: &str| {
        run_json(&format!(
            r#"{{"op":"score","model":"{}","clip":"plank_fall","fps":30{extra}}}"#,
            esc_path(&glb)
        ))
    };
    assert!(adv("").contains("com_support_drift"), "fixture should trigger a CoM drift patch");
    assert!(!adv(r#","allow_fall":true"#).contains("com_support_drift"));

    // The fall detector itself honours the map: crouch_walk has no fall under the auto map, but a
    // user map whose "spine" axis runs foot->foot (horizontal, near the floor) must read as fallen.
    let crouch_s = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"crouch_walk","fps":20,"config":{{"floor_y":0.0}},"output_mode":"gate","humanoid_rig":{{"pelvis":"mixamorig:LeftFoot","chest":"mixamorig:RightFoot"}}}}"#,
        esc_path(&glb)
    ));
    assert!(
        parse_json(&crouch_s).get("failures").as_arr_or_empty().iter().any(|f| f.get("code").str_or_empty() == "FALL"),
        "kinetics ignored humanoid_rig override: {crouch_s}"
    );

    // Same map from a JSON file path, and nested in config.
    let rig_file = tmp.path().join("humanoid-rig.json");
    fs::write(&rig_file, r#"{"pelvis":"mixamorig:Spine"}"#).unwrap();
    for extra in [
        format!(r#","humanoid_rig":"{}""#, esc_path(&rig_file)),
        r#","config":{"humanoid_rig":{"pelvis":"mixamorig:Spine"}}"#.to_string(),
    ] {
        let s = run_json(&fall_job(&extra));
        assert!(
            parse_json(&s).get("failures").as_arr_or_empty().iter().any(|f| f.get("code").str_or_empty() == "FALL"
                && f.get("target").str_or_empty() == "mixamorig:Spine"),
            "humanoid_rig{extra} not applied: {s}"
        );
    }

    // Boundary validation: unknown role / unknown bone are errors, not silent fallbacks.
    let (ok, out) = run_raw(&fall_job(r#","humanoid_rig":{"tail":"mixamorig:Hips"}"#));
    assert!(!ok && out.contains("unknown role"), "{out}");
    let (ok, out) = run_raw(&fall_job(r#","humanoid_rig":{"pelvis":"NoSuchBone"}"#));
    assert!(!ok && out.contains("NoSuchBone"), "{out}");
}
