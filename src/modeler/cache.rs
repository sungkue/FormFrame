use super::types::{ENGINE_VER, PartFrame, RawMesh};
use crate::V;
use crate::gpu::resident_cache::{
    fingerprint, fingerprint_f32s, fingerprint_u32s, fingerprint_u64s,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone)]
pub struct CachedPart {
    pub mesh: Arc<RawMesh>,
    pub geom_hash: u64,
}

const CAPACITY: usize = 256;
// The daemon keeps this static alive for its whole life; skin bodies run to tens of MB each.
const BUDGET_BYTES: usize = 512 << 20;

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
    (m.pos.len() + m.nrm.len()) * size_of::<V>() + m.uv.len() * 8 + m.tris.len() * 12
}

/// Least recently used entry at the front; capacity is bounded at 256 parts.
struct LruStore {
    entries: VecDeque<(u64, CachedPart)>,
    capacity: usize,
    budget: usize,
}

impl LruStore {
    const fn new(capacity: usize, budget: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
            budget,
        }
    }
    fn get(&mut self, key: u64) -> Option<CachedPart> {
        let i = self.entries.iter().position(|(k, _)| *k == key)?;
        let entry = self.entries.remove(i)?;
        let val = entry.1.clone();
        self.entries.push_back(entry);
        Some(val)
    }
    fn insert(&mut self, key: u64, val: CachedPart) {
        let size = footprint(&val.mesh);
        self.entries.retain(|(k, _)| *k != key);
        if size > self.budget {
            return;
        }
        let mut used: usize = self.entries.iter().map(|(_, v)| footprint(&v.mesh)).sum();
        while self.entries.len() >= self.capacity || used + size > self.budget {
            let Some((_, old)) = self.entries.pop_front() else {
                break;
            };
            used -= footprint(&old.mesh);
        }
        self.entries.push_back((key, val));
    }
}

static STORE: Mutex<LruStore> = Mutex::new(LruStore::new(CAPACITY, BUDGET_BYTES));

fn store() -> std::sync::MutexGuard<'static, LruStore> {
    STORE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn get(key: u64) -> Option<CachedPart> {
    store().get(key)
}

pub fn insert(key: u64, val: CachedPart) {
    store().insert(key, val)
}

pub fn clear_for_test() {
    store().entries.clear()
}

// Tests use private stores: other modeler tests share the global one in the same process.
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
    fn lru_hits_misses_and_evicts_least_recently_used() {
        let mut s = LruStore::new(3, usize::MAX);
        for k in 1..=3 {
            s.insert(k, part(k as usize));
        }
        assert!(s.get(9).is_none(), "unknown key misses");
        assert_eq!(
            s.get(1).unwrap().geom_hash,
            part(1).geom_hash,
            "hit returns the stored part"
        );
        s.insert(4, part(4)); // 1 was just used, so 2 is the oldest
        assert!(s.get(2).is_none(), "least recently used entry evicted");
        for k in [1, 3, 4] {
            assert!(s.get(k).is_some(), "key {k} kept");
        }
        s.insert(3, part(30));
        assert_eq!(
            s.entries.len(),
            3,
            "re-insert replaces instead of duplicating"
        );
        assert_eq!(s.get(3).unwrap().geom_hash, part(30).geom_hash);
    }

    #[test]
    fn lru_respects_byte_budget() {
        let one = footprint(&part(0).mesh);
        let mut s = LruStore::new(256, 2 * one);
        for k in 1..=3 {
            s.insert(k, part(k as usize));
        }
        assert!(s.get(1).is_none(), "oldest evicted once the budget is full");
        assert!(s.get(2).is_some() && s.get(3).is_some());
        let mut tiny = LruStore::new(256, one - 1);
        tiny.insert(1, part(1));
        assert!(
            tiny.get(1).is_none(),
            "a part larger than the whole budget is not kept"
        );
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
