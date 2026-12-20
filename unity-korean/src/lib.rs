//! Unity C ABI. Each successful call owns a separate uncompressed INK1 payload.
use formframe::modeler::{korean, script::ScriptScene};
use std::{panic::catch_unwind, ptr};

/// Returns null and length zero on failure. Release a successful result using ff_house_free.
///
/// # Safety
/// A non-null len must point to writable, aligned usize storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ff_house(id: u32, variant: u32, seed: u32, len: *mut usize) -> *mut u8 {
    if len.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        *len = 0;
    }
    let Ok(Some(bytes)) = catch_unwind(|| {
        let scene = korean::generate(id, variant, seed).ok()?;
        pack(&scene).map(Vec::into_boxed_slice)
    }) else {
        return ptr::null_mut();
    };
    unsafe {
        *len = bytes.len();
    }
    Box::into_raw(bytes).cast()
}

/// # Safety
/// Supply null or the exact pointer and length returned by ff_house, once, after all reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ff_house_free(data: *mut u8, len: usize) {
    if !data.is_null() {
        unsafe {
            drop(Box::from_raw(ptr::slice_from_raw_parts_mut(data, len)));
        }
    }
}

// Geometry shares vertices only across identical pigments. Keep linear floats until
// after welding, since distinct pigments can quantize to the same byte.
fn pigment([r, g, b, _]: [f64; 4]) -> [f32; 3] {
    let c = [r, g, b].map(|v| v.powf(1. / 2.2));
    let tone = c[0] * 0.32 + c[1] * 0.53 + c[2] * 0.15;
    std::array::from_fn(|i| {
        let v = (c[i] * 0.52 + tone * 0.48) * [1.04, 0.96, 0.86][i] + [0.022, 0.018, 0.014][i];
        v.clamp(0., 1.).powf(2.2) as f32
    })
}

type Vertex = [f32; 6];

fn has_area(a: Vertex, b: Vertex, c: Vertex) -> bool {
    let (x, y, z) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    let (u, v, w) = (c[0] - a[0], c[1] - a[1], c[2] - a[2]);
    let (i, j, k) = (y * w - z * v, z * u - x * w, x * v - y * u);
    i * i + j * j + k * k > 1e-18
}

fn pack(scene: &ScriptScene) -> Option<Vec<u8>> {
    let mut output = b"INK1".to_vec();
    for moving in [false, true] {
        let parts = scene
            .parts
            .iter()
            .filter(|p| (p.name.starts_with("wheel") || p.name.starts_with("lever")) == moving);
        let count: usize = parts.clone().map(|p| p.mesh.pos.len()).sum();
        if count == 0 {
            if moving {
                break;
            }
            return None;
        }
        let mut points = Vec::with_capacity(count);
        for part in parts.clone() {
            let [r, g, b] = pigment(scene.materials.get(&part.mat)?.linear_rgba);
            for pos in &part.mesh.pos {
                // Half turn about +Y keeps the winding and faces the gameplay camera.
                let (x, y, z) = (-pos.0 as f32, pos.1 as f32, -pos.2 as f32);
                if !(x.abs() < 50. && y.abs() < 50. && z.abs() < 50.) {
                    return None;
                }
                points.push(([x, y, z, r, g, b], points.len()));
            }
        }
        points.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut remap = vec![0u16; count];
        let mut verts = Vec::with_capacity(count.min(65535));
        for (vertex, index) in points {
            if verts.last() != Some(&vertex) {
                verts.push(vertex);
            }
            remap[index] = u16::try_from(verts.len()).ok()? - 1;
        }
        let start = output.len();
        output.reserve(
            8 + 16 * verts.len() + 6 * parts.clone().map(|p| p.mesh.tris.len()).sum::<usize>(),
        );
        output.extend((verts.len() as u32).to_le_bytes());
        output.extend([0; 4]);
        for v in &verts {
            for x in &v[..3] {
                output.extend(x.to_le_bytes());
            }
        }
        for v in &verts {
            for c in &v[3..] {
                output.push((c * 255.).round_ties_even() as u8);
            }
            output.push(255);
        }
        let indices = output.len();
        let mut offset = 0;
        for part in parts {
            let local = &remap[offset..offset + part.mesh.pos.len()];
            for tri in &part.mesh.tris {
                let ids = tri.map(|i| local[i as usize]);
                let [a, b, c] = ids.map(|i| verts[usize::from(i)]);
                if has_area(a, b, c) {
                    for i in ids {
                        output.extend(i.to_le_bytes());
                    }
                }
            }
            offset += local.len();
        }
        let n = u32::try_from((output.len() - indices) / 2).ok()?;
        if n == 0 {
            return None;
        }
        output[start + 4..start + 8].copy_from_slice(&n.to_le_bytes());
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_requests() {
        let mut len = 123;
        unsafe {
            assert!(ff_house(0, 0, 0, &mut len).is_null());
            assert_eq!(len, 0);
            assert!(ff_house(1, 0, 0, ptr::null_mut()).is_null());
            ff_house_free(ptr::null_mut(), 0);
        }
    }
    #[test]
    fn moving_parts_have_local_indices_and_an_independent_mesh() {
        for (id, groups) in [(1, 1), (9, 2), (10, 2)] {
            let mut len = 0;
            unsafe {
                let data = ff_house(id, 0, 0, &mut len);
                assert!(!data.is_null());
                let bytes = std::slice::from_raw_parts(data, len);
                assert_eq!(&bytes[..4], b"INK1");
                let mut offset = 4;
                for _ in 0..groups {
                    let header = &bytes[offset..offset + 8];
                    let vertices = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
                    let indices = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
                    assert!((3..=65535).contains(&vertices));
                    assert!(indices > 0 && indices % 3 == 0);
                    offset += 8 + 16 * vertices;
                    for pair in bytes[offset..offset + 2 * indices].chunks_exact(2) {
                        assert!(
                            usize::from(u16::from_le_bytes(pair.try_into().unwrap())) < vertices
                        );
                    }
                    offset += indices * 2;
                }
                assert_eq!(offset, len);
                ff_house_free(data, len);
            }
        }
    }
}
