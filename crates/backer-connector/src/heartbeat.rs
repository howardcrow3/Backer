//! Lets a long copy show that it is still moving. The agent's stall watchdog (issue 62) only needs to know that
//! bytes are still flowing, so each copy or read-back loop calls [`beat`] per chunk. The clock is installed per
//! thread by whoever runs the backup; with none installed, [`beat`] does nothing.
use std::cell::RefCell;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

thread_local! {
    static CLOCK: RefCell<Option<Arc<AtomicI64>>> = const { RefCell::new(None) };
}

/// Seconds since 1970, as the agent's scheduler counts them.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Sets (or with `None`, clears) the clock that [`beat`] updates on this thread.
pub fn install(clock: Option<Arc<AtomicI64>>) {
    CLOCK.with(|c| *c.borrow_mut() = clock);
}

/// Records that data moved just now.
pub fn beat() {
    CLOCK.with(|c| {
        if let Some(clock) = &*c.borrow() {
            clock.store(now_secs(), Ordering::Relaxed);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_updates_only_the_clock_installed_on_this_thread() {
        let clock = Arc::new(AtomicI64::new(0));
        beat(); // nothing installed: no effect, no panic
        install(Some(clock.clone()));
        beat();
        assert!(clock.load(Ordering::Relaxed) >= now_secs() - 1);
        let other = Arc::new(AtomicI64::new(0));
        let o = other.clone();
        std::thread::spawn(move || {
            let _ = &o;
            beat(); // this thread has no clock
        })
        .join()
        .unwrap();
        assert_eq!(other.load(Ordering::Relaxed), 0);
        install(None);
        clock.store(0, Ordering::Relaxed);
        beat();
        assert_eq!(clock.load(Ordering::Relaxed), 0);
    }
}
