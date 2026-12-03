//! Explicit lifecycle of one sync-queue entry. Kotlin: `core/sync/QueueLifecycle.kt`.

use super::policy::{backoff_millis, is_dead_letter_due};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum QueuePhase {
    Waiting,
    DeadLettered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum QueueFailureOutcome {
    Retry { attempts: i32, pause_ms: i64 },
    DeadLetter { attempts: i32, pause_ms: i64 },
}

impl QueueFailureOutcome {
    pub fn attempts(&self) -> i32 {
        match self {
            Self::Retry { attempts, .. } | Self::DeadLetter { attempts, .. } => *attempts,
        }
    }

    pub fn pause_ms(&self) -> i64 {
        match self {
            Self::Retry { pause_ms, .. } | Self::DeadLetter { pause_ms, .. } => *pause_ms,
        }
    }
}

pub fn queue_phase(dead_letter: bool) -> QueuePhase {
    if dead_letter {
        QueuePhase::DeadLettered
    } else {
        QueuePhase::Waiting
    }
}

pub fn after_failure(attempts_before: i32) -> QueueFailureOutcome {
    let attempts = attempts_before + 1;
    let pause_ms = backoff_millis(attempts);
    if is_dead_letter_due(attempts_before) {
        QueueFailureOutcome::DeadLetter { attempts, pause_ms }
    } else {
        QueueFailureOutcome::Retry { attempts, pause_ms }
    }
}
