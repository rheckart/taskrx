//! User-declared spacing rules between Reminders in one Profile (ADR 0024).
//!
//! Strictly user-declared gap arithmetic: TaskRx performs zero clinical adjudication, carries no
//! drug-interaction database, and emits no medical safety claims.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::domain::{
    InstanceStatus, Reminder, ReminderInstance, SpacingRule, normalize_profile_id,
};

const MINUTE_MS: i64 = 60_000;

/// One active user-declared spacing wait on a target Reminder caused by a spaced partner's
/// recent Completed Instance.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpacingWait {
    pub rule_id: String,
    pub partner_reminder_id: String,
    pub min_gap_minutes: i32,
    pub label: Option<String>,
    pub partner_completed_at: i64,
    pub ready_at: i64,
}

/// Evaluation of all active Spacing Rules for one Reminder at `now` (ADR 0024).
/// Reports purely the arithmetic of user-declared gaps; never a clinical safety verdict.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpacingStatus {
    pub reminder_id: String,
    pub profile_id: String,
    /// Latest `ready_at` across all active waits (`None` when no declared gap is currently active).
    pub ready_at: Option<i64>,
    /// Active waits (`now < ready_at`), ordered latest `ready_at` first, then `rule_id`.
    pub active_waits: Vec<SpacingWait>,
}

impl SpacingStatus {
    /// Whether at least one user-declared spacing gap is still active at `now`.
    pub fn is_waiting(&self, now: i64) -> bool {
        self.ready_at.is_some_and(|r| now < r)
    }
}

/// Computes deterministic per-profile batch-group labels (`"g1"`, `"g2"`, …) for Reminders that
/// must be split apart because of active `SpacingRule`s.
///
/// Within each normalized `profile_id`, active rules form an undirected conflict graph whose
/// vertices are colored greedily in sorted `reminder_id` order:
/// - Color `0` (and any Reminder with no active spacing rules) uses the default group (`None` /
///   omitted from the returned map).
/// - Color `k >= 1` maps to `Some("g{k}")`.
///
/// Guarantees that any two Reminders connected by an active `SpacingRule` in the same Profile
/// receive distinct batch groups, deterministically and independently of which subset of
/// notifications or timeline rows is currently visible.
pub fn batch_group_map(rules: &[SpacingRule]) -> HashMap<(String, String), String> {
    let mut graphs: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for rule in rules {
        if !rule.active || rule.min_gap_minutes <= 0 {
            continue;
        }
        let a = rule.reminder_a_id.trim();
        let b = rule.reminder_b_id.trim();
        if a.is_empty() || b.is_empty() || a == b {
            continue;
        }
        let profile = normalize_profile_id(Some(&rule.profile_id));
        let adj = graphs.entry(profile).or_default();
        adj.entry(a.to_string()).or_default().insert(b.to_string());
        adj.entry(b.to_string()).or_default().insert(a.to_string());
    }

    let mut out = HashMap::new();
    for (profile, adj) in graphs {
        let mut colors: HashMap<&str, usize> = HashMap::with_capacity(adj.len());
        for (node, neighbors) in &adj {
            let used: HashSet<usize> = neighbors
                .iter()
                .filter_map(|n| colors.get(n.as_str()).copied())
                .collect();
            let mut color = 0usize;
            while used.contains(&color) {
                color += 1;
            }
            colors.insert(node.as_str(), color);
            if color > 0 {
                out.insert((profile.clone(), node.clone()), format!("g{color}"));
            }
        }
    }
    out
}

/// Deterministic batch group for one `(profile_id, reminder_id)` under `rules`.
/// Returns `None` for the default group (color `0` or no active spacing rules).
pub fn batch_group_for_reminder(
    profile_id: &str,
    reminder_id: &str,
    rules: &[SpacingRule],
) -> Option<String> {
    let target_profile = normalize_profile_id(Some(profile_id));
    let target_id = reminder_id.trim();
    if target_id.is_empty() {
        return None;
    }
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for rule in rules {
        if !rule.active || rule.min_gap_minutes <= 0 {
            continue;
        }
        if normalize_profile_id(Some(&rule.profile_id)) != target_profile {
            continue;
        }
        let a = rule.reminder_a_id.trim();
        let b = rule.reminder_b_id.trim();
        if a.is_empty() || b.is_empty() || a == b {
            continue;
        }
        adj.entry(a.to_string()).or_default().insert(b.to_string());
        adj.entry(b.to_string()).or_default().insert(a.to_string());
    }
    if !adj.contains_key(target_id) {
        return None;
    }
    let mut colors: HashMap<&str, usize> = HashMap::with_capacity(adj.len());
    for (node, neighbors) in &adj {
        let used: HashSet<usize> = neighbors
            .iter()
            .filter_map(|n| colors.get(n.as_str()).copied())
            .collect();
        let mut color = 0usize;
        while used.contains(&color) {
            color += 1;
        }
        if node.as_str() == target_id {
            return (color > 0).then(|| format!("g{color}"));
        }
        colors.insert(node.as_str(), color);
    }
    None
}

