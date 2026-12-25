//! Cooperative cancellation and memory-bounded evaluation cache for expensive 3D geometry ops.

use crate::{curve::Curve, polygon::Cage};
use anyhow::{Result, bail};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

/// Hard memory ceiling (16 MiB) for cached evaluated curve sweeps across the process.
pub const MAX_EVAL_CACHE_BYTES: usize = 16 * 1024 * 1024;

thread_local! {
    static CANCEL_FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

struct CancelReset(Option<Arc<AtomicBool>>);
impl Drop for CancelReset {
    fn drop(&mut self) {
        CANCEL_FLAG.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}

/// Run a geometry evaluation closure with a cooperative cancellation flag bound to the current thread.
pub fn with_cancel_flag<T>(flag: Arc<AtomicBool>, f: impl FnOnce() -> T) -> T {
    let prev = CANCEL_FLAG.with(|slot| slot.borrow_mut().replace(flag));
    let _guard = CancelReset(prev);
    f()
}

/// Check if the active background geometry job has been cancelled.
#[inline]
pub fn check_cancelled() -> Result<()> {
    let cancelled = CANCEL_FLAG.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    });
    if cancelled {
        bail!("几何计算已取消");
    }
    Ok(())
}

struct SweepEntry {
    key: Curve,
    cage: Cage,
    bytes: usize,
}

#[derive(Default)]
struct SweepCache {
    entries: VecDeque<SweepEntry>,
    total_bytes: usize,
}

fn cache_lock() -> &'static Mutex<SweepCache> {
    static CACHE: OnceLock<Mutex<SweepCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SweepCache::default()))
}

fn cage_bytes(c: &Cage) -> usize {
    c.positions.len() * 12
        + c.faces.iter().map(|f| f.len() * 8 + 24).sum::<usize>()
        + c.uv.iter().map(|u| u.len() * 8 + 24).sum::<usize>()
        + c.creases.len() * 16
}

/// Sweep a Bézier curve with a process-wide 16 MiB bounded cache.
pub fn cached_sweep(curve: &Curve) -> Result<Cage> {
    check_cancelled()?;
    if let Ok(mut guard) = cache_lock().lock()
        && let Some(pos) = guard.entries.iter().position(|e| &e.key == curve)
    {
        let entry = guard.entries.remove(pos).unwrap();
        let cage = entry.cage.clone();
        guard.entries.push_back(entry);
        return Ok(cage);
    }
    let cage = curve.sweep()?;
    check_cancelled()?;
    let bytes = cage_bytes(&cage);
    if bytes <= MAX_EVAL_CACHE_BYTES / 2
        && let Ok(mut guard) = cache_lock().lock()
    {
        if let Some(pos) = guard.entries.iter().position(|e| &e.key == curve) {
            if let Some(old) = guard.entries.remove(pos) {
                guard.total_bytes = guard.total_bytes.saturating_sub(old.bytes);
            }
        }
        while guard.total_bytes + bytes > MAX_EVAL_CACHE_BYTES {
            if let Some(evicted) = guard.entries.pop_front() {
                guard.total_bytes = guard.total_bytes.saturating_sub(evicted.bytes);
            } else {
                break;
            }
        }
        guard.total_bytes += bytes;
        guard.entries.push_back(SweepEntry {
            key: curve.clone(),
            cage: cage.clone(),
            bytes,
        });
    }
    Ok(cage)
}

pub fn eval_cache_stats() -> (usize, usize) {
    cache_lock()
        .lock()
        .map(|g| (g.entries.len(), g.total_bytes))
        .unwrap_or((0, 0))
}

#[cfg(test)]
pub fn clear_eval_cache() {
    if let Ok(mut g) = cache_lock().lock() {
        g.entries.clear();
        g.total_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooperative_cancel_flag_aborts_curve_and_subdivision() {
        let flag = Arc::new(AtomicBool::new(true));
        let err = with_cancel_flag(flag.clone(), || {
            let curve = Curve::default();
            curve.sweep()
        })
        .unwrap_err();
        assert!(err.to_string().contains("已取消"), "{err}");

        // Cleared flag succeeds normally after guard drops
        let ok = Curve::default().sweep();
        assert!(ok.is_ok());
    }

    #[test]
    fn sweep_cache_reuses_entries_and_respects_memory_cap() {
        clear_eval_cache();
        let c = Curve::default();
        let first = cached_sweep(&c).unwrap();
        let (n1, b1) = eval_cache_stats();
        assert_eq!(n1, 1);
        assert!(b1 > 0 && b1 <= MAX_EVAL_CACHE_BYTES);
        let second = cached_sweep(&c).unwrap();
        assert_eq!(first, second);
        let (n2, b2) = eval_cache_stats();
        assert_eq!((n1, b1), (n2, b2));
    }
}
