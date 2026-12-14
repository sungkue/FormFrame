use crate::{R, system};
use std::cell::Cell;
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

struct PoolState {
    roots: usize,
    extras: usize,
    jobs: usize,
    /// Root slots go in ticket order: a lane that just finished a frame queues behind a job that
    /// was already waiting, instead of taking the slot back before the waiter wakes.
    tickets: u64,
    admitted: u64,
}

static POOL: Mutex<PoolState> = Mutex::new(PoolState {
    roots: 0,
    extras: 0,
    jobs: 0,
    tickets: 0,
    admitted: 0,
});
static AVAILABLE: Condvar = Condvar::new();
static CONCURRENT_ACTIVE: AtomicUsize = AtomicUsize::new(1);

thread_local! {
    static IN_JOB: Cell<usize> = const { Cell::new(0) };
}

fn sync_concurrent(state: &PoolState) {
    CONCURRENT_ACTIVE.store(state.roots.max(state.jobs).max(1), Ordering::Relaxed);
}

struct Slot;
impl Slot {
    fn take() -> Self {
        let mut guard = POOL.lock().unwrap();
        let ticket = guard.tickets;
        guard.tickets += 1;
        let mut state = AVAILABLE
            .wait_while(guard, |s| {
                s.admitted != ticket || s.roots + s.extras >= system::threads()
            })
            .unwrap();
        state.admitted += 1;
        state.roots += 1;
        sync_concurrent(&state);
        // the next ticket may fit as well
        AVAILABLE.notify_all();
        Self
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        let mut state = POOL.lock().unwrap();
        state.roots -= 1;
        sync_concurrent(&state);
        AVAILABLE.notify_all();
    }
}

pub struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        let mut state = POOL.lock().unwrap();
        state.extras -= 1;
        AVAILABLE.notify_all();
    }
}

/// Registers an active job on the current thread so concurrent jobs dynamically
/// share available CPU cores without starving or over-subscribing.
pub struct JobGuard {
    registered: bool,
}

pub fn enter_job() -> JobGuard {
    let prev = IN_JOB.with(|c| {
        let p = c.get();
        c.set(p + 1);
        p
    });
    if prev == 0 {
        let mut state = POOL.lock().unwrap();
        state.jobs += 1;
        sync_concurrent(&state);
        AVAILABLE.notify_all();
        JobGuard { registered: true }
    } else {
        JobGuard { registered: false }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        IN_JOB.with(|c| c.set(c.get().saturating_sub(1)));
        if self.registered {
            let mut state = POOL.lock().unwrap();
            state.jobs = state.jobs.saturating_sub(1);
            sync_concurrent(&state);
            AVAILABLE.notify_all();
        }
    }
}

/// Non-blocking borrow of idle worker slots bounded both by remaining free
/// threads and each concurrent job's fair share (`total / concurrent`).
/// When 1 job runs alone, it scales up to all available cores (`total - 1`).
pub fn take_extra_permits(max_extra: usize) -> Vec<Permit> {
    if max_extra == 0 {
        return Vec::new();
    }
    let total = system::threads();
    let mut state = POOL.lock().unwrap();
    let concurrent = state.roots.max(state.jobs).max(1);
    let fair_extra = total.div_ceil(concurrent).saturating_sub(1);
    // root slots already waiting come first
    let waiting = (state.tickets - state.admitted) as usize;
    let occupied = concurrent + state.extras + waiting;
    let free = total.saturating_sub(occupied);
    let extra = max_extra.min(free).min(fair_extra);
    state.extras += extra;
    (0..extra).map(|_| Permit).collect()
}

/// Fast lock-free check used between work chunks so excess worker threads yield
/// cores back to newly arrived concurrent jobs mid-pass.
pub fn should_yield_worker(worker_index: usize) -> bool {
    let total = system::threads();
    let concurrent = CONCURRENT_ACTIVE.load(Ordering::Relaxed).max(1);
    let fair_extra = total.div_ceil(concurrent).saturating_sub(1);
    worker_index >= fair_extra
}

