//! Immutable simulation results. Only callers for the same input wait for each other.
use crate::{R, retention::Ticket};
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::Duration,
};

pub struct BakeCache<K, T> {
    state: Mutex<State<K, T>>,
    ready: Condvar,
}

#[allow(clippy::type_complexity)]
struct State<K, T> {
    baking: Vec<(Arc<K>, Arc<OnceLock<Arc<T>>>)>,
    entries: BTreeMap<u64, (u64, Ticket<(Arc<K>, Arc<T>)>)>,
    clock: u64,
    until_prune: usize,
    evictions: u64,
}

impl<K, T> State<K, T> {
    fn prune(&mut self) {
        let n = self.entries.len();
        self.entries.retain(|_, (_, t)| t.live());
        self.until_prune = self.entries.len().max(64);
        self.evictions += (n - self.entries.len()) as u64;
    }

    fn lookup(&mut self, hash: u64, key: &K) -> Option<Arc<T>>
    where
        K: Eq,
    {
        let (last, ticket) = self.entries.get_mut(&hash)?;
        let entry = ticket.peek()?;
        // A collision can displace a value, never return the wrong one.
        if entry.0.as_ref() != key {
            return None;
        }
        self.clock += 1;
        *last = self.clock;
        ticket.touch();
        Some(entry.1.clone())
    }
}

fn fingerprint(key: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    h.finish()
}

struct Pending<'a, K, T>(&'a BakeCache<K, T>, Arc<K>);

impl<K, T> Drop for Pending<'_, K, T> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        state.baking.retain(|(key, _)| !Arc::ptr_eq(key, &self.1));
        self.0.ready.notify_all();
    }
}

