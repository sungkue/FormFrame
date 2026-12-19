// MarkovJunior Graphics.cs, VoxHelper.cs and Program.cs, Maxim Gumin (2022), MIT.
// Run from the upstream model directory: render Growth 42 growth.png [pixelsize].
use mjcore::{Assets, Grid, Program, R};
use std::{collections::HashMap, env, fs, io::Write, path::Path};

fn rgb(hex: &str) -> R<[u8; 3]> {
    let [_, r, g, b] = u32::from_str_radix(hex, 16)
        .map_err(|e| e.to_string())?
        .to_be_bytes();
    Ok([r, g, b])
}
fn main() -> R<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if !(3..=4).contains(&args.len()) {
        return Err("render NAME SEED OUTPUT.png|OUTPUT.vox [PIXELSIZE]".into());
    }
    let name = &args[0];
    let seed = args[1].parse::<i32>().map_err(|_| "invalid seed")?;
    let output = Path::new(&args[2]);
    let assets = Assets::new(Path::new("."));
    let models = assets.xml("models.xml")?;
    let m = models
        .children
        .iter()
        .find(|m| m.name == "model" && m.attr("name") == Some(name))
        .ok_or("unknown catalog model")?;
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-. ".contains(c))
    {
        return Err("bad model name".into());
    }
    let size = m.get("size", 0usize)?;
    let depth = if m.get("d", 2)? == 2 { 1 } else { size };
    let dim = [
        m.get("length", size)?,
        m.get("width", size)?,
        m.get("height", depth)?,
    ];
    let steps = m.get("steps", 50000i32)?.max(0) as usize;
    let mut palette = HashMap::new();
    let base = assets.xml("resources/palette.xml")?;
    for c in base
        .children
        .iter()
        .chain(&m.children)
        .filter(|c| c.name == "color")
    {
        palette.insert(
            c.req("symbol")?
                .parse::<char>()
                .map_err(|_| "invalid palette symbol")?,
            rgb(c.req("value")?)?,
        );
    }
    let src = fs::read_to_string(format!("models/{name}.xml")).map_err(|e| e.to_string())?;
    let mut p = Program::load(src.trim_start_matches('\u{feff}'), dim, &assets)?;
    let ctx = p.run(seed, steps, false)?;
    let g = &ctx.grid;
    let colors: Vec<_> = g
        .chars
        .iter()
        .map(|c| {
            palette
                .get(c)
                .copied()
                .ok_or_else(|| format!("missing color {c}"))
        })
        .collect::<R<_>>()?;
    let data = match output.extension().and_then(|e| e.to_str()) {
        Some("vox") => vox(g, &colors)?,
        Some("png") => {
            let px = args.get(3).map_or_else(
                || m.get("pixelsize", 4usize),
                |s| s.parse().map_err(|_| "invalid pixel size".into()),
            )?;
            if !(1..=256).contains(&px) {
                return Err("pixel size must be 1..256".into());
            }
            let bg = rgb(assets
                .xml("resources/settings.xml")?
                .attr("background")
                .unwrap_or("222222"))?;
            let [w, h, d] = g.dim;
            let (width, height) = if d == 1 {
                (w * px, h * px)
            } else {
                ((w + h + 2) * px, ((w + h) / 2 + d + 2) * px)
            };
            if width
                .checked_mul(height)
                .is_none_or(|n| n > 32 * 1024 * 1024)
            {
                return Err("output too large".into());
            }
            let mut pixels = vec![bg; width * height];
            if d == 1 {
                for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
                    for (x, block) in row.chunks_exact_mut(px).enumerate() {
                        block.fill(colors[g.state[x + w * (y / px)] as usize])
                    }
                }
            } else {
                iso(g, &colors, px, width, &mut pixels)
            }
            png(width, height, &pixels)
        }
        _ => return Err("expected .png or .vox".into()),
    };
    fs::File::create_new(output)
        .and_then(|mut f| f.write_all(&data))
        .map_err(|e| e.to_string())?;
    if ctx.solver_failed {
        eprintln!("warning: solver failed; exported intermediate state")
    }
    Ok(())
}