/// Each lane has at most one buffered result. The consumer owns the ordered stream.
pub fn ordered<T: Send>(
    count: usize,
    workspace: usize,
    task: impl Fn(usize) -> R<T> + Sync,
    mut consume: impl FnMut(usize, T) -> R<()>,
) -> R<()> {
    ordered_lanes(count, workspace, &task, &mut consume)
}

fn ordered_lanes<T: Send>(
    count: usize,
    workspace: usize,
    task: &(dyn Fn(usize) -> R<T> + Sync),
    consume: &mut dyn FnMut(usize, T) -> R<()>,
) -> R<()> {
    let (budget, lanes) = lane_budget(count, workspace);
    let buffer = usize::from(workspace.saturating_mul(lanes).saturating_mul(2) <= budget);
    if count <= 1 || (lanes == 1 && buffer == 0) {
        for i in 0..count {
            let value = {
                let _s = Slot::take();
                system::check_canceled()?;
                task(i)?
            };
            consume(i, value)?;
            crate::tick()?
        }
        return Ok(());
    }
    std::thread::scope(|scope| {
        let mut channels = vec![];
        for lane in 0..lanes {
            let (send, recv) = mpsc::sync_channel(buffer);
            channels.push(recv);
            let ctx = system::worker_context();
            scope.spawn(move || {
                ctx.run(|| {
                    for i in (lane..count).step_by(lanes) {
                        let result = {
                            let _s = Slot::take();
                            system::check_canceled().and_then(|_| task(i))
                        };
                        let failed = result.is_err();
                        if send.send(result).is_err() || failed {
                            break;
                        }
                    }
                })
            });
        }
        for i in 0..count {
            consume(
                i,
                channels[i % lanes]
                    .recv()
                    .map_err(|_| "render worker stopped")??,
            )?;
            crate::tick()?
        }
        Ok(())
    })
}

pub fn rows<T: Send>(out: &mut [T], width: usize, run: impl Fn(usize, &mut [T]) + Sync) {
    bands(out, width, &|start, data| {
        for (i, row) in data.chunks_exact_mut(width).enumerate() {
            if system::check_canceled().is_err() {
                break;
            }
            run(start + i, row)
        }
    });
}

pub fn bands<T: Send>(out: &mut [T], width: usize, visit: &(dyn Fn(usize, &mut [T]) + Sync)) {
    let height = out.len() / width;
    let lanes = if height >= 128 {
        system::threads().min(height)
    } else {
        1
    };
    if lanes == 1 {
        visit(0, out);
        return;
    }
    std::thread::scope(|scope| {
        let permits = take_extra_permits(lanes - 1);
        let strip = height.div_ceil(permits.len() + 1);
        let mut bands = out.chunks_mut(width * strip);
        let first = bands.next().unwrap();
        for (i, (band, permit)) in bands.zip(permits).enumerate() {
            let ctx = system::worker_context();
            scope.spawn(move || {
                let _slot = permit;
                ctx.run(|| visit((i + 1) * strip, band))
            });
        }
        visit(0, first);
    });
}

fn lane_budget(count: usize, workspace: usize) -> (usize, usize) {
    let threads = system::threads();
    let budget = system::mem_budget_bytes();
    (
        budget,
        count.min(threads).min((budget / workspace.max(1)).max(1)),
    )
}

