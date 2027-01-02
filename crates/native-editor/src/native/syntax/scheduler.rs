//! All editor windows share a small priority queue. Nothing on the UI thread
//! waits for a parser, query, or eviction.
use super::document::Parsed;
use crate::snapshot::DocumentSnapshot;
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};
type Job = Box<dyn FnOnce() + Send>;
struct Queue {
    jobs: Mutex<[VecDeque<(Instant, Job)>; 5]>,
    available: std::sync::atomic::AtomicBool,
    wake: Condvar,
}
struct Cached {
    used: Instant,
    data: Arc<Parsed>,
    alive: Weak<std::sync::atomic::AtomicU64>,
}
static CACHE: Mutex<VecDeque<Cached>> = Mutex::new(VecDeque::new());
fn prune(cache: &mut VecDeque<Cached>) {
    cache.retain(|v| v.alive.strong_count() > 0 && v.used.elapsed() < Duration::from_secs(60));
    let mut cost: usize = cache.iter().map(|c| c.data.cost).sum();
    while cache.len() > 3 || cost > 128 * 1024 * 1024 {
        if let Some(v) = cache.pop_front() {
            cost -= v.data.cost
        } else {
            break;
        }
    }
}
pub(crate) fn submit(priority: usize, job: impl FnOnce() + Send + 'static) -> bool {
    static QUEUE: OnceLock<Queue> = OnceLock::new();
    let q = QUEUE.get_or_init(|| Queue {
        jobs: Default::default(),
        available: Default::default(),
        wake: Condvar::new(),
    });
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let count = std::thread::available_parallelism()
            .map_or(1, |n| n.get().saturating_sub(1).clamp(1, 4));
        for _ in 0..count {
            if std::thread::Builder::new()
                .name("syntax".into())
                .spawn(move || loop {
                    let mut jobs = q.jobs.lock().unwrap();
                    let now = Instant::now();
                    if let Some((_, job)) = jobs
                        .iter_mut()
                        .find_map(|jobs| jobs.pop_front_if(|(ready, _)| *ready <= now))
                    {
                        drop(jobs);
                        job();
                    } else {
                        let delay = jobs
                            .iter()
                            .filter_map(|jobs| {
                                jobs.front()
                                    .map(|(ready, _)| ready.saturating_duration_since(now))
                            })
                            .min()
                            .unwrap_or(Duration::from_secs(5));
                        let (jobs, timeout) = q.wake.wait_timeout(jobs, delay).unwrap();
                        drop(jobs);
                        if timeout.timed_out() && delay >= Duration::from_secs(5) {
                            prune(&mut CACHE.lock().unwrap())
                        }
                    }
                })
                .is_ok()
            {
                q.available
                    .store(true, std::sync::atomic::Ordering::Release);
            }
        }
    });
    if !q.available.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    // Only the first edit starts the timer. Subsequent edits overwrite the
    // queued snapshot rather than pushing the deadline out indefinitely.
    let ready = Instant::now() + Duration::from_millis(if priority == 0 { 8 } else { 0 });
    q.jobs.lock().unwrap()[priority].push_back((ready, Box::new(job)));
    q.wake.notify_one();
    true
}

pub(crate) fn parse(
    path: &Path,
    doc: &DocumentSnapshot,
    previous: Option<&Parsed>,
    cancel: &dyn Fn() -> bool,
) -> Option<Arc<Parsed>> {
    // A document can be displayed in more than one view. Serialize only
    // competing background builds for the same document.
    static LOCKS: [Mutex<()>; 64] = [const { Mutex::new(()) }; 64];
    let _guard = LOCKS[doc.version.0 as usize % 64].lock().ok()?;
    if doc.stale() || cancel() {
        return None;
    }
    let old = {
        let mut cache = CACHE.lock().ok()?;
        let old = cache
            .iter()
            .position(|c| c.data.version.0 == doc.version.0)
            .and_then(|i| cache.remove(i));
        if let Some(mut hit) = old {
            let data = hit.data.clone();
            hit.used = Instant::now();
            cache.push_back(hit);
            if data.version == doc.version {
                return Some(data);
            }
            Some(data)
        } else {
            None
        }
    };
    let data = Arc::new(Parsed::build(
        path,
        doc,
        old.as_deref().or(previous),
        cancel,
    )?);
    if doc.stale() || cancel() {
        return None;
    }
    let mut cache = CACHE.lock().ok()?;
    cache.retain(|c| c.data.version.0 != doc.version.0);
    cache.push_back(Cached {
        used: Instant::now(),
        data: data.clone(),
        alive: Arc::downgrade(&doc.generation),
    });
    prune(&mut cache);
    Some(data)
}
