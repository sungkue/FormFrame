//! One process-wide retention pool. Local indexes hold weak tickets only.
//! An active operation keeps its own Arc even if its cache entry is evicted.
use crate::system;
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, LazyLock, Mutex, Weak},
    time::Duration,
};

static POOL: LazyLock<Mutex<Pool>> = LazyLock::new(|| Mutex::new(Pool::default()));

struct Item {
    _owner: Box<dyn Send>,
    bytes: usize,
    cost_us: u64,
    uses: u64,
    priority: u128,
}

// GreedyDual-Size with frequency: age advances on eviction. Cheap, large,
// rarely reused items lose priority first. Equal priorities use insertion order.
#[derive(Default)]
struct Pool {
    items: HashMap<u64, Item>,
    order: BTreeSet<(u128, u64)>,
    age: u128,
    clock: u64,
    bytes: usize,
    hits: u64,
    saved_us: u64,
    evictions: u64,
}

impl Pool {
    fn score(&self, item: &Item) -> u128 {
        let benefit = u128::from(item.cost_us.max(1)) * u128::from(item.uses.min(64));
        self.age + ((benefit << 20) / item.bytes as u128).max(1)
    }

    fn take(&mut self, id: u64) -> Option<Item> {
        let item = self.items.remove(&id)?;
        self.order.remove(&(item.priority, id));
        self.bytes -= item.bytes;
        Some(item)
    }

    fn put(&mut self, id: u64, mut item: Item) {
        item.priority = self.score(&item);
        self.bytes += item.bytes;
        self.order.insert((item.priority, id));
        self.items.insert(id, item);
    }

    fn insert(&mut self, item: Item, budget: usize, removed: &mut Vec<Item>) -> u64 {
        while self.bytes > budget - item.bytes {
            let &(priority, id) = self.order.first().unwrap();
            self.age = priority;
            removed.push(self.take(id).unwrap());
            self.evictions += 1;
        }
        self.clock += 1;
        self.put(self.clock, item);
        self.clock
    }

    fn hit(&mut self, id: u64) {
        if let Some(mut item) = self.take(id) {
            item.uses = item.uses.saturating_add(1);
            self.hits += 1;
            self.saved_us = self.saved_us.saturating_add(item.cost_us);
            self.put(id, item);
        }
    }
}

pub(crate) struct Ticket<T> {
    id: u64,
    value: Weak<Arc<T>>,
    bytes: usize,
}

impl<T: Send + Sync + 'static> Ticket<T> {
    pub(crate) fn new(value: T, heap: usize, cost: Duration) -> Option<Self> {
        let budget = system::cache_budget().shared;
        let bytes =
            heap.saturating_add(size_of::<T>() + size_of::<Self>() + size_of::<Item>() + 128);
        if bytes > budget {
            return None;
        }
        let owner = Arc::new(Arc::new(value));
        let value = Arc::downgrade(&owner);
        let item = Item {
            _owner: Box::new(owner),
            bytes,
            cost_us: cost.as_micros().min(u64::MAX as u128) as u64,
            uses: 1,
            priority: 0,
        };
        // Owners can themselves hold tickets. Never run destructors under POOL.
        let mut removed = Vec::new();
        let id = POOL.lock().unwrap().insert(item, budget, &mut removed);
        drop(removed);
        Some(Self { id, value, bytes })
    }
}

impl<T> Ticket<T> {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
    pub(crate) fn live(&self) -> bool {
        self.value.strong_count() != 0
    }
    pub(crate) fn peek(&self) -> Option<Arc<T>> {
        self.value.upgrade().map(|v| (*v).clone())
    }
    pub(crate) fn get(&self) -> Option<Arc<T>> {
        let v = self.peek()?;
        self.touch();
        Some(v)
    }
    pub(crate) fn touch(&self) {
        POOL.lock().unwrap().hit(self.id);
    }
}

impl<T> Drop for Ticket<T> {
    fn drop(&mut self) {
        let removed = POOL.lock().unwrap_or_else(|e| e.into_inner()).take(self.id);
        drop(removed);
    }
}

pub(crate) fn metrics() -> (system::CacheUsage, u64, u64) {
    let p = POOL.lock().unwrap();
    (
        system::CacheUsage {
            budget: system::cache_budget().shared,
            bytes: p.bytes,
            entries: p.items.len(),
            evictions: p.evictions,
        },
        p.hits,
        p.saved_us,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_respects_cost_frequency_and_outstanding_handles() {
        let mut p = Pool::default();
        let add = |p: &mut Pool, owner: Box<dyn Send>, bytes, cost_us| {
            let mut retired = Vec::new();
            p.insert(
                Item {
                    _owner: owner,
                    bytes,
                    cost_us,
                    uses: 1,
                    priority: 0,
                },
                100,
                &mut retired,
            )
        };
        let frequent = add(&mut p, Box::new("model"), 25, 10);
        let slow = add(&mut p, Box::new(2_u32), 25, 100);
        let active = Arc::new(vec![12u8]);
        let cheap = add(&mut p, Box::new(active.clone()), 25, 15);
        p.hit(frequent);
        add(&mut p, Box::new("render"), 50, 30);
        assert!(p.items.contains_key(&frequent) && p.items.contains_key(&slow));
        assert!(!p.items.contains_key(&cheap));
        assert_eq!(p.bytes, 100);
        assert_eq!(p.saved_us, 10);
        assert_eq!(Arc::strong_count(&active), 1);
        assert_eq!(active[0], 12);
        add(&mut p, Box::new("simulation"), 100, 300);
        assert_eq!((p.items.len(), p.bytes), (1, 100));
    }
}
