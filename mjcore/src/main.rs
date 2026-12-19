// Batch comparison harness. Run from the upstream checkout, one TSV case per line.
use mjcore::{Assets, Program};
use std::{
    fmt::Write as _,
    fs,
    io::{self, BufRead},
    path::Path,
    time::Instant,
};

#[cfg(windows)]
fn peak() -> usize {
    // PROCESS_MEMORY_COUNTERS has two DWORDs followed by eight SIZE_T fields.
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        faults: u32,
        sizes: [usize; 8],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, bytes: u32) -> i32;
    }
    let size = std::mem::size_of::<Counters>() as u32;
    let mut info = Counters {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the pseudo-handle refers to this process and info is writable for size bytes.
    unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut info, size);
    }
    info.sizes[0]
}

#[cfg(not(windows))]
fn peak() -> usize {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse::<usize>()
                    .ok()
            })
        })
        .unwrap_or(0)
        * 1024
}

// Hash raw grid bytes after collecting timings and peak RSS.
#[allow(clippy::chunks_exact_to_as_chunks)]
fn sha256(state: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut hash: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut full = state.chunks_exact(64);
    let rest = full.remainder();
    let mut tail = [0; 128];
    let end = if rest.len() < 56 { 64 } else { 128 };
    tail[..rest.len()].copy_from_slice(rest);
    tail[rest.len()] = 0x80;
    tail[end - 8..end].copy_from_slice(&(8 * state.len() as u64).to_be_bytes());
    for block in full.by_ref().chain(tail[..end].chunks_exact(64)) {
        let mut w = [0u32; 64];
        for (v, x) in w.iter_mut().zip(block.chunks_exact(4)) {
            *v = u32::from_be_bytes(x.try_into().unwrap());
        }
        for t in 16..64 {
            let (x, y) = (w[t - 15], w[t - 2]);
            let p = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let q = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[t] = w[t - 16]
                .wrapping_add(w[t - 7])
                .wrapping_add(p)
                .wrapping_add(q);
        }
        let mut h = hash;
        for t in 0..64 {
            let [a, b, c, d, e, f, g, z] = h;
            let p = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let q = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let u = z
                .wrapping_add(p)
                .wrapping_add(g ^ (e & (f ^ g)))
                .wrapping_add(K[t])
                .wrapping_add(w[t]);
            let v = q.wrapping_add((a & b) | (c & (a | b)));
            h = [u.wrapping_add(v), a, b, c, d.wrapping_add(u), e, f, g];
        }
        for (v, x) in hash.iter_mut().zip(h) {
            *v = v.wrapping_add(x);
        }
    }
    hash.iter().map(|x| format!("{x:08x}")).collect()
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c)
            }
            '\0'..='\u{1f}' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn run(a: &[&str]) -> Result<String, String> {
    if !(7..=9).contains(&a.len()) {
        return Err("expected id name mx my mz seed steps [rawfile] [gif]".into());
    }
    let name = a[1];
    if name.is_empty() || name.contains(['/', '\\', ':']) || matches!(name, "." | "..") {
        return Err("name must be a model basename".into());
    }
    let num = |i: usize| a[i].trim().parse::<i32>().map_err(|e| e.to_string());
    let dim = [num(2)?, num(3)?, num(4)?];
    if dim.iter().any(|&d| d < 1) {
        return Err("bad dimensions".into());
    }
    let seed = num(5)?;
    let limit = num(6)?.max(0) as usize;
    let gif = a
        .get(8)
        .unwrap_or(&"false")
        .trim()
        .to_ascii_lowercase()
        .parse::<bool>()
        .map_err(|e| e.to_string())?;
    let t = Instant::now();
    let src = fs::read_to_string(format!("models/{name}.xml")).map_err(|e| e.to_string())?;
    let assets = Assets::new(Path::new("."));
    let mut p = Program::load(
        src.trim_start_matches('\u{feff}'),
        dim.map(|n| n as usize),
        &assets,
    )?;
    let load_ms = t.elapsed().as_secs_f64() * 1000.;
    let t = Instant::now();
    let ctx = p.run(seed, limit, gif)?;
    let run_ms = t.elapsed().as_secs_f64() * 1000.;
    let peak_bytes = peak();
    let [mx, my, mz] = ctx.grid.dim;
    let steps = ctx.counter;
    let sha256 = sha256(&ctx.grid.state);
    let legend = quote(&ctx.grid.chars.iter().collect::<String>());
    if let Some(path) = a.get(7).filter(|&&p| p != "-" && !p.is_empty()) {
        fs::write(path, &ctx.grid.state).map_err(|e| e.to_string())?;
    }
    let solver_failed = ctx.solver_failed;
    let step_capped = p.step_capped;
    Ok(format!(
        r#""ok":true,"step_capped":{step_capped},"solver_failed":{solver_failed},"mx":{mx},"my":{my},"mz":{mz},"steps":{steps},"sha256":"{sha256}","load_ms":{load_ms},"run_ms":{run_ms},"peak_bytes":{peak_bytes},"legend":{legend},"error":null"#
    ))
}

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let line = line?;
        let fields: Vec<_> = line.split('\t').collect();
        let id = quote(fields[0]);
        let row = run(&fields).unwrap_or_else(|e| format!(r#""ok":false,"error":{}"#, quote(&e)));
        println!(r#"{{"id":{id},{row}}}"#);
    }
    Ok(())
}

#[test]
fn digest_and_escaping() {
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256(&[b'a'; 1000]),
        "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
    );
    assert_eq!(quote("a\n\""), r#""a\u000a\"""#);
}