impl<K, T> Default for BakeCache<K, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, T> BakeCache<K, T> {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                baking: Vec::new(),
                entries: BTreeMap::new(),
                clock: 0,
                until_prune: 64,
                evictions: 0,
            }),
            ready: Condvar::new(),
        }
    }

    pub(crate) fn usage(&self) -> crate::system::CacheUsage {
        let mut state = self.state.lock().unwrap();
        state.prune();
        crate::system::CacheUsage {
            bytes: state.entries.values().map(|(_, t)| t.bytes()).sum(),
            entries: state.entries.len(),
            evictions: state.evictions,
            budget: crate::system::cache_budget().shared,
        }
    }

    pub(crate) fn clear(&self) {
        self.state.lock().unwrap().entries.clear();
    }

    /// Probe a completed result for additional validation, without triggering a build.
    pub fn get_if_ready(&self, key: &K) -> Option<Arc<T>>
    where
        K: Eq + Hash,
    {
        let hash = fingerprint(key);
        self.state.lock().unwrap().lookup(hash, key)
    }

    /// Highest positive score wins, with the most recent entry breaking ties.
    /// Score outside the lock: comparing a long input history must not stall other jobs.
    pub fn get_matching(&self, score: impl Fn(&K, &T) -> usize) -> Option<Arc<T>> {
        let entries: Vec<_> = self
            .state
            .lock()
            .unwrap()
            .entries
            .iter()
            .filter_map(|(&hash, (last, t))| Some((hash, *last, t.peek()?)))
            .collect();
        let (_, _, hash, best) = entries
            .into_iter()
            .filter_map(|(hash, last, e)| {
                let rank = score(&e.0, &e.1);
                (rank > 0).then_some((rank, last, hash, e))
            })
            .max_by_key(|&(rank, last, _, _)| (rank, last))?;
        let mut state = self.state.lock().unwrap();
        state.clock += 1;
        let now = state.clock;
        if let Some((last, t)) = state.entries.get_mut(&hash)
            && t.peek().is_some_and(|v| Arc::ptr_eq(&v, &best))
        {
            *last = now;
            t.touch();
        }
        Some(best.1.clone())
    }

    /// Returns (result, cache_hit). The estimator counts key + value heap allocations.
    pub fn get_or_bake(
        &self,
        key: K,
        limit: usize,
        build: impl FnOnce() -> R<T>,
        heap_bytes: impl FnOnce(&K, &T) -> usize,
    ) -> R<(Arc<T>, bool)>
    where
        K: Eq + Hash + Send + Sync + 'static,
        T: Send + Sync + 'static,
    {
        crate::system::check_canceled()?;
        if limit == 0 {
            return Ok((Arc::new(build()?), false));
        }
        let hash = fingerprint(&key);
        let mut state = self.state.lock().unwrap();
        loop {
            if let Some(value) = state.lookup(hash, &key) {
                return Ok((value, true));
            }
            let Some((_, flight)) = state.baking.iter().find(|(k, _)| k.as_ref() == &key) else {
                break;
            };
            // Keep the result for existing waiters even if it cannot be retained.
            let flight = flight.clone();
            let (guard, _) = self
                .ready
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap();
            drop(guard);
            crate::system::tick()?;
            if let Some(value) = flight.get() {
                return Ok((value.clone(), true));
            }
            state = self.state.lock().unwrap();
        }
        let key = Arc::new(key);
        let flight = Arc::new(OnceLock::new());
        state.baking.push((key.clone(), flight.clone()));
        drop(state);
        // On cancel, error or panic the next caller can retry with its own job limits.
        let _pending = Pending(self, key.clone());
        let start = std::time::Instant::now();
        let value = Arc::new(build()?);
        crate::system::check_canceled()?;
        let bytes = heap_bytes(&key, &value)
            .saturating_add(size_of::<K>() + size_of::<T>() + 12 * size_of::<usize>());
        if bytes <= limit
            && let Some(ticket) = Ticket::new((key, value.clone()), bytes, start.elapsed())
        {
            let mut state = self.state.lock().unwrap();
            if state.until_prune == 0 {
                state.prune();
            }
            state.clock += 1;
            state.until_prune -= 1;
            let now = state.clock;
            if state.entries.insert(hash, (now, ticket)).is_some() {
                state.evictions += 1;
            }
        }
        let _ = flight.set(value.clone());
        Ok((value, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_only_matching_completed_entries() {
        let cache = BakeCache::new();
        for k in [1usize, 3, 2] {
            cache.get_or_bake(k, 4096, || Ok(10 * k), |_, _| 0).unwrap();
        }
        assert!(cache.get_matching(|_, _| 0).is_none());
        assert_eq!(*cache.get_matching(|_, _| 1).unwrap(), 20);
        assert_eq!(*cache.get_matching(|k, _| *k).unwrap(), 30);
        assert_eq!(*cache.get_matching(|_, _| 1).unwrap(), 30);
        assert_eq!(
            *cache
                .get_matching(|k, _| if *k < 3 { *k } else { 0 })
                .unwrap(),
            20
        );
    }

    #[test]
    fn concurrent_requests_build_once_and_retry_failures() {
        let c = BakeCache::new();
        let n = std::sync::atomic::AtomicUsize::new(0);
        assert!(
            c.get_or_bake(1, 4096, || crate::fail("cancel"), |_, _| 0)
                .is_err()
        );
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let (value, _) = c
                        .get_or_bake(
                            1,
                            4096,
                            || {
                                n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                std::thread::sleep(Duration::from_millis(10));
                                Ok(42)
                            },
                            |_, _| 0,
                        )
                        .unwrap();
                    assert_eq!(*value, 42);
                });
            }
        });
        assert_eq!(n.into_inner(), 1);
    }

    #[test]
    fn oversize_result_reaches_waiters_without_being_retained() {
        let cache = BakeCache::new();
        let started = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let producer = scope.spawn(|| {
                cache
                    .get_or_bake(
                        1,
                        1,
                        || {
                            started.wait();
                            let start = std::time::Instant::now();
                            while Arc::strong_count(&cache.state.lock().unwrap().baking[0].1) < 3 {
                                assert!(start.elapsed() < Duration::from_secs(5));
                                std::thread::yield_now();
                            }
                            Ok(3)
                        },
                        |_, _| 200,
                    )
                    .unwrap()
                    .0
            });
            started.wait();
            let (v, hit) = cache
                .get_or_bake(1, 1, || panic!("duplicate build"), |_, _| 200)
                .unwrap();
            assert!(hit && Arc::ptr_eq(&v, &producer.join().unwrap()));
        });
        assert!(cache.get_if_ready(&1).is_none());
    }

    #[test]
    fn retains_more_than_thirty_two_entries_and_rejects_oversized_inputs() {
        let c = BakeCache::new();
        let hit = |k, bytes| c.get_or_bake(k, 1024, || Ok(k), |_, _| bytes).unwrap().1;
        for k in 10..90 {
            assert!(!hit(k, 360));
        }
        for k in 10..90 {
            assert!(hit(k, 360));
        }
        assert!(!hit(4, 1024));
        assert!(!hit(4, 1024));
    }
}
