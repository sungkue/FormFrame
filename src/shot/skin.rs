use crate::{
    R,
    bake_cache::BakeCache,
    math::{M, V},
    model::{Mesh, Model, World},
    system,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};

// A weak owner keeps its identity unique even after file reload, without
// retaining the model's buffers. Only matrices read by this mesh enter the key.
struct Key {
    model: Weak<Model>,
    mesh: usize,
    pose: Vec<u64>,
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.mesh == other.mesh && self.model.ptr_eq(&other.model) && self.pose == other.pose
    }
}
impl Eq for Key {}
impl std::hash::Hash for Key {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (self.model.as_ptr(), self.mesh, &self.pose).hash(h);
    }
}

pub(super) struct Skin {
    pub positions: Vec<V>,
    pub normals: Vec<V>,
}

impl Skin {
    /// Small rigid meshes are cheaper to rebuild than to key: `get` returns a new skin each call.
    fn cached(mesh: &Mesh) -> bool {
        mesh.verts.len() >= 64 || !mesh.binds.is_empty() || !mesh.targets.is_empty()
    }

    pub(super) fn get(model: &Arc<Model>, mid: usize, world: &World) -> R<Arc<Self>> {
        static CACHE: BakeCache<Key, Skin> = BakeCache::new();
        let mesh = &model.meshes[mid];
        let build = || {
            Ok(Self {
                positions: mesh.skin(world),
                normals: mesh.skin_normals(world),
            })
        };
        if !Self::cached(mesh) {
            return build().map(Arc::new);
        }
        let mut pose = Vec::with_capacity(12 * (1 + mesh.binds.len()) + mesh.targets.len());
        for node in std::iter::once(mesh.node).chain(mesh.binds.iter().map(|b| b.0)) {
            let M(cols, offset) = world[node];
            for v in cols.into_iter().chain([offset]) {
                pose.extend(v.a().map(f64::to_bits));
            }
        }
        let weights = world.morph.get(&mesh.node).unwrap_or(&mesh.defaults);
        pose.extend(weights.iter().take(mesh.targets.len()).map(|w| w.to_bits()));
        let key = Key {
            model: Arc::downgrade(model),
            mesh: mid,
            pose,
        };
        let (skin, hit) =
            CACHE.get_or_bake(key, system::cache_budget().shared, build, |key, skin| {
                key.pose.capacity() * size_of::<u64>()
                    + (skin.positions.capacity() + skin.normals.capacity()) * size_of::<V>()
            })?;
        system::cache_event(if hit { "skin_hit" } else { "skin_miss" });
        Ok(skin)
    }

    // Placement, cloth, camera and material edits stay outside the cached skin.
    pub(super) fn placed(
        model: &Arc<Model>,
        mid: usize,
        world: &World,
        place: M,
        normal: impl Fn(V) -> V,
    ) -> R<Self> {
        let skin = Self::get(model, mid, world)?;
        Ok(Self {
            positions: skin.positions.iter().map(|&p| place.pt(p)).collect(),
            normals: skin
                .normals
                .iter()
                .map(|&n| normal(place.normal(n)))
                .collect(),
        })
    }
}

/// GPU vertex rows: position relative to `origin` (subtracted in f64), then normal.
pub(super) fn gpu_rows(
    positions: impl Iterator<Item = V>,
    normals: impl Iterator<Item = V>,
    origin: V,
) -> Arc<crate::gpu::VertexRows> {
    crate::gpu::VertexRows::new(
        positions
            .zip(normals)
            .map(|(p, n)| {
                let p = p - origin;
                [
                    p.0 as f32, p.1 as f32, p.2 as f32, n.0 as f32, n.1 as f32, n.2 as f32,
                ]
            })
            .collect(),
    )
}

// The weak owner keeps the skin's address unique, so a rebuilt pose never matches an old one.
struct LastRows {
    skin: Weak<Skin>,
    placement: [u64; 15],
    /// Filled when the placement repeats: a moving mesh keeps only its key.
    rows: Option<Arc<crate::gpu::VertexRows>>,
}

/// The last placed rows of each (actor, mesh) of one shot, for meshes that stand still.
#[derive(Default)]
pub(super) struct PlacedRows(Mutex<HashMap<(usize, usize), LastRows>>);

