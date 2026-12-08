//! Proposals: the notices still waiting for a decision, the date each names, and the move each
//! matching task is offered. Mirrors the phone's `NoticesViewModel`; the reader and the rules
//! are the ported ones. Nothing is applied without the person pressing for it.

use jiff::ToSpan;
use jiff::tz::TimeZone;
use taskrx_core::domain::{
    MoveRefusal, Notice, NoticeResolution, OccurrenceOverride, Plan, ReminderKind, move_refusal,
    with_override,
};
use taskrx_core::notices::{
    DEFAULT_NOTICE_HOUR, Proposal, ReadDate, notice_text, proposals_for, read_notice_date,
};
use taskrx_core::plan::{PlanProposal, plan_proposals};
use taskrx_core::time::{instant_at, local_date};

use crate::data::Data;
use crate::writes::{Refusal, ReminderPatch};

/// How far either side of now the Instances are read that a move's refusal looks at.
const LOOKAROUND_MS: i64 = 400 * 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub proposal: Proposal,
    pub task_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeView {
    pub notice: Notice,
    pub reading: ReadDate,
    pub offers: Vec<Offer>,
    /// Where "New task" puts the task: the date named, else tomorrow, at the time named or 09:00,
    /// never in the past.
    pub new_task_at: i64,
}

pub fn proposals(data: &Data, profile_id: &str, now: i64, zone: &TimeZone) -> Vec<NoticeView> {
    let instances: Vec<_> = data
        .instances_for_profile(profile_id)
        .into_iter()
        .filter(|i| (i.scheduled_time - now).abs() <= LOOKAROUND_MS)
        .cloned()
        .collect();
    let tasks: Vec<_> = data
        .reminders_for_profile(profile_id)
        .into_iter()
        .filter(|r| r.kind == ReminderKind::Task)
        .cloned()
        .collect();
    let mut open: Vec<&Notice> = data
        .notices
        .iter()
        .filter(|n| n.resolution == NoticeResolution::None)
        .collect();
    open.sort_by_key(|n| std::cmp::Reverse(n.received_at));
    open.into_iter()
        .map(|n| {
            let reading = read_notice_date(&notice_text(n), now, zone);
            let offers = proposals_for(n, &tasks, &instances, now, zone)
                .into_iter()
                .map(|p| Offer {
                    task_name: data
                        .reminder(&p.reminder_id)
                        .map_or_else(String::new, |r| r.name.clone()),
                    proposal: p,
                })
                .collect();
            NoticeView {
                new_task_at: new_task_at(&reading, now, zone),
                notice: n.clone(),
                reading,
                offers,
            }
        })
        .collect()
}

fn new_task_at(reading: &ReadDate, now: i64, zone: &TimeZone) -> i64 {
    let (date, hour, minute) = match reading {
        ReadDate::Found { date, time, .. } => (
            *date,
            time.map_or(DEFAULT_NOTICE_HOUR, |t| t.hour()),
            time.map_or(0, |t| t.minute()),
        ),
        ReadDate::Unread(_) => (
            local_date(now, zone)
                .checked_add(1.days())
                .expect("tomorrow is in range"),
            DEFAULT_NOTICE_HOUR,
            0,
        ),
    };
    let at = instant_at(date, hour, minute, 0, 0, zone);
    if at > now {
        at
    } else {
        instant_at(
            date.checked_add(1.days()).expect("a day in range"),
            hour,
            minute,
            0,
            0,
            zone,
        )
    }
}

/// The edit that applies an offer: the moved moment as an override carrying the notice, after
/// the refusal is checked again with the clock as it is now.
pub fn apply_patch(
    data: &Data,
    notice_id: &str,
    proposal: &Proposal,
    now: i64,
) -> Result<ReminderPatch, Refusal> {
    let from = proposal.from.ok_or(Refusal::NotAllowed)?;
    let reminder = data
        .reminder(&proposal.reminder_id)
        .ok_or(Refusal::NotFound)?;
    let at_moment: Vec<_> = data
        .instances
        .iter()
        .filter(|i| i.reminder_id == reminder.id && i.scheduled_time == from)
        .cloned()
        .collect();
    let refusal = if proposal.to <= now {
        Some(MoveRefusal::InThePast)
    } else {
        move_refusal(reminder, from, proposal.to, now, &at_moment)
    };
    if refusal.is_some() {
        return Err(Refusal::NotAllowed);
    }
    Ok(ReminderPatch {
        overrides: Some(with_override(
            &reminder.overrides,
            OccurrenceOverride {
                from,
                to: proposal.to,
                notice_id: Some(notice_id.to_string()),
            },
        )),
        ..ReminderPatch::default()
    })
}

/// User-authored anchored Plan proposals, strictly separate from external `NoticeView`s
/// so ADR 0014's ban on external notices moving medications remains absolute (ADR 0024).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanProposalsGroup {
    pub plan: Plan,
    pub proposals: Vec<PlanProposal>,
}