/// Pure read helper computing from Completed Instances whether any recently taken spaced partner
/// still leaves `reminder_id` inside `min_gap_minutes` at `now` (ADR 0024).
///
/// Mirrors `as_needed_status` (ADR 0010):
/// - Reads only `InstanceStatus::Completed` instances with `completed_at <= now`.
/// - Boundary semantics: waiting iff `now < partner_completed_at + min_gap_minutes * 60_000`.
/// - Strictly scoped to `profile_id` and active rules with `min_gap_minutes > 0`.
pub fn spacing_status(
    reminder_id: &str,
    profile_id: &str,
    rules: &[SpacingRule],
    instances: &[ReminderInstance],
    now: i64,
) -> SpacingStatus {
    let target_profile = normalize_profile_id(Some(profile_id));
    let target_id = reminder_id.trim();
    if target_id.is_empty() {
        return SpacingStatus {
            reminder_id: String::new(),
            profile_id: target_profile,
            ready_at: None,
            active_waits: Vec::new(),
        };
    }

    let mut latest_completed_by_reminder: HashMap<&str, i64> = HashMap::new();
    for inst in instances {
        if inst.status != InstanceStatus::Completed {
            continue;
        }
        let Some(done_at) = inst.completed_at else {
            continue;
        };
        if done_at > now {
            continue;
        }
        latest_completed_by_reminder
            .entry(inst.reminder_id.as_str())
            .and_modify(|prev| *prev = (*prev).max(done_at))
            .or_insert(done_at);
    }

    let mut active_waits = Vec::new();
    for rule in rules {
        if !rule.active || rule.min_gap_minutes <= 0 {
            continue;
        }
        if normalize_profile_id(Some(&rule.profile_id)) != target_profile {
            continue;
        }
        let a = rule.reminder_a_id.trim();
        let b = rule.reminder_b_id.trim();
        if a.is_empty() || b.is_empty() || a == b {
            continue;
        }
        let partner_id = if a == target_id {
            b
        } else if b == target_id {
            a
        } else {
            continue;
        };
        let Some(&partner_completed_at) = latest_completed_by_reminder.get(partner_id) else {
            continue;
        };
        let gap_ms = i64::from(rule.min_gap_minutes).saturating_mul(MINUTE_MS);
        let ready_at = partner_completed_at.saturating_add(gap_ms);
        if now < ready_at {
            active_waits.push(SpacingWait {
                rule_id: rule.id.clone(),
                partner_reminder_id: partner_id.to_string(),
                min_gap_minutes: rule.min_gap_minutes,
                label: rule.label.clone(),
                partner_completed_at,
                ready_at,
            });
        }
    }

    active_waits.sort_by(|a, b| {
        b.ready_at
            .cmp(&a.ready_at)
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });
    let ready_at = active_waits.first().map(|w| w.ready_at);

    SpacingStatus {
        reminder_id: target_id.to_string(),
        profile_id: target_profile,
        ready_at,
        active_waits,
    }
}

/// Evaluates `spacing_status` for every active Reminder in `profile_id` and returns those
/// currently waiting on at least one active Spacing Rule, ordered by `(ready_at DESC, reminder_id ASC)`.
pub fn spacing_statuses_for_profile(
    reminders: &[Reminder],
    profile_id: &str,
    rules: &[SpacingRule],
    instances: &[ReminderInstance],
    now: i64,
) -> Vec<SpacingStatus> {
    let target_profile = normalize_profile_id(Some(profile_id));
    let mut out: Vec<SpacingStatus> = reminders
        .iter()
        .filter(|r| r.active && normalize_profile_id(Some(&r.profile_id)) == target_profile)
        .map(|r| spacing_status(&r.id, &target_profile, rules, instances, now))
        .filter(|s| s.is_waiting(now))
        .collect();
    out.sort_by(|a, b| {
        b.ready_at
            .cmp(&a.ready_at)
            .then_with(|| a.reminder_id.cmp(&b.reminder_id))
    });
    out
}