fn iso(g: &Grid, colors: &[[u8; 3]], px: usize, width: usize, pixels: &mut [[u8; 3]]) {
    let [mx, my, mz] = g.dim;
    let size = px as i32;
    // Every sprite sample stores a face shade and the two sets of edge bits that can override it.
    let mut sprite = Vec::new();
    for j in 0..2 * size - 1 {
        for i in 0..2 * size {
            let (x, y) = (i - size + 1, size - j - 1);
            let face = if 2 * y - x >= 2 * size
                || 2 * y + x > 2 * size
                || 2 * y - x < -2 * size
                || 2 * y + x <= -2 * size
            {
                -1
            } else if x > 0 && 2 * y < x {
                71
            } else if x <= 0 && 2 * y <= -x {
                143
            } else {
                215
            };
            let edge = [
                x == 1 && y <= 0,
                x == 0 && y <= 0,
                x == 1 - size && 2 * y < size && 2 * y >= -size,
                x <= 0 && y == x / 2 + size - 1,
                x == size && 2 * y < size && 2 * y >= -size,
                x > 0 && y == -(x + 1) / 2 + size,
                x > 0 && y == (x + 1) / 2 - size,
                x <= 0 && y == -x / 2 - size + 1,
            ];
            let mask = bits(edge);
            if face >= 0 || mask != 0 {
                sprite.push((i, j, face, mask))
            }
        }
    }
    // Only the nearest voxel along each (1,1,1) ray is visible. Keep C# tie order.
    let xy = mx * my;
    let mut layers = vec![Vec::new(); mx + my + mz - 2];
    for (i, &v) in g.state.iter().enumerate() {
        if v != 0 {
            layers[i % mx + i / mx % my + i / xy].push(i as u32)
        }
    }
    let mut seen = vec![false; (mx + my - 1) * (mx + my + 2 * mz - 3)];
    for layer in layers.iter_mut().rev() {
        layer.retain(|&id| {
            let i = id as usize;
            let (x, y, z) = (i % mx, i / mx % my, i / xy);
            let k = x + my - 1 - y + (x + y + 2 * (mz - 1 - z)) * (mx + my - 1);
            !std::mem::replace(&mut seen[k], true)
        });
    }
    for id in layers.into_iter().flatten() {
        let i = id as usize;
        let (x, y, z) = (i % mx, i / mx % my, i / xy);
        let s = &g.state;
        let a = x == 0 || s[i - 1] == 0;
        let b = y == 0 || s[i - mx] == 0;
        let c = z == 0 || s[i - xy] == 0;
        let edges = bits([
            y + 1 == my || s[i + mx] == 0,
            x + 1 == mx || s[i + 1] == 0,
            a || y + 1 < my && s[i - 1 + mx] != 0,
            a || z + 1 < mz && s[i - 1 + xy] != 0,
            b || x + 1 < mx && s[i - mx + 1] != 0,
            b || z + 1 < mz && s[i - mx + xy] != 0,
            c || x + 1 < mx && s[i - xy + 1] != 0,
            c || y + 1 < my && s[i - xy + mx] != 0,
        ]);
        let left = (width / 2) as i32 + size * (x as i32 - y as i32 - 1);
        let top = (mz - z) * px + px * (x + y) / 2;
        let color = colors[s[i] as usize];
        for &(dx, dy, face, mask) in &sprite {
            let shade = if mask & edges & 252 != 0 {
                0
            } else if mask & edges & 3 != 0 {
                215
            } else {
                face
            };
            let sx = (left + dx) as usize;
            #[allow(clippy::collapsible_if)]
            if shade >= 0 && sx < width {
                if let Some(p) = pixels.get_mut(sx + (top + dy as usize) * width) {
                    *p = color.map(|v| ((v as i32 * shade) >> 8) as u8)
                }
            }
        }
    }
}
fn bits(flags: [bool; 8]) -> u8 {
    flags
        .into_iter()
        .enumerate()
        .fold(0, |m, (i, v)| m | ((v as u8) << i))
}
fn vox(g: &Grid, colors: &[[u8; 3]]) -> R<Vec<u8>> {
    let [w, h, d] = g.dim;
    if g.dim.iter().any(|&v| v > 256) {
        return Err("VOX coordinates require dimensions <=256".into());
    }
    let n = g.state.iter().filter(|&&v| v != 0).count() as u32;
    let mut out = Vec::with_capacity(1112 + 4 * n as usize);
    let mut chunk = |id: &[u8; 4], words: &[u32]| {
        out.extend(id);
        for v in words {
            out.extend(v.to_le_bytes())
        }
    };
    chunk(b"VOX ", &[150]);
    chunk(b"MAIN", &[0, 1092 + 4 * n]);
    chunk(b"PACK", &[4, 0, 1]);
    chunk(b"SIZE", &[12, 0, w as u32, h as u32, d as u32]);
    chunk(b"XYZI", &[4 + 4 * n, 0, n]);
    for (i, &v) in g.state.iter().enumerate() {
        if v != 0 {
            out.extend([(i % w) as u8, (i / w % h) as u8, (i / w / h) as u8, v + 1])
        }
    }
    out.extend(b"RGBA");
    out.extend(1024u32.to_le_bytes());
    out.extend([0; 4]);
    for c in colors {
        out.extend(c);
        out.push(0)
    }
    for i in colors.len()..255 {
        out.extend([254 - i as u8; 3]);
        out.push(255)
    }
    out.extend([0; 4]);
    Ok(out)
}
fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(name);
    out.extend(data);
    let mut crc = !0u32;
    for &v in name.iter().chain(data) {
        crc ^= v as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ ((crc & 1).wrapping_neg() & 0xedb88320)
        }
    }
    out.extend((!crc).to_be_bytes());
}
fn png(w: usize, h: usize, pixels: &[[u8; 3]]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = (w as u32).to_be_bytes().to_vec();
    header.extend((h as u32).to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    let mut z = vec![120, 1];
    let (mut a, mut b) = (1u32, 0u32);
    for row in pixels.chunks_exact(w) {
        for data in [&[0u8][..], row.as_flattened()] {
            for part in data.chunks(65535) {
                z.push(0);
                let len = part.len() as u16;
                z.extend(len.to_le_bytes());
                z.extend((!len).to_le_bytes());
                z.extend(part);
                for &v in part {
                    a = (a + v as u32) % 65521;
                    b = (b + a) % 65521
                }
            }
        }
    }
    z.extend([1, 0, 0, 255, 255]); // final empty stored block
    z.extend(((b << 16) | a).to_be_bytes());
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}
