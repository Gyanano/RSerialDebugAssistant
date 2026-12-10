//! Process-level monotonic clock for cross-channel (UART / WiFi / BLE / CAN) time alignment.

use std::sync::OnceLock;
use std::time::Instant;

fn mono_base() -> &'static Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now)
}

/// Returns nanoseconds elapsed since process-level monotonic epoch.
#[inline]
pub fn mono_now_ns() -> u64 {
    mono_base().elapsed().as_nanos() as u64
}
