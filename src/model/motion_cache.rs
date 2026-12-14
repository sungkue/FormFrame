//! Reuse decoded glTF channels and local transforms before camera, IK and layer edits.
//! Only immutable, loader-validated models are registered. An ordinary Model has
//! public mutable data, so its address alone is never a valid cache key.
use super::*;
use crate::retention::Ticket;
use std::{
    collections::HashMap,
    sync::{
        Mutex, MutexGuard, OnceLock,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Instant,
};

struct Entry {
    channels: Arc<Vec<Channel>>,
    duration: f64,
    poses: Arc<Poses>,
}

#[derive(Default)]
struct Store {
    sources: HashMap<usize, Weak<Model>>,
    decoding: HashMap<usize, Weak<Mutex<()>>>,
    clips: HashMap<(usize, usize), Ticket<Entry>>,
    hits: usize,
    misses: usize,
    evictions: usize,
    budget: usize,
}

fn store() -> MutexGuard<'static, Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            Mutex::new(Store {
                budget: crate::system::cache_budget().shared,
                ..Store::default()
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

impl Store {
    fn prune(&mut self) {
        self.sources.retain(|_, s| s.strong_count() != 0);
        let before = self.clips.len();
        self.clips
            .retain(|(source, _), ticket| self.sources.contains_key(source) && ticket.live());
        self.evictions += before - self.clips.len();
    }
}

pub(crate) fn register_motion_source(m: &Arc<Model>) {
    if m.doc["animations"].list().unwrap_or_default().is_empty() {
        return;
    }
    let mut cache = store();
    if cache.budget == 0 {
        return;
    }
    cache.prune();
    cache
        .sources
        .insert(Arc::as_ptr(m) as usize, Arc::downgrade(m));
}

pub(super) fn clip(m: &Model, a: &J) -> R<Clip> {
    let source = std::ptr::from_ref(m) as usize;
    let animation = std::ptr::from_ref(a) as usize;
    let mut cache = store();
    let Some(owner) = cache
        .sources
        .get(&source)
        .filter(|s| s.strong_count() > 0)
        .cloned()
    else {
        drop(cache);
        return m.decode_clip(a);
    };
    // The Weak prevents allocator address reuse and in-place mutation. Resolve
    // names and #index aliases to the same animation within this exact model.
    // On a cold start, only jobs decoding this particular animation wait.
    let key = (source, animation);
    let find = |cache: &Store| cache.clips.get(&key).and_then(Ticket::get);
    let mut found = find(&cache);
    let gate;
    let _guard;
    if found.is_none() {
        cache.decoding.retain(|_, weak| weak.strong_count() != 0);
        let slot = cache.decoding.entry(animation).or_default();
        gate = slot.upgrade().unwrap_or_else(|| {
            let lock = Arc::new(Mutex::new(()));
            *slot = Arc::downgrade(&lock);
            lock
        });
        drop(cache);
        _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
        crate::system::check_canceled()?;
        cache = store();
        found = find(&cache);
    }
    if let Some(entry) = found {
        cache.hits += 1;
        drop(cache);
        crate::system::cache_event("clip_hit");
        return Ok(Clip {
            channels: entry.channels.clone(),
            duration: entry.duration,
            poses: Arc::downgrade(&entry.poses),
            qa: a["extras"]["formframe_qa"].clone(),
        });
    }
    cache.misses += 1;
    let budget = cache.budget;
    drop(cache);
    crate::system::cache_event("clip_miss");
    let start = Instant::now();
    let mut clip = m.decode_clip(a)?;
    let channels = &clip.channels;
    let bytes = size_of::<Entry>()
        + size_of::<Poses>()
        + 128
        + channels.capacity() * size_of::<Channel>()
        + channels
            .iter()
            .map(|c| {
                c.times.capacity() * size_of::<f64>() + c.values.capacity() * size_of::<[f64; 4]>()
            })
            .sum::<usize>();
    if bytes > budget {
        return Ok(clip);
    }
    let poses = Arc::new(Poses {
        source: owner,
        frames: Mutex::default(),
    });
    clip.poses = Arc::downgrade(&poses);
    let entry = Entry {
        channels: channels.clone(),
        duration: clip.duration,
        poses,
    };
    if let Some(ticket) = Ticket::new(entry, bytes, start.elapsed()) {
        let mut cache = store();
        if cache.clips.len() == cache.clips.capacity() {
            cache.prune();
        }
        if cache.clips.insert(key, ticket).is_some() {
            cache.evictions += 1;
        }
    }
    Ok(clip)
}

type Frame = Arc<Mutex<Option<Ticket<Vec<Tr>>>>>;

pub(super) struct Poses {
    source: Weak<Model>,
    frames: Mutex<HashMap<u64, Frame>>,
}

static POSE_HITS: AtomicUsize = AtomicUsize::new(0);
static POSE_MISSES: AtomicUsize = AtomicUsize::new(0);

impl Poses {
    // Only remove idle slots. A sampler holds an Arc until it has published its result.
    fn live(frame: &Frame) -> bool {
        Arc::strong_count(frame) > 1
            || frame
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(Ticket::live)
    }

    pub(super) fn sample(&self, clip: &Clip, m: &Model, t: f64) -> Vec<Tr> {
        if !std::ptr::eq(self.source.as_ptr(), m) || !t.is_finite() {
            return clip.sample_pose(m, t);
        }
        let frame = {
            let mut frames = self.frames.lock().unwrap_or_else(|e| e.into_inner());
            // Reap evicted entries before growing the index, not on every sample.
            if frames.len() == frames.capacity() && !frames.contains_key(&t.to_bits()) {
                frames.retain(|_, f| Self::live(f));
            }
            frames.entry(t.to_bits()).or_default().clone()
        };
        let mut slot = frame.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = slot.as_ref().and_then(Ticket::get) {
            POSE_HITS.fetch_add(1, Relaxed);
            return (*p).clone();
        }
        POSE_MISSES.fetch_add(1, Relaxed);
        let start = Instant::now();
        let p = clip.sample_pose(m, t);
        let bytes = p.len() * size_of::<Tr>() + 128;
        *slot = Ticket::new(p.clone(), bytes, start.elapsed());
        p
    }
}

pub(crate) fn motion_cache_metrics() -> J {
    let mut cache = store();
    cache.prune();
    let mut bytes = 0;
    let mut frames = 0;
    for clip in cache.clips.values() {
        let Some(entry) = clip.peek() else { continue };
        bytes += clip.bytes();
        let mut index = entry.poses.frames.lock().unwrap_or_else(|e| e.into_inner());
        index.retain(|_, frame| {
            let slot = frame.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ticket) = slot.as_ref().filter(|t| t.live()) {
                bytes += ticket.bytes();
                frames += 1;
                true
            } else {
                Arc::strong_count(frame) > 1
            }
        });
    }
    obj([
        ("budget_bytes", num(cache.budget)),
        ("reserved_bytes", num(bytes)),
        ("bytes", num(bytes)),
        ("entries", num(cache.clips.len())),
        ("evictions", num(cache.evictions)),
        ("clip_hits", num(cache.hits)),
        ("clip_misses", num(cache.misses)),
        ("pose_entries", num(frames)),
        ("pose_hits", num(POSE_HITS.load(Relaxed))),
        ("pose_misses", num(POSE_MISSES.load(Relaxed))),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving(end: f32) -> Model {
        Model {
            deps: vec![],
            doc: parse(
                br#"{
                "bufferViews":[{"byteLength":8},{"byteOffset":8,"byteLength":24}],
                "accessors":[{"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR"},
                    {"bufferView":1,"componentType":5126,"count":2,"type":"VEC3"}],
                "animations":[{"name":"run","samplers":[{"input":0,"output":1}],
                    "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]
            }"#,
            )
            .unwrap(),
            bin: [0., 1., 0., 0., 0., end, 0., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
            names: vec!["root".into()],
            parent: vec![None],
            order: vec![0],
            rest: vec![Tr::default()],
            meshes: vec![],
        }
    }

    #[test]
    fn motion_cache_shares_views_but_isolates_edits_and_reloaded_models() {
        let model = Arc::new(moving(2.));
        register_motion_source(&model);
        let mut still = model.clip("run").unwrap();
        let run = model.clip("#0").unwrap();
        if store().budget >= 4096 {
            assert!(Arc::ptr_eq(&still.channels, &run.channels));
        }
        let mut edited = still.pose(&model, 0.5);
        assert_eq!(edited[0].t.0, 1.);
        edited[0].t.0 = 42.;
        let before = POSE_HITS.load(Relaxed);
        let original = run.pose(&model, 0.5);
        assert_ne!(original[0].t.0, edited[0].t.0);
        assert_eq!(original[0].t.0, 1.);
        if run.poses.upgrade().is_some() {
            assert!(POSE_HITS.load(Relaxed) > before);
        }
        still.freeze(0.);
        assert_eq!(still.pose(&model, 0.5)[0].t.0, 0.);
        assert_eq!(run.pose(&model, 0.5)[0].t.0, 1.);

        let mut changed = moving(8.);
        changed.rest[0].s.0 = 7.;
        let changed = Arc::new(changed);
        register_motion_source(&changed);
        let other = changed.clip("run").unwrap();
        assert_eq!(other.pose(&changed, 0.5)[0].t.0, 4.);
        assert_eq!(run.pose(&changed, 0.5)[0].s.0, 7.);
        assert!(!Arc::ptr_eq(&run.channels, &other.channels));
        let weak = Arc::downgrade(&model);
        drop(model);
        assert!(weak.upgrade().is_none());
        let metrics = motion_cache_metrics();
        assert!(metrics["bytes"].u().unwrap() <= metrics["reserved_bytes"].u().unwrap());
        assert!(metrics["reserved_bytes"].f().unwrap() <= metrics["budget_bytes"].f().unwrap());
        assert!(run.poses.upgrade().is_none());
    }

    #[test]
    fn motion_cache_concurrent_samples_share_over_512_exact_times() {
        let model = Arc::new(moving(2.));
        register_motion_source(&model);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let clip = model.clip("run").unwrap();
                    for i in 0..600 {
                        let t = f64::from(i) / 1024.;
                        assert_eq!(clip.pose(&model, t)[0].t.0, 2. * t);
                    }
                });
            }
        });
        let clip = model.clip("run").unwrap();
        if store().budget >= 1 << 20 {
            let poses = clip.poses.upgrade().unwrap();
            let frames = poses.frames.lock().unwrap();
            assert_eq!(frames.len(), 600);
            assert!(frames.values().all(Poses::live));
        }
    }

    #[test]
    fn motion_cache_bypasses_editable_models() {
        let mut m = moving(2.);
        assert_eq!(m.clip("run").unwrap().pose(&m, 1.)[0].t.0, 2.);
        m.bin[20..24].copy_from_slice(&4f32.to_le_bytes());
        assert_eq!(m.clip("run").unwrap().pose(&m, 1.)[0].t.0, 4.);
    }
}
