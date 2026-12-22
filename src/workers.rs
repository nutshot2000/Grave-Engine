//! A few helper threads that stay ready between frames, for sharing one big
//! job between the CPU's cores. Starting fresh threads costs about half a
//! millisecond each time, and a frame shares out work a dozen times.
//!
//! `run` hands out the jobs, helps with them itself, and comes back when all
//! are done, with the results in order. Because whoever asks also works, a
//! job can itself call `run` without anything getting stuck.

use std::any::Any;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// One call to `run`: `count` jobs, handed out by number.
struct Batch {
    next: AtomicUsize,
    count: usize,
    /// Does job n. Points into the stack of the `run` that made it.
    job: *const (dyn Fn(usize) + Sync),
    finished: Mutex<usize>,
    done: Condvar,
}
// Safety: `job` is Sync, and only used for jobs numbered below `count`. `run`
// doesn't return (or unwind) until every one of those has finished, so what
// it points at is still there.
unsafe impl Send for Batch {}
unsafe impl Sync for Batch {}

impl Batch {
    /// Do jobs until none are left to start.
    fn work(&self) {
        loop {
            let n = self.next.fetch_add(1, Ordering::Relaxed);
            if n >= self.count {
                return;
            }
            // (Never panics: `run` catches panics inside the job.)
            unsafe { (*self.job)(n) };
            let mut finished = self.finished.lock().unwrap();
            *finished += 1;
            if *finished == self.count {
                self.done.notify_all();
            }
        }
    }
}

struct Pool {
    waiting: Mutex<VecDeque<Arc<Batch>>>,
    wake: Condvar,
}

/// How many cores there are to share work between (at most 16).
pub fn cores() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16))
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<&'static Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let pool: &'static Pool = Box::leak(Box::new(Pool { waiting: Mutex::new(VecDeque::new()), wake: Condvar::new() }));
        for n in 1..cores() {
            // (If the system won't start one, the others and the caller do the work.)
            let _ = std::thread::Builder::new().name(format!("grave-worker-{n}")).spawn(move || loop {
                let batch = {
                    let mut waiting = pool.waiting.lock().unwrap();
                    loop {
                        // Forget batches with nothing left to start.
                        while waiting.front().is_some_and(|b| b.next.load(Ordering::Relaxed) >= b.count) {
                            waiting.pop_front();
                        }
                        match waiting.front() {
                            Some(b) => break b.clone(),
                            None => waiting = pool.wake.wait(waiting).unwrap(),
                        }
                    }
                };
                batch.work();
            });
        }
        pool
    })
}

/// Do every job, shared between the cores; the results come back in order.
pub fn run<R: Send, F: FnOnce() -> R + Send>(jobs: Vec<F>) -> Vec<R> {
    if jobs.len() <= 1 || cores() == 1 {
        return jobs.into_iter().map(|j| j()).collect();
    }
    type Outcome<R> = Result<R, Box<dyn Any + Send>>;
    let count = jobs.len();
    let jobs: Vec<Mutex<Option<F>>> = jobs.into_iter().map(|j| Mutex::new(Some(j))).collect();
    let results: Vec<Mutex<Option<Outcome<R>>>> = (0..count).map(|_| Mutex::new(None)).collect();
    let job = |n: usize| {
        let f = jobs[n].lock().unwrap().take().unwrap();
        let r = catch_unwind(AssertUnwindSafe(f));
        *results[n].lock().unwrap() = Some(r);
    };
    let short: &(dyn Fn(usize) + Sync) = &job;
    // Safety: only the lifetime is changed; see `Batch`.
    let job: *const (dyn Fn(usize) + Sync) = unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), &'static (dyn Fn(usize) + Sync)>(short) };
    let batch = Arc::new(Batch { next: AtomicUsize::new(0), count, job, finished: Mutex::new(0), done: Condvar::new() });
    let pool = pool();
    pool.waiting.lock().unwrap().push_back(batch.clone());
    for _ in 1..count.min(cores()) {
        pool.wake.notify_one();
    }
    batch.work();
    let mut finished = batch.finished.lock().unwrap();
    while *finished < count {
        finished = batch.done.wait(finished).unwrap();
    }
    drop(finished);
    results
        .into_iter()
        .map(|r| match r.into_inner().unwrap().unwrap() {
            Ok(r) => r,
            Err(panic) => resume_unwind(panic),
        })
        .collect()
}

/// Share `rows` rows between the cores: how many each gets. Small pictures
/// aren't worth splitting, so a share is at least `least` rows.
pub fn share(rows: usize, least: usize) -> usize {
    rows.div_ceil(cores()).max(least).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_back_in_order_even_from_jobs_inside_jobs() {
        for _ in 0..200 {
            let out = run((0..40usize).map(|n| move || run((0..5usize).map(|k| move || n * 10 + k).collect()).into_iter().sum::<usize>()).collect());
            assert_eq!(out, (0..40).map(|n| n * 50 + 10).collect::<Vec<_>>());
        }
    }

    #[test]
    fn many_callers_at_once_and_a_panic_reaches_its_own_caller() {
        std::thread::scope(|s| {
            for t in 0..6usize {
                s.spawn(move || {
                    for r in 0..100usize {
                        let bad = t == 0 && r % 10 == 0;
                        let got = catch_unwind(|| run((0..9usize).map(|n| move || { assert!(!(bad && n == 4), "expected"); n + t }).collect()));
                        match got {
                            Ok(v) => { assert!(!bad); assert_eq!(v, (0..9).map(|n| n + t).collect::<Vec<_>>()); }
                            Err(_) => assert!(bad),
                        }
                    }
                });
            }
        });
    }
}