/// Workers retain only lightweight results and take the next available index immediately.
pub fn collect<T: Send>(
    count: usize,
    workspace: usize,
    task: impl Fn(usize) -> R<T> + Sync,
) -> R<Vec<T>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (_, lanes) = lane_budget(count, workspace);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..lanes {
            let ctx = system::worker_context();
            let (next, task) = (&next, &task);
            workers.push(scope.spawn(move || {
                ctx.run(|| -> R<_> {
                    let mut results = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            break;
                        }
                        let _slot = Slot::take();
                        let result = crate::tick().and_then(|()| task(i));
                        if result.is_err() {
                            next.store(count, Ordering::Relaxed);
                        }
                        results.push((i, result?));
                    }
                    Ok(results)
                })
            }));
        }
        let mut ordered = Vec::with_capacity(count);
        for worker in workers {
            ordered.extend(worker.join().map_err(|_| "worker panicked")??);
        }
        ordered.sort_unstable_by_key(|(i, _)| *i);
        Ok(ordered.into_iter().map(|(_, value)| value).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// The pool is process-global and other lib tests (film, shot, modeler, server) hold its slots,
    /// jobs and permits while they run, so a test that needs the pool to itself runs `body` in a
    /// child process of this test binary that runs only that test.
    fn alone(name: &str, body: impl FnOnce()) {
        const ALONE: &str = "FORMFRAME_POOL_TEST_ALONE";
        if std::env::var_os(ALONE).is_some() {
            return body();
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                &format!("parallel::tests::{name}"),
                "--exact",
                "--test-threads=1",
            ])
            .env(ALONE, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn parallel_lanes_use_the_configured_work_budget() {
        let budget = system::mem_budget_bytes();
        assert_eq!(lane_budget(8, budget), (budget, 1));
        assert_eq!(
            lane_budget(8, budget / 2),
            (budget, 2.min(system::threads()))
        );
    }

    #[test]
    fn extra_permits_respect_thread_cap_and_release() {
        alone("extra_permits_respect_thread_cap_and_release", || {
            let _root = Slot::take();
            let extra = take_extra_permits(system::threads() + 16);
            assert!(extra.len() <= system::threads().saturating_sub(1));
            assert!(take_extra_permits(4).is_empty());
            drop(extra);
            let again = take_extra_permits(1);
            assert_eq!(again.len(), usize::from(system::threads() > 1));
        });
    }

    #[test]
    fn ordered_preserves_order_with_nested_extra_permits() {
        alone("ordered_preserves_order_with_nested_extra_permits", || {
            let mut out = Vec::new();
            ordered(
                32,
                1024,
                |i| {
                    let _p = take_extra_permits(4);
                    Ok(i * 3)
                },
                |i, v| {
                    assert_eq!(v, i * 3);
                    out.push(v);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(out.len(), 32);
        });
    }

    #[test]
    fn elastic_permits_scale_down_with_concurrent_jobs_and_expand_when_idle() {
        alone(
            "elastic_permits_scale_down_with_concurrent_jobs_and_expand_when_idle",
            elastic_permits,
        );
    }

    fn elastic_permits() {
        let total = system::threads();
        if total < 4 {
            return;
        }
        let solo = enter_job();
        let solo_permits = take_extra_permits(total);
        assert_eq!(solo_permits.len(), total - 1);
        assert!(!should_yield_worker(total.saturating_sub(2)));
        drop(solo_permits);
        drop(solo);

        let (tx, rx) = mpsc::channel();
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let mut peers = Vec::new();
        for _ in 0..3 {
            let tx = tx.clone();
            let done = Arc::clone(&done);
            peers.push(std::thread::spawn(move || {
                let _job = enter_job();
                tx.send(()).unwrap();
                let mut g = done.0.lock().unwrap();
                while !*g {
                    g = done.1.wait(g).unwrap();
                }
            }));
        }
        for _ in 0..3 {
            rx.recv().unwrap();
        }
        let j4 = enter_job();
        let fair = total.div_ceil(4).saturating_sub(1);
        let shared = take_extra_permits(total);
        assert!(shared.len() <= fair);
        assert!(should_yield_worker(fair));
        drop(shared);
        drop(j4);

        *done.0.lock().unwrap() = true;
        done.1.notify_all();
        for p in peers {
            p.join().unwrap();
        }

        let solo_again = enter_job();
        let expanded = take_extra_permits(total);
        assert_eq!(expanded.len(), total - 1);
        drop(expanded);
        drop(solo_again);
    }
}