/// Derives `PlanProposal`s for one anchored `Plan` without mutating any Reminder.
pub fn plan_proposals_for_plan(
    data: &Data,
    plan: &Plan,
    now: i64,
    zone: &TimeZone,
) -> Vec<PlanProposal> {
    let reminders: Vec<_> = data
        .reminders_for_profile(&plan.profile_id)
        .into_iter()
        .cloned()
        .collect();
    let instances: Vec<_> = data
        .instances_for_profile(&plan.profile_id)
        .into_iter()
        .cloned()
        .collect();
    plan_proposals(plan, &reminders, &instances, now, zone)
}

/// Derives `PlanProposal`s for every active anchored `Plan` in `profile_id` without mutating
/// any Reminder.
pub fn plan_proposals_for_profile(
    data: &Data,
    profile_id: &str,
    now: i64,
    zone: &TimeZone,
) -> Vec<PlanProposalsGroup> {
    let reminders: Vec<_> = data
        .reminders_for_profile(profile_id)
        .into_iter()
        .cloned()
        .collect();
    let instances: Vec<_> = data
        .instances_for_profile(profile_id)
        .into_iter()
        .cloned()
        .collect();
    data.active_plans_for_profile(profile_id)
        .into_iter()
        .map(|plan| PlanProposalsGroup {
            proposals: plan_proposals(plan, &reminders, &instances, now, zone),
            plan: plan.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskrx_core::domain::{
        PlanStep, PlanStepAction, PlanStepOffset, Priority, ScheduleTimes, SourceKind,
        TimezonePolicy, default_profile_id,
    };
    use taskrx_core::events::{EventStore, LegacyNotice, LegacyReminder, LegacySnapshot, MasterKey};

    fn at(local: &str) -> i64 {
        format!("{local}[America/New_York]")
            .parse::<jiff::Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn data() -> Data {
        let snapshot = LegacySnapshot {
            reminders: vec![LegacyReminder {
                id: "r1".into(),
                user_id: "u".into(),
                profile_id: default_profile_id(),
                kind: ReminderKind::Task,
                name: "Pick up prescription".into(),
                rxcui: None,
                dosage: None,
                instructions: None,
                schedule: ScheduleTimes::Weekly {
                    days_of_week: vec![5],
                    times: vec!["17:00".into()],
                },
                timezone_policy: TimezonePolicy::default(),
                priority: Priority::Normal,
                tags: Vec::new(),
                pills_remaining: None,
                pills_per_dose: None,
                refill_reminder_days: None,
                caregiver_ids: Vec::new(),
                active: true,
                created_at: 1,
                updated_at: 1,
                pauses: Vec::new(),
                overrides: Vec::new(),
                notice_rules: vec![taskrx_core::domain::NoticeRule {
                    source_kind: SourceKind::Email,
                    source_value: "pharmacy@example.com".into(),
                    terms: Vec::new(),
                }],
            }],
            instances: Vec::new(),
            notices: vec![
                LegacyNotice {
                    id: "n1".into(),
                    user_id: "u".into(),
                    source_kind: SourceKind::Email,
                    source_value: "pharmacy@example.com".into(),
                    title: "Your order is ready".into(),
                    sentence: Some(
                        "Your prescription will be ready on November 25 at 3pm.".into(),
                    ),
                    received_at: at("2026-11-18T08:00"),
                    external_id: None,
                    resolution: NoticeResolution::None,
                    resolved_at: None,
                    created_at: 1,
                    updated_at: 1,
                },
                LegacyNotice {
                    id: "n2".into(),
                    user_id: "u".into(),
                    source_kind: SourceKind::Email,
                    source_value: "other@example.com".into(),
                    title: "Newsletter".into(),
                    sentence: None,
                    received_at: at("2026-11-18T09:00"),
                    external_id: None,
                    resolution: NoticeResolution::None,
                    resolved_at: None,
                    created_at: 1,
                    updated_at: 1,
                },
                LegacyNotice {
                    id: "n3".into(),
                    user_id: "u".into(),
                    source_kind: SourceKind::Email,
                    source_value: "pharmacy@example.com".into(),
                    title: "Old".into(),
                    sentence: None,
                    received_at: 1,
                    external_id: None,
                    resolution: NoticeResolution::Dismissed,
                    resolved_at: Some(1),
                    created_at: 1,
                    updated_at: 1,
                },
            ],
            watch_sources: Vec::new(),
        };
        Data::from_legacy_snapshot(&snapshot, "u", 10).unwrap()
    }

    #[test]
    fn open_notices_newest_first_with_what_their_rules_propose() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let now = at("2026-11-18T10:00");
        let views = proposals(&data(), "self", now, &zone);
        assert_eq!(
            views
                .iter()
                .map(|v| v.notice.id.as_str())
                .collect::<Vec<_>>(),
            vec!["n2", "n1"]
        );
        // No date and no rule: tomorrow at nine, nothing proposed.
        assert!(views[0].offers.is_empty());
        assert_eq!(views[0].new_task_at, at("2026-11-19T09:00"));
        // The pharmacy's notice moves the task's nearest Friday to the date and time it names.
        let offer = &views[1].offers[0];
        assert_eq!(offer.task_name, "Pick up prescription");
        assert_eq!(offer.proposal.to, at("2026-11-25T15:00"));
        assert_eq!(views[1].new_task_at, at("2026-11-25T15:00"));
        assert!(offer.proposal.applies(), "{:?}", offer.proposal);
        let patch = apply_patch(&data(), "n1", &offer.proposal, now).unwrap();
        let overrides = patch.overrides.unwrap();
        assert_eq!(overrides.len(), 1);
        assert_eq!(overrides[0].to, at("2026-11-25T15:00"));
        assert_eq!(overrides[0].notice_id.as_deref(), Some("n1"));
        // Once the moment has passed, the move is refused when pressed.
        assert_eq!(
            apply_patch(&data(), "n1", &offer.proposal, at("2026-11-26T00:00")),
            Err(Refusal::NotAllowed)
        );
    }

    #[test]
    fn proposal_offers_are_scoped_to_the_active_profile_tasks() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let now = at("2026-11-18T10:00");
        let mom_views = proposals(&data(), "mom", now, &zone);
        assert_eq!(mom_views.len(), 2);
        assert!(mom_views.iter().all(|v| v.offers.is_empty()));
    }

    #[test]
    fn plan_proposals_are_separate_from_external_notices_and_keep_adr_0014_guard() {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let now = at("2026-11-18T10:00");
        store
            .import_legacy_snapshot(
                &LegacySnapshot {
                    reminders: vec![LegacyReminder {
                        id: "med1".into(),
                        user_id: "u".into(),
                        profile_id: default_profile_id(),
                        kind: ReminderKind::Medication,
                        name: "Prep solution".into(),
                        rxcui: None,
                        dosage: None,
                        instructions: None,
                        schedule: ScheduleTimes::Daily {
                            times: vec!["08:00".into()],
                        },
                        timezone_policy: TimezonePolicy::default(),
                        priority: Priority::Normal,
                        tags: Vec::new(),
                        pills_remaining: None,
                        pills_per_dose: None,
                        refill_reminder_days: None,
                        caregiver_ids: Vec::new(),
                        active: true,
                        created_at: 1,
                        updated_at: 1,
                        pauses: Vec::new(),
                        overrides: Vec::new(),
                        notice_rules: vec![taskrx_core::domain::NoticeRule {
                            source_kind: SourceKind::Email,
                            source_value: "clinic@example.com".into(),
                            terms: Vec::new(),
                        }],
                    }],
                    notices: vec![LegacyNotice {
                        id: "n_clinic".into(),
                        user_id: "u".into(),
                        source_kind: SourceKind::Email,
                        source_value: "clinic@example.com".into(),
                        title: "Appointment moved".into(),
                        sentence: Some("Your visit is moved to November 25 at 3pm.".into()),
                        received_at: now - 60_000,
                        external_id: None,
                        resolution: NoticeResolution::None,
                        resolved_at: None,
                        created_at: 1,
                        updated_at: 1,
                    }],
                    ..LegacySnapshot::default()
                },
                now,
            )
            .unwrap();
        store
            .upsert_plan(
                &Plan {
                    id: "p1".into(),
                    user_id: "u".into(),
                    profile_id: default_profile_id(),
                    name: "Procedure prep".into(),
                    anchor_at: at("2026-11-25T09:00"),
                    anchor_date: Some("2026-11-25".into()),
                    steps: vec![PlanStep {
                        id: "s1".into(),
                        reminder_id: "med1".into(),
                        offset: PlanStepOffset::CivilDayTime {
                            offset_days: -1,
                            time: "18:00".into(),
                        },
                        action: PlanStepAction::UpdateSchedule,
                        label: Some("Evening before".into()),
                    }],
                    active: true,
                    created_at: now,
                    updated_at: now,
                },
                now,
            )
            .unwrap();

        let data = Data::from_store(&store, "u").unwrap();
        let zone = TimeZone::get("America/New_York").unwrap();

        // External notice NEVER proposes moving the medication (ADR 0014).
        let notice_views = proposals(&data, "self", now, &zone);
        assert_eq!(notice_views.len(), 1);
        assert!(notice_views[0].offers.is_empty());

        // User-authored Plan DOES generate a human-approved PlanProposal for the medication.
        let groups = plan_proposals_for_profile(&data, "self", now, &zone);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].proposals.len(), 1);
        assert!(groups[0].proposals[0].applies());
    }
}
