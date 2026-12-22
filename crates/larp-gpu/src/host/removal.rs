//! Keeps the title's watchdog fed while a lost device is being reported.
//!
//! On a removal, Direct3D writes a Windows error report, and
//! `GetDeviceRemovedReason` does not return meanwhile (up to 27 s in #4811).
//! No frame begins in that time, so the title's 30 s watchdog could end the
//! run first (#5179): with no removal line and no DRED data, and shown by the
//! launcher as a title hang.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Device;

/// How long one query or report is fed for. A driver that has not answered
/// by then is left to the title's watchdog.
const FEED_MOST: Duration = Duration::from_secs(60);

/// The calls under way. A slot holds when its call began, in milliseconds
/// on [`now`]'s clock plus one; 0 is free.
struct Calls([AtomicU64; 16]);

static CALLS: Calls = Calls([const { AtomicU64::new(0) }; 16]);

fn now() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64
}

/// A call under way, until dropped.
pub(crate) struct Call<'a>(Option<&'a AtomicU64>);

impl Drop for Call<'_> {
    fn drop(&mut self) {
        if let Some(slot) = self.0 {
            slot.store(0, Ordering::Release);
        }
    }
}

impl Calls {
    /// Takes no lock: a failing thread may hold any. With every slot taken
    /// the call is not noted, and the others keep the watchdog fed.
    fn begin(&self, now: u64) -> Call<'_> {
        Call(self.0.iter().find(|slot| {
            slot.compare_exchange(0, now + 1, Ordering::AcqRel, Ordering::Relaxed).is_ok()
        }))
    }

    fn needs_watchdog(&self, now: u64) -> bool {
        self.0.iter().any(|slot| match slot.load(Ordering::Acquire) {
            0 => false,
            began => now.saturating_sub(began - 1) < FEED_MOST.as_millis() as u64,
        })
    }
}

/// Notes a removal query or a failure report under way, until dropped.
pub(crate) fn reporting() -> Call<'static> {
    CALLS.begin(now())
}

/// `GetDeviceRemovedReason`, noted while it runs.
pub(super) fn reason(device: &ID3D12Device) -> windows::core::Result<()> {
    let _call = reporting();
    // SAFETY: a plain query on a live device.
    unsafe { device.GetDeviceRemovedReason() }
}

/// Whether the title's watchdog must be fed for a removal being reported
/// (`crate::pipeline::make`'s feeder).
pub(crate) fn needs_watchdog() -> bool {
    CALLS.needs_watchdog(now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Calls {
        Calls([const { AtomicU64::new(0) }; 16])
    }

    #[test]
    fn a_slow_query_is_fed_past_the_title_watchdog_but_not_forever() {
        let calls = none();
        assert!(!calls.needs_watchdog(0));
        let call = calls.begin(5_000);
        // The 27 s query of #4811, and the title's own 30 s.
        for s in [0, 27, 30, 59] {
            assert!(calls.needs_watchdog(5_000 + s * 1000), "{s} s");
        }
        assert!(!calls.needs_watchdog(65_000));
        drop(call);
        assert!(!calls.needs_watchdog(5_000));
    }

    #[test]
    fn a_stuck_call_does_not_hide_the_report_that_follows() {
        let calls = none();
        let stuck = calls.begin(0);
        let report = calls.begin(61_000);
        assert!(calls.needs_watchdog(62_000));
        drop(report);
        assert!(!calls.needs_watchdog(62_000));
        drop(stuck);
    }

    #[test]
    fn calls_past_the_last_slot_are_harmless() {
        let calls = none();
        let held: Vec<_> = (0..20).map(|_| calls.begin(0)).collect();
        assert!(calls.needs_watchdog(1));
        drop(held);
        assert!(!calls.needs_watchdog(1));
    }
}
