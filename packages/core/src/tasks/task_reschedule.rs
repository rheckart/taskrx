//! Planning how a task occurrence is rescheduled to a chosen instant.
//! Kotlin: `core/tasks/TaskReschedule.kt`.

use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ToSpan};

use crate::domain::{
    InstanceStatus, Reminder, ReminderInstance, ReminderKind, ScheduleTimes, is_paused_at,
    move_refusal_with_grace,
};
use crate::time::local_date;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TaskReschedulePlan {
    MoveOverride { from: i64, to: i64 },
    RescheduleOnce { to: i64 },
    DeferInstance { scheduled_time: i64, until: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TaskRescheduleRefusal {
    NotATask,
    AlreadyAnswered,
    Unchanged,
    InThePast,
    NotAfter,
    InAPause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TaskRescheduleOutcome {
    Allowed { plan: TaskReschedulePlan },
    Refused { reason: TaskRescheduleRefusal },
}

pub fn plan_task_reschedule(
    reminder: &Reminder,
    scheduled_time: i64,
    target: i64,
    now: i64,
    instances: &[ReminderInstance],
    grace_period_ms: i64,
) -> TaskRescheduleOutcome {
    if reminder.kind != ReminderKind::Task {
        return TaskRescheduleOutcome::Refused {
            reason: TaskRescheduleRefusal::NotATask,
        };
    }
    if instances
        .iter()
        .any(|i| matches!(i.status, InstanceStatus::Completed | InstanceStatus::Skipped))
    {
        return TaskRescheduleOutcome::Refused {
            reason: TaskRescheduleRefusal::AlreadyAnswered,
        };
    }
    let current_moment = instances
        .iter()
        .find(|i| i.status == InstanceStatus::Snoozed)
        .and_then(|i| i.snoozed_until)
        .unwrap_or(scheduled_time);
    if target == current_moment {
        return TaskRescheduleOutcome::Refused {
            reason: TaskRescheduleRefusal::Unchanged,
        };
    }
    if target <= now {
        return TaskRescheduleOutcome::Refused {
            reason: TaskRescheduleRefusal::InThePast,
        };
    }
    if is_paused_at(&reminder.pauses, target) {
        return TaskRescheduleOutcome::Refused {
            reason: TaskRescheduleRefusal::InAPause,
        };
    }

    let base_from = reminder
        .overrides
        .iter()
        .find(|o| o.to == scheduled_time)
        .map_or(scheduled_time, |o| o.from);
    if move_refusal_with_grace(reminder, base_from, target, now, instances, grace_period_ms)
        .is_none()
    {
        return TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::MoveOverride {
                from: base_from,
                to: target,
            },
        };
    }
    if matches!(reminder.schedule, ScheduleTimes::Once { .. })
        && instances.is_empty()
        && target < base_from
    {
        return TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::RescheduleOnce { to: target },
        };
    }
    if target < scheduled_time {
        return TaskRescheduleOutcome::Refused {
            reason: TaskRescheduleRefusal::NotAfter,
        };
    }
    TaskRescheduleOutcome::Allowed {
        plan: TaskReschedulePlan::DeferInstance {
            scheduled_time,
            until: target,
        },
    }
}

/// Tomorrow's local date (relative to `now` in `tz`) at the wall-clock time of `reference_moment`.
pub fn tomorrow_at_same_time(reference_moment: i64, now: i64, tz: &TimeZone) -> i64 {
    let tomorrow = local_date(now, tz)
        .checked_add(1.days())
        .expect("a day in range");
    let time = Timestamp::from_millisecond(reference_moment)
        .expect("a moment in range")
        .to_zoned(tz.clone())
        .time();
    tomorrow
        .to_datetime(time)
        .to_zoned(tz.clone())
        .expect("a datetime in range")
        .timestamp()
        .as_millisecond()
}

/// The local calendar date `days` after `reference_moment` in `tz`, at the same wall-clock time.
pub fn plus_days_at_same_time(reference_moment: i64, days: i64, tz: &TimeZone) -> i64 {
    let dt = Timestamp::from_millisecond(reference_moment)
        .expect("a moment in range")
        .to_zoned(tz.clone());
    let date = dt
        .date()
        .checked_add(Span::new().days(days))
        .expect("a day in range");
    date.to_datetime(dt.time())
        .to_zoned(tz.clone())
        .expect("a datetime in range")
        .timestamp()
        .as_millisecond()
}
