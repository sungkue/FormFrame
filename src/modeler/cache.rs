use super::types::{ENGINE_VER, PartFrame, RawMesh};
use crate::gpu::resident_cache::{
    fingerprint, fingerprint_f32s, fingerprint_u32s, fingerprint_u64s,
};
use crate::{R, V, bake_cache::BakeCache};
use std::sync::Arc;

#[derive(Clone)]
pub struct CachedPart {
    pub mesh: Arc<RawMesh>,
    pub geom_hash: u64,
}

static STORE: BakeCache<u64, CachedPart> = BakeCache::new();

/// Key = part JSON signature + resolved frame + pivot shift + realized upstream geometry + engine version.
pub fn part_cache_key(
    canonical_sig: &str,
    frame: &PartFrame,
    world_shift: V,
    upstream_hashes: &[u64],
) -> u64 {
    let mut b = Vec::with_capacity(canonical_sig.len() + 160 + 8 * upstream_hashes.len());
    b.extend(ENGINE_VER.to_le_bytes());
    b.extend((canonical_sig.len() as u64).to_le_bytes());
    b.extend(canonical_sig.as_bytes());
    let floats = frame
        .origin
        .a()
        .into_iter()
        .chain(frame.rot.a())
        .chain(frame.scale)
        .chain(frame.out_normal.a())
        .chain(world_shift.a());
    for x in floats {
        b.extend(x.to_bits().to_le_bytes());
    }
    for h in upstream_hashes {
        b.extend(h.to_le_bytes());
    }
    fingerprint(&b)
}

pub fn mesh_geom_hash(mesh: &RawMesh) -> u64 {
    let bits = |vs: &[V]| -> Vec<u64> { vs.iter().flat_map(|v| v.a().map(f64::to_bits)).collect() };
    fingerprint_u64s(&[
        fingerprint_u64s(&bits(&mesh.pos)),
        fingerprint_u64s(&bits(&mesh.nrm)),
        fingerprint_f32s(&mesh.uv),
        fingerprint_u32s(mesh.tris.as_flattened()),
    ])
}

fn footprint(m: &RawMesh) -> usize {
    size_of::<RawMesh>()
        + 2 * size_of::<usize>()
        + (m.pos.capacity() + m.nrm.capacity()) * size_of::<V>()
        + m.uv.capacity() * size_of::<[f32; 2]>()
        + m.tris.capacity() * size_of::<[u32; 3]>()
}

pub(crate) fn usage() -> crate::system::CacheUsage {
    STORE.usage()
}

pub(super) fn get_or_build(
    key: u64,
    build: impl FnOnce() -> R<RawMesh>,
) -> R<(Arc<CachedPart>, bool)> {
    let (part, hit) = STORE.get_or_bake(
        key,
        crate::system::cache_budget().shared,
        || {
            let mesh = Arc::new(build()?);
            Ok(CachedPart {
                geom_hash: mesh_geom_hash(&mesh),
                mesh,
            })
        },
        |_, part| footprint(&part.mesh),
    )?;
    crate::system::cache_event(if hit { "part_hit" } else { "part_miss" });
    Ok((part, hit))
}

pub fn clear_for_test() {
    STORE.clear()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Q;

    fn part(n: usize) -> CachedPart {
        let mesh = RawMesh {
            pos: vec![V(n as f64, 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
            nrm: vec![V(1., 0., 0.); 3],
            uv: vec![[0., 0.], [1., 0.], [0., 1.]],
            tris: vec![[0, 1, 2]],
        };
        CachedPart {
            geom_hash: mesh_geom_hash(&mesh),
            mesh: Arc::new(mesh),
        }
    }

    #[test]
    fn meshes_use_shared_space_beyond_the_former_part_count() -> R<()> {
        let limit = crate::system::cache_budget().shared;
        if limit < 1 << 20 {
            return Ok(());
        }
        let parts = BakeCache::new();
        for k in 0..257 {
            parts.get_or_bake(k, limit, || Ok(part(k)), |_, v| footprint(&v.mesh))?;
        }
        let (p, hit) = parts.get_or_bake(0, limit, || crate::fail("part rebuilt"), |_, _| 0)?;
        assert!(hit);
        assert_eq!(p.geom_hash, part(0).geom_hash);
        assert_eq!(parts.usage().entries, 257);
        assert!(parts.usage().bytes <= limit);
        Ok(())
    }

    #[test]
    fn skin_hit_requires_the_same_skeleton_pose() -> R<()> {
        use super::super::{layout, realize_single_part, spec};
        let mut job = crate::parse(
            br#"{
            "dry_run":true, "units":{"H":"1.72m"}, "skeleton":{"pose":"a_pose"},
            "parts":{"body":{"skin":{"voxel":"3cm"}}}
        }"#,
        )?;
        let realize = |j: &crate::J| {
            let spec = spec::parse_spec(j)?;
            let plan = layout::compute_layout(&spec)?;
            realize_single_part("body", &spec, &plan, &Default::default())
        };
        let (_, first) = realize(&job)?;
        let (_, again) = realize(&job)?;
        assert_eq!(first.geom_hash, again.geom_hash);
        if crate::system::cache_budget().shared >= 8 << 20 {
            assert!(again.from_cache);
        }
        job["skeleton"]["pose"] = crate::st("t_pose");
        let (_, changed) = realize(&job)?;
        assert_ne!(first.geom_hash, changed.geom_hash);
        Ok(())
    }

    #[test]
    fn key_changes_with_every_input_and_is_stable() {
        let f = PartFrame::default();
        let base = part_cache_key(r#"{"box":[1,1,1]}"#, &f, V::default(), &[1]);
        assert_eq!(
            base,
            part_cache_key(r#"{"box":[1,1,1]}"#, &f, V::default(), &[1])
        );
        let moved = PartFrame {
            origin: V(0., 0.1, 0.),
            ..f
        };
        let turned = PartFrame {
            rot: Q(V(0., 1., 0.), 0.),
            ..f
        };
        let scaled = PartFrame {
            scale: [2., 1., 1.],
            ..f
        };
        for other in [
            part_cache_key(r#"{"box":[2,1,1]}"#, &f, V::default(), &[1]),
            part_cache_key(r#"{"box":[1,1,1]}"#, &moved, V::default(), &[1]),
            part_cache_key(r#"{"box":[1,1,1]}"#, &turned, V::default(), &[1]),
            part_cache_key(r#"{"box":[1,1,1]}"#, &scaled, V::default(), &[1]),
            part_cache_key(r#"{"box":[1,1,1]}"#, &f, V(0., 0., 0.2), &[1]),
            part_cache_key(r#"{"box":[1,1,1]}"#, &f, V::default(), &[2]),
            part_cache_key(r#"{"box":[1,1,1]}"#, &f, V::default(), &[]),
        ] {
            assert_ne!(base, other);
        }
    }

    #[test]
    fn geom_hash_tracks_geometry() {
        let a = part(1);
        assert_eq!(a.geom_hash, mesh_geom_hash(&a.mesh));
        assert_ne!(a.geom_hash, part(2).geom_hash);
        let mut flipped = (*a.mesh).clone();
        flipped.tris = vec![[0, 2, 1]];
        assert_ne!(a.geom_hash, mesh_geom_hash(&flipped));
    }
}