impl PlacedRows {
    /// `gpu_rows` of `skin` (`Skin::get` of `mesh`) under `place`, with unit normals.
    pub(super) fn get(
        &self,
        slot: (usize, usize),
        mesh: &Mesh,
        skin: &Arc<Skin>,
        place: M,
        origin: V,
    ) -> Arc<crate::gpu::VertexRows> {
        let build = || {
            gpu_rows(
                skin.positions.iter().map(|&p| place.pt(p)),
                skin.normals.iter().map(|&n| place.normal(n).unit()),
                origin,
            )
        };
        if !Skin::cached(mesh) {
            return build();
        }
        let M([x, y, z], offset) = place;
        let mut placement = [0; 15];
        for (bits, v) in placement
            .iter_mut()
            .zip([x, y, z, offset, origin].into_iter().flat_map(V::a))
        {
            *bits = v.to_bits();
        }
        let last = |rows| LastRows {
            skin: Arc::downgrade(skin),
            placement,
            rows,
        };
        let mut slots = self.0.lock().unwrap();
        let seen = slots
            .get(&slot)
            .filter(|l| l.skin.as_ptr() == Arc::as_ptr(skin) && l.placement == placement)
            .map(|l| l.rows.clone());
        if seen.is_none() {
            slots.insert(slot, last(None));
        }
        drop(slots);
        if let Some(Some(rows)) = &seen {
            return rows.clone();
        }
        let rows = build();
        if seen.is_some() {
            let kept = last(Some(rows.clone()));
            self.0.lock().unwrap().insert(slot, kept);
        }
        rows
    }
}

#[test]
fn placed_rows_follow_pose_placement_and_origin() -> R<()> {
    let mut m = crate::vfx_physics::builtin_model("sheet")?;
    // a still morph target: the bare sheet is too small to cache
    m.meshes[0]
        .targets
        .push((vec![V::default(); 4], vec![V::default(); 4]));
    let model = Arc::new(m);
    let mut world = model.world(&model.rest);
    let mut place = world[0];
    let mut origin = V::default();
    let mut skin = Skin::get(&model, 0, &world)?;
    let cache = PlacedRows::default();
    let stored = || cache.0.lock().unwrap()[&(0, 0)].rows.is_some();
    for step in 0..4 {
        match step {
            1 => place.1 = V(0., 3., 0.),
            2 => origin = V(4096., 0., 0.),
            3 => {
                world[0].1 = V::Y;
                skin = Skin::get(&model, 0, &world)?;
            }
            _ => {}
        }
        let placed = Skin::placed(&model, 0, &world, place, V::unit)?;
        let want = gpu_rows(
            placed.positions.iter().copied(),
            placed.normals.iter().copied(),
            origin,
        );
        let mut previous = None;
        for kept in [false, true, true] {
            let actual = cache.get((0, 0), &model.meshes[0], &skin, place, origin);
            assert_eq!(&actual[..], &want[..], "step {step}");
            if let Some(prev) = previous {
                assert!(Arc::ptr_eq(&actual, &prev));
            }
            previous = kept.then_some(actual);
            assert_eq!(stored(), kept, "step {step}");
        }
    }
    Ok(())
}

#[test]
fn placed_rows_skip_small_rigid_meshes() -> R<()> {
    let model = Arc::new(crate::vfx_physics::builtin_model("sheet")?);
    let mut world = model.world(&model.rest);
    let place = world[0];
    let cache = PlacedRows::default();
    for y in [0., 0., 2.] {
        world[0].1 = V(0., y, 0.);
        let skin = Skin::get(&model, 0, &world)?;
        let rows = cache.get((0, 0), &model.meshes[0], &skin, place, V::default());
        assert!(rows.len() == 4 && rows.iter().all(|r| r[1] == y as f32));
        assert!(cache.0.lock().unwrap().is_empty());
    }
    Ok(())
}

#[test]
fn skin_reuses_only_unchanged_mesh_pose() -> R<()> {
    let mut m = crate::vfx_physics::builtin_model("sheet")?;
    let mut world = m.world(&m.rest);
    let id = world[0];
    world.nodes.extend([id, id]);
    let mesh = &mut m.meshes[0];
    mesh.binds.push((1, id));
    mesh.weights = vec![vec![(0, 1.)]; 4];
    mesh.targets.push((vec![V::Y; 4], vec![V(1., 0., 0.); 4]));
    let model = Arc::new(m);
    let first = Skin::get(&model, 0, &world)?;
    world[2].1 = V::Y;
    let second = Skin::get(&model, 0, &world)?;
    if system::cache_budget().shared >= 4096 {
        assert!(Arc::ptr_eq(&first, &second));
    }
    world[1].1 = V::Y;
    let moved = Skin::get(&model, 0, &world)?;
    assert_eq!(moved.positions[0].1, 1.);
    world.morph.insert(0, vec![0.5]);
    let changed = Skin::get(&model, 0, &world)?;
    assert_eq!(changed.positions[0].1, 1.5);
    assert_eq!(
        changed.normals[0].a(),
        model.meshes[0].skin_normals(&world)[0].a()
    );
    let mut place = id;
    place.1 = V::Y;
    let placed = Skin::placed(&model, 0, &world, place, V::unit)?;
    assert_eq!(placed.positions[0].1, 2.5);
    assert_eq!(changed.positions[0].1, 1.5);
    assert_eq!(first.positions[0].1, 0.);
    let owner = Arc::downgrade(&model);
    drop(model);
    assert!(owner.upgrade().is_none());
    Ok(())
}
