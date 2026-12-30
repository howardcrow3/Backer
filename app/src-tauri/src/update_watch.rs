//! When to check for a new version on its own. The checks run in the tray app, not in the window's script: the window
//! is hidden most of the time (it starts hidden at login and closing it only hides it), a hidden web view's timers are
//! slowed or paused, and the window used to check at most every 6 hours and give up silently on a failed check. So a
//! release could go unnoticed for many hours, or days on a laptop that sleeps often.
//! Pure logic (no Tauri types) so it can be tested on its own.
use std::time::{Duration, SystemTime};

/// First check this long after start, once the network is likely up after a login.
pub const FIRST: Duration = Duration::from_secs(20);
/// How often to wake up and ask whether a check is due. Wall-clock time is compared, so a computer that slept through
/// a whole interval checks within this long of waking (a sleeping computer's monotonic clock may not move).
pub const TICK: Duration = Duration::from_secs(5 * 60);
/// After a check that worked.
pub const EVERY: Duration = Duration::from_secs(4 * 3600);
/// After a check that failed (no network yet, server unreachable).
pub const RETRY: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Default, Clone, Copy)]
pub struct Schedule {
    last_try: Option<SystemTime>,
    last_failed: bool,
}

impl Schedule {
    pub fn due(&self, now: SystemTime) -> bool {
        let Some(last) = self.last_try else { return true };
        let wait = if self.last_failed { RETRY } else { EVERY };
        // A clock set back since the last check reads as "due", so a wrong clock never stops the checks.
        now.duration_since(last).map(|d| d >= wait).unwrap_or(true)
    }
    pub fn record(&mut self, now: SystemTime, ok: bool) {
        self.last_try = Some(now);
        self.last_failed = !ok;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const H: u64 = 3600;
    fn t(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + secs)
    }

    #[test]
    fn checks_straight_away_at_start() {
        assert!(Schedule::default().due(t(0)));
    }

    #[test]
    fn waits_four_hours_after_a_good_check() {
        let mut s = Schedule::default();
        s.record(t(0), true);
        assert!(!s.due(t(H)));
        assert!(!s.due(t(4 * H - 1)));
        assert!(s.due(t(4 * H)));
    }

    #[test]
    fn retries_soon_after_a_failed_check() {
        let mut s = Schedule::default();
        s.record(t(0), false);
        assert!(!s.due(t(14 * 60)));
        assert!(s.due(t(15 * 60)));
        s.record(t(15 * 60), true);
        assert!(!s.due(t(30 * 60)));
    }

    #[test]
    fn a_computer_that_slept_checks_on_waking() {
        let mut s = Schedule::default();
        s.record(t(0), true);
        assert!(s.due(t(3 * 24 * H)));
    }

    #[test]
    fn a_clock_set_back_does_not_stop_checks() {
        let mut s = Schedule::default();
        s.record(t(10 * H), true);
        assert!(s.due(t(0)));
    }

    #[test]
    fn ticks_are_short_enough_to_catch_a_release_the_same_day() {
        assert!(TICK < RETRY && RETRY < EVERY && EVERY <= Duration::from_secs(6 * H));
    }
}
