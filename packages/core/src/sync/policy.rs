//! Push worker retry policy. Kotlin: `core/sync/Policy.kt`.

pub const MAX_ATTEMPTS: i32 = 5;
pub const BACKOFF_BASE_MS: i64 = 1_000;
pub const BACKOFF_MAX_MS: i64 = 30_000;

pub fn backoff_millis(attempts: i32) -> i64 {
    let exponent = (attempts - 1).clamp(0, 20) as u32;
    (BACKOFF_BASE_MS << exponent).min(BACKOFF_MAX_MS)
}

pub fn is_dead_letter_due(attempts_before: i32) -> bool {
    attempts_before + 1 >= MAX_ATTEMPTS
}
