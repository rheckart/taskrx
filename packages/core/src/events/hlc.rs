//! Hybrid Logical Clock (HLC) timestamps and deterministic causal ordering.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use super::EventError;

/// A Hybrid Logical Clock timestamp with lexicographical total order `(wall_ms, counter, device_id)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hlc {
    pub wall_ms: i64,
    pub counter: u32,
    pub device_id: String,
}

impl Ord for Hlc {
    fn cmp(&self, other: &Self) -> Ordering {
        self.wall_ms
            .cmp(&other.wall_ms)
            .then_with(|| self.counter.cmp(&other.counter))
            .then_with(|| self.device_id.cmp(&other.device_id))
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Per-replica Hybrid Logical Clock state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlcClock {
    device_id: String,
    last: Option<(i64, u32)>,
}

fn next_counter_step(wall_ms: i64, counter: u32) -> (i64, u32) {
    match counter.checked_add(1) {
        Some(next) => (wall_ms, next),
        None => (wall_ms.saturating_add(1), 0),
    }
}

impl HlcClock {
    /// Creates a fresh clock for `device_id`.
    pub fn new(device_id: impl Into<String>) -> Result<Self, EventError> {
        Self::from_state(device_id, None)
    }

    /// Restores a clock from persisted `(wall_ms, counter)` high-water mark.
    pub fn from_state(
        device_id: impl Into<String>,
        last: Option<(i64, u32)>,
    ) -> Result<Self, EventError> {
        let device_id = device_id.into();
        if device_id.trim().is_empty() {
            return Err(EventError::InvalidArgument(
                "HLC device_id must not be empty".to_string(),
            ));
        }
        Ok(Self { device_id, last })
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn last_state(&self) -> Option<(i64, u32)> {
        self.last
    }

    /// Advances the clock for a local event at wall clock `now_ms`.
    pub fn tick(&mut self, now_ms: i64) -> Hlc {
        let (wall_ms, counter) = match self.last {
            Some((last_wall, last_counter)) => {
                if now_ms > last_wall {
                    (now_ms, 0)
                } else {
                    next_counter_step(last_wall, last_counter)
                }
            }
            None => (now_ms, 0),
        };
        self.last = Some((wall_ms, counter));
        Hlc {
            wall_ms,
            counter,
            device_id: self.device_id.clone(),
        }
    }

    /// Advances the local clock upon receiving `remote` at physical time `now_ms`.
    pub fn receive(&mut self, remote: &Hlc, now_ms: i64) -> Hlc {
        let (rw, rc) = (remote.wall_ms, remote.counter);
        let (wall_ms, counter) = match self.last {
            Some((lw, lc)) => {
                let max_wall = now_ms.max(lw).max(rw);
                if max_wall == lw && max_wall == rw {
                    next_counter_step(max_wall, lc.max(rc))
                } else if max_wall == lw {
                    next_counter_step(max_wall, lc)
                } else if max_wall == rw {
                    next_counter_step(max_wall, rc)
                } else {
                    (max_wall, 0)
                }
            }
            None => {
                let max_wall = now_ms.max(rw);
                if max_wall == rw {
                    next_counter_step(max_wall, rc)
                } else {
                    (max_wall, 0)
                }
            }
        };
        self.last = Some((wall_ms, counter));
        Hlc {
            wall_ms,
            counter,
            device_id: self.device_id.clone(),
        }
    }

    /// Ensures the persisted high-water mark is at least `(remote.wall_ms, remote.counter)`
    /// so any subsequent `tick` is strictly greater than `remote`.
    pub fn observe(&mut self, remote: &Hlc) {
        self.last = match self.last {
            Some((lw, lc)) => {
                if remote.wall_ms > lw {
                    Some((remote.wall_ms, remote.counter))
                } else if remote.wall_ms == lw && remote.counter > lc {
                    Some((lw, remote.counter))
                } else {
                    Some((lw, lc))
                }
            }
            None => Some((remote.wall_ms, remote.counter)),
        };
    }
}
