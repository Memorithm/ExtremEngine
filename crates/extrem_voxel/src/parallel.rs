//! Order-preserving work splitting over scoped threads.

use std::num::NonZeroUsize;
use std::thread;

/// Resolves a worker count: `0` means one per available core.
pub fn worker_count(requested: usize) -> usize {
    if requested == 0 {
        thread::available_parallelism().map_or(1, NonZeroUsize::get)
    } else {
        requested
    }
}

/// Applies `f` to every item on up to `workers` threads. Results keep the input order,
/// so the outcome never depends on scheduling.
pub fn parallel_map<T, R, F>(items: &[T], workers: usize, f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    let workers = worker_count(workers).min(items.len());
    if workers <= 1 {
        return items.iter().map(&f).collect();
    }
    let chunk = items.len().div_ceil(workers);
    let f = &f;
    thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|part| scope.spawn(move || part.iter().map(f).collect::<Vec<R>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| match handle.join() {
                Ok(results) => results,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_for_any_worker_count() {
        let items: Vec<u32> = (0..103).collect();
        let serial = parallel_map(&items, 1, |v| v * 3);
        for workers in [0, 2, 3, 8, 200] {
            assert_eq!(parallel_map(&items, workers, |v| v * 3), serial);
        }
        assert!(parallel_map(&[] as &[u32], 4, |v| *v).is_empty());
    }
}
