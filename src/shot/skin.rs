use crate::{
    R,
    bake_cache::BakeCache,
    math::{M, V},
    model::{Model, World},
    system,
};
use std::sync::{Arc, Weak};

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
    pub(super) fn get(model: &Arc<Model>, mid: usize, world: &World) -> R<Arc<Self>> {
        static CACHE: BakeCache<Key, Skin> = BakeCache::new();
        let mesh = &model.meshes[mid];
        let build = || {
            Ok(Self {
                positions: mesh.skin(world),
                normals: mesh.skin_normals(world),
            })
        };
        if mesh.verts.len() < 64 && mesh.binds.is_empty() && mesh.targets.is_empty() {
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
