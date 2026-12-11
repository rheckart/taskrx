//! Pure, deterministic CRDT projection over `(Hlc, event_id, DomainEvent)`.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::domain::{
    DEFAULT_PROFILE_ID, DEFAULT_PROFILE_NAME, InstanceStatus, Notice, NoticeResolution, NoticeRule,
    OccurrenceOverride, PauseWindow, Plan, PlanStep, Priority, Profile, Reminder, ReminderInstance,
    ReminderKind, ScheduleTimes, SourceKind, SpacingRule, TimezonePolicy, WatchedSource,
    normalize_profile_id,
};
use crate::refill::DEFAULT_PILLS_PER_DOSE;
use crate::refill::supply::clean_non_negative_supply;
use crate::template::Template;

use super::hlc::Hlc;
use super::model::{DomainEvent, PatchField, ReminderEventPatch};

/// Strictly totally ordered event identity `(hlc, event_id)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventKey {
    pub hlc: Hlc,
    pub event_id: String,
}

impl EventKey {
    pub fn new(hlc: Hlc, event_id: impl Into<String>) -> Self {
        Self {
            hlc,
            event_id: event_id.into(),
        }
    }
}

#[derive(Debug, Clone)]
struct LwwReg<T> {
    key: EventKey,
    value: T,
}

impl<T> LwwReg<T> {
    fn new(key: EventKey, value: T) -> Self {
        Self { key, value }
    }
}

fn lww_set<T>(slot: &mut Option<LwwReg<T>>, key: &EventKey, value: T) {
    match slot {
        Some(existing) if &existing.key >= key => {}
        _ => *slot = Some(LwwReg::new(key.clone(), value)),
    }
}

fn lww_patch<T>(slot: &mut Option<LwwReg<Option<T>>>, key: &EventKey, patch: PatchField<T>) {
    match patch {
        PatchField::Unchanged => {}
        PatchField::Set(v) => lww_set(slot, key, Some(v)),
        PatchField::Clear => lww_set(slot, key, None),
    }
}

#[derive(Debug, Clone)]
struct ReminderCreatedMeta {
    user_id: String,
    profile_id: String,
    kind: ReminderKind,
    min_created_at: i64,
    earliest_key: EventKey,
}

#[derive(Debug, Clone, Default)]
struct ReminderAcc {
    created: Option<ReminderCreatedMeta>,
    name: Option<LwwReg<String>>,
    rxcui: Option<LwwReg<Option<String>>>,
    dosage: Option<LwwReg<Option<String>>>,
    instructions: Option<LwwReg<Option<String>>>,
    schedule: Option<LwwReg<ScheduleTimes>>,
    timezone_policy: Option<LwwReg<TimezonePolicy>>,
    priority: Option<LwwReg<Priority>>,
    tags: Option<LwwReg<Vec<String>>>,
    pills_per_dose: Option<LwwReg<Option<f64>>>,
    refill_reminder_days: Option<LwwReg<Option<i32>>>,
    caregiver_ids: Option<LwwReg<Vec<String>>>,
    active: Option<LwwReg<bool>>,
    pauses: Option<LwwReg<Vec<PauseWindow>>>,
    overrides: Option<LwwReg<Vec<OccurrenceOverride>>>,
    notice_rules: Option<LwwReg<Vec<NoticeRule>>>,
    supply_anchor: Option<LwwReg<Option<f64>>>,
    max_updated_at: Option<i64>,
}

impl ReminderAcc {
    fn bump_updated_at(&mut self, updated_at: i64) {
        self.max_updated_at = Some(match self.max_updated_at {
            Some(prev) => prev.max(updated_at),
            None => updated_at,
        });
    }
}

#[derive(Debug, Clone)]
struct AnswerRecord {
    reminder_id: String,
    user_id: String,
    reminder_kind: ReminderKind,
    scheduled_time: i64,
    status: InstanceStatus,
    completed_at: Option<i64>,
    snoozed_until: Option<i64>,
    snooze_count_delta: i32,
    notes: Option<String>,
    units_consumed: Option<f64>,
    created_at: i64,
    updated_at: i64,
}

#[derive(Debug, Clone, Default)]
struct InstanceAcc {
    answers: BTreeMap<EventKey, AnswerRecord>,
    superseded: HashSet<String>,
    max_reopen_updated_at: Option<i64>,
}

#[derive(Debug, Clone)]
struct ProjectedInstance {
    instance: ReminderInstance,
    winning_key: Option<EventKey>,
    active_answer_event_ids: Vec<String>,
}

fn status_rank(status: InstanceStatus) -> u8 {
    match status {
        InstanceStatus::Completed => 4,
        InstanceStatus::Skipped => 3,
        InstanceStatus::Snoozed => 2,
        InstanceStatus::Missed => 1,
        InstanceStatus::Pending => 0,
    }
}

impl InstanceAcc {
    fn project(
        &self,
        instance_id: &str,
        user_remap: &HashMap<String, String>,
    ) -> Option<ProjectedInstance> {
        let (_, latest_any) = self.answers.iter().next_back()?;

        let snooze_sum: i64 = self
            .answers
            .values()
            .map(|a| i64::from(a.snooze_count_delta))
            .sum();
        let snooze_count = snooze_sum.clamp(0, i64::from(i32::MAX)) as i32;

        let notes = self
            .answers
            .values()
            .rev()
            .find_map(|a| a.notes.clone());

        let created_at = self
            .answers
            .values()
            .map(|a| a.created_at)
            .min()
            .unwrap_or(latest_any.created_at);

        let max_ans_updated = self
            .answers
            .values()
            .map(|a| a.updated_at)
            .max()
            .unwrap_or(latest_any.updated_at);
        let updated_at = self
            .max_reopen_updated_at
            .map_or(max_ans_updated, |u| max_ans_updated.max(u));

        let mut active_ids = Vec::new();
        let mut winner: Option<(&EventKey, &AnswerRecord)> = None;
        for (key, rec) in &self.answers {
            if self.superseded.contains(&key.event_id) {
                continue;
            }
            active_ids.push(key.event_id.clone());
            match winner {
                None => winner = Some((key, rec)),
                Some((wk, wr)) => {
                    let cand_rank = (status_rank(rec.status), key);
                    let win_rank = (status_rank(wr.status), wk);
                    if cand_rank > win_rank {
                        winner = Some((key, rec));
                    }
                }
            }
        }

        let (status, completed_at, snoozed_until, units_consumed, winning_key, meta_source) =
            match winner {
                Some((wk, wr)) => {
                    let units = if wr.status == InstanceStatus::Completed {
                        wr.units_consumed
                            .filter(|u| u.is_finite() && *u > 0.0)
                            .or_else(|| {
                                self.answers
                                    .iter()
                                    .rev()
                                    .filter(|(k, a)| {
                                        !self.superseded.contains(&k.event_id)
                                            && a.status == InstanceStatus::Completed
                                    })
                                    .find_map(|(_, a)| {
                                        a.units_consumed.filter(|u| u.is_finite() && *u > 0.0)
                                    })
                            })
                    } else {
                        None
                    };
                    (
                        wr.status,
                        wr.completed_at,
                        wr.snoozed_until,
                        units,
                        Some(wk.clone()),
                        wr,
                    )
                }
                None => (
                    InstanceStatus::Pending,
                    None,
                    None,
                    None,
                    None,
                    latest_any,
                ),
            };

        Some(ProjectedInstance {
            instance: ReminderInstance {
                id: instance_id.to_string(),
                reminder_id: meta_source.reminder_id.clone(),
                user_id: resolve_user_id(&meta_source.user_id, user_remap),
                reminder_kind: meta_source.reminder_kind,
                scheduled_time: meta_source.scheduled_time,
                status,
                completed_at,
                snoozed_until,
                snooze_count,
                notes,
                units_consumed,
                created_at,
                updated_at,
            },
            winning_key,
            active_answer_event_ids: active_ids,
        })
    }
}

#[derive(Debug, Clone)]
struct NoticeBase {
    user_id: String,
    source_kind: SourceKind,
    source_value: String,
    title: String,
    sentence: Option<String>,
    received_at: i64,
    external_id: Option<String>,
    min_created_at: i64,
}

#[derive(Debug, Clone, Default)]
struct NoticeAcc {
    recorded: Option<(EventKey, NoticeBase)>,
    resolution: Option<LwwReg<(NoticeResolution, Option<i64>)>>,
    deleted_key: Option<EventKey>,
    max_updated_at: Option<i64>,
}

impl NoticeAcc {
    fn bump_updated_at(&mut self, updated_at: i64) {
        self.max_updated_at = Some(match self.max_updated_at {
            Some(prev) => prev.max(updated_at),
            None => updated_at,
        });
    }

    fn project(&self, notice_id: &str, user_remap: &HashMap<String, String>) -> Option<Notice> {
        let (rec_key, base) = self.recorded.as_ref()?;
        if let Some(del_key) = &self.deleted_key
            && del_key > rec_key
        {
            return None;
        }
        let (resolution, resolved_at) = self
            .resolution
            .as_ref()
            .map(|r| r.value)
            .unwrap_or((NoticeResolution::None, None));
        let updated_at = self.max_updated_at.unwrap_or(base.min_created_at);
        Some(Notice {
            id: notice_id.to_string(),
            user_id: resolve_user_id(&base.user_id, user_remap),
            source_kind: base.source_kind,
            source_value: base.source_value.clone(),
            title: base.title.clone(),
            sentence: base.sentence.clone(),
            received_at: base.received_at,
            external_id: base.external_id.clone(),
            resolution,
            resolved_at,
            created_at: base.min_created_at,
            updated_at,
        })
    }
}

#[derive(Debug, Clone)]
struct WatchSourceFields {
    user_id: String,
    kind: SourceKind,
    value: String,
    label: String,
}

#[derive(Debug, Clone, Default)]
struct WatchSourceAcc {
    upserted: Option<LwwReg<WatchSourceFields>>,
    deleted_key: Option<EventKey>,
    min_created_at: Option<i64>,
    max_updated_at: Option<i64>,
}

impl WatchSourceAcc {
    fn project(
        &self,
        source_id: &str,
        user_remap: &HashMap<String, String>,
    ) -> Option<WatchedSource> {
        let reg = self.upserted.as_ref()?;
        if let Some(del_key) = &self.deleted_key
            && del_key > &reg.key
        {
            return None;
        }
        let created_at = self.min_created_at?;
        let updated_at = self.max_updated_at.unwrap_or(created_at);
        Some(WatchedSource {
            id: source_id.to_string(),
            user_id: resolve_user_id(&reg.value.user_id, user_remap),
            kind: reg.value.kind,
            value: reg.value.value.clone(),
            label: reg.value.label.clone(),
            created_at,
            updated_at,
        })
    }
}

#[derive(Debug, Clone, Default)]
struct ProfileAcc {
    user_id: Option<LwwReg<String>>,
    name: Option<LwwReg<String>>,
    active: Option<LwwReg<bool>>,
    min_created_at: Option<i64>,
    max_updated_at: Option<i64>,
}

impl ProfileAcc {
    fn project(&self, profile_id: &str, user_remap: &HashMap<String, String>) -> Option<Profile> {
        let user_reg = self.user_id.as_ref()?;
        let name_reg = self.name.as_ref()?;
        let created_at = self.min_created_at?;
        let updated_at = self.max_updated_at.unwrap_or(created_at);
        let active = if profile_id == DEFAULT_PROFILE_ID {
            true
        } else {
            self.active.as_ref().is_none_or(|r| r.value)
        };
        Some(Profile {
            id: profile_id.to_string(),
            user_id: resolve_user_id(&user_reg.value, user_remap),
            name: name_reg.value.clone(),
            active,
            created_at,
            updated_at,
        })
    }
}

fn resolve_user_id(raw: &str, remap: &HashMap<String, String>) -> String {
    let mut cur = raw;
    let mut seen: HashSet<&str> = HashSet::new();
    while let Some(next) = remap.get(cur) {
        if !seen.insert(cur) || next == cur {
            break;
        }
        cur = next.as_str();
    }
    cur.to_string()
}

#[derive(Debug, Clone)]
struct SpacingRuleFields {
    user_id: String,
    profile_id: String,
    reminder_a_id: String,
    reminder_b_id: String,
    min_gap_minutes: i32,
    label: Option<String>,
    active: bool,
}

#[derive(Debug, Clone, Default)]
struct SpacingRuleAcc {
    upserted: Option<LwwReg<SpacingRuleFields>>,
    deleted_key: Option<EventKey>,
    min_created_at: Option<i64>,
    max_updated_at: Option<i64>,
}

impl SpacingRuleAcc {
    fn project(
        &self,
        rule_id: &str,
        user_remap: &HashMap<String, String>,
    ) -> Option<SpacingRule> {
        let reg = self.upserted.as_ref()?;
        if let Some(del_key) = &self.deleted_key
            && del_key > &reg.key
        {
            return None;
        }
        let created_at = self.min_created_at?;
        let updated_at = self.max_updated_at.unwrap_or(created_at);
        Some(SpacingRule {
            id: rule_id.to_string(),
            user_id: resolve_user_id(&reg.value.user_id, user_remap),
            profile_id: reg.value.profile_id.clone(),
            reminder_a_id: reg.value.reminder_a_id.clone(),
            reminder_b_id: reg.value.reminder_b_id.clone(),
            min_gap_minutes: reg.value.min_gap_minutes,
            label: reg.value.label.clone(),
            active: reg.value.active,
            created_at,
            updated_at,
        })
    }
}

#[derive(Debug, Clone)]
struct PlanFields {
    user_id: String,
    profile_id: String,
    name: String,
    anchor_at: i64,
    anchor_date: Option<String>,
    steps: Vec<PlanStep>,
    active: bool,
}

#[derive(Debug, Clone, Default)]
struct PlanAcc {
    upserted: Option<LwwReg<PlanFields>>,
    deleted_key: Option<EventKey>,
    min_created_at: Option<i64>,
    max_updated_at: Option<i64>,
}

impl PlanAcc {
    fn project(&self, plan_id: &str, user_remap: &HashMap<String, String>) -> Option<Plan> {
        let reg = self.upserted.as_ref()?;
        if let Some(del_key) = &self.deleted_key
            && del_key > &reg.key
        {
            return None;
        }
        let created_at = self.min_created_at?;
        let updated_at = self.max_updated_at.unwrap_or(created_at);
        Some(Plan {
            id: plan_id.to_string(),
            user_id: resolve_user_id(&reg.value.user_id, user_remap),
            profile_id: reg.value.profile_id.clone(),
            name: reg.value.name.clone(),
            anchor_at: reg.value.anchor_at,
            anchor_date: reg.value.anchor_date.clone(),
            steps: reg.value.steps.clone(),
            active: reg.value.active,
            created_at,
            updated_at,
        })
    }
}

#[derive(Debug, Clone)]
struct TemplateFields {
    user_id: String,
    name: String,
    kind: ReminderKind,
    dosage: Option<String>,
    instructions: Option<String>,
    schedule: ScheduleTimes,
    timezone_policy: TimezonePolicy,
    tags: Vec<String>,
    pills_per_dose: Option<f64>,
    refill_reminder_days: Option<i32>,
    rxcui: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct TemplateAcc {
    upserted: Option<LwwReg<TemplateFields>>,
    deleted_key: Option<EventKey>,
    min_created_at: Option<i64>,
    max_updated_at: Option<i64>,
}

impl TemplateAcc {
    fn project(
        &self,
        template_id: &str,
        user_remap: &HashMap<String, String>,
    ) -> Option<Template> {
        let reg = self.upserted.as_ref()?;
        if let Some(del_key) = &self.deleted_key
            && del_key > &reg.key
        {
            return None;
        }
        let created_at = self.min_created_at?;
        let updated_at = self.max_updated_at.unwrap_or(created_at);
        Some(Template {
            id: template_id.to_string(),
            user_id: resolve_user_id(&reg.value.user_id, user_remap),
            name: reg.value.name.clone(),
            kind: reg.value.kind,
            dosage: reg.value.dosage.clone(),
            instructions: reg.value.instructions.clone(),
            schedule: reg.value.schedule.clone(),
            timezone_policy: reg.value.timezone_policy.clone(),
            tags: reg.value.tags.clone(),
            pills_per_dose: reg.value.pills_per_dose,
            refill_reminder_days: reg.value.refill_reminder_days,
            rxcui: reg.value.rxcui.clone(),
            created_at,
            updated_at,
        })
    }
}

/// Deterministic CRDT projection state over all ingested events.
#[derive(Debug, Clone, Default)]
pub struct ProjectionState {
    reminders: HashMap<String, ReminderAcc>,
    instances: HashMap<String, InstanceAcc>,
    instances_by_reminder: HashMap<String, HashSet<String>>,
    notices: HashMap<String, NoticeAcc>,
    watch_sources: HashMap<String, WatchSourceAcc>,
    profiles: HashMap<String, ProfileAcc>,
    spacing_rules: HashMap<String, SpacingRuleAcc>,
    plans: HashMap<String, PlanAcc>,
    templates: HashMap<String, TemplateAcc>,
    user_adoptions: BTreeMap<EventKey, (String, String)>,
    user_remap: HashMap<String, String>,
    projected_instances: HashMap<String, ProjectedInstance>,
}

impl ProjectionState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a projection from an arbitrary iterator of `(Hlc, event_id, DomainEvent)`.
    /// Independent of input order.
    pub fn from_events<I>(events: I) -> Self
    where
        I: IntoIterator<Item = (Hlc, String, DomainEvent)>,
    {
        let mut state = Self::new();
        for (hlc, event_id, event) in events {
            state.apply(hlc, event_id, event);
        }
        state
    }

    /// Applies one decrypted event to the projection state (order-independent).
    pub fn apply(&mut self, hlc: Hlc, event_id: String, event: DomainEvent) {
        let key = EventKey::new(hlc, event_id);
        match event {
            DomainEvent::ReminderCreated {
                reminder_id,
                user_id,
                profile_id,
                kind,
                name,
                rxcui,
                dosage,
                instructions,
                schedule,
                timezone_policy,
                priority,
                tags,
                pills_remaining,
                pills_per_dose,
                refill_reminder_days,
                caregiver_ids,
                active,
                pauses,
                overrides,
                notice_rules,
                created_at,
                updated_at,
            } => {
                let acc = self.reminders.entry(reminder_id).or_default();
                let replace_created = match &acc.created {
                    None => true,
                    Some(prev) => key < prev.earliest_key,
                };
                if replace_created {
                    let min_created = acc
                        .created
                        .as_ref()
                        .map_or(created_at, |c| c.min_created_at.min(created_at));
                    acc.created = Some(ReminderCreatedMeta {
                        user_id,
                        profile_id: normalize_profile_id(Some(&profile_id)),
                        kind,
                        min_created_at: min_created,
                        earliest_key: key.clone(),
                    });
                } else if let Some(meta) = &mut acc.created {
                    meta.min_created_at = meta.min_created_at.min(created_at);
                }

                lww_set(&mut acc.name, &key, name);
                lww_set(&mut acc.rxcui, &key, rxcui);
                lww_set(&mut acc.dosage, &key, dosage);
                lww_set(&mut acc.instructions, &key, instructions);
                lww_set(&mut acc.schedule, &key, schedule);
                lww_set(&mut acc.timezone_policy, &key, timezone_policy);
                lww_set(&mut acc.priority, &key, priority);
                lww_set(&mut acc.tags, &key, tags);
                lww_set(&mut acc.pills_per_dose, &key, pills_per_dose);
                lww_set(&mut acc.refill_reminder_days, &key, refill_reminder_days);
                lww_set(&mut acc.caregiver_ids, &key, caregiver_ids);
                lww_set(&mut acc.active, &key, active);
                lww_set(&mut acc.pauses, &key, pauses);
                lww_set(&mut acc.overrides, &key, overrides);
                lww_set(&mut acc.notice_rules, &key, notice_rules);
                lww_set(&mut acc.supply_anchor, &key, pills_remaining);
                acc.bump_updated_at(updated_at);
            }
            DomainEvent::ReminderFieldUpdated {
                reminder_id,
                patch,
                updated_at,
            } => {
                let acc = self.reminders.entry(reminder_id).or_default();
                Self::apply_reminder_patch(acc, &key, patch);
                acc.bump_updated_at(updated_at);
            }
            DomainEvent::SupplySet {
                reminder_id,
                pills_remaining,
                updated_at,
            } => {
                let acc = self.reminders.entry(reminder_id).or_default();
                lww_set(&mut acc.supply_anchor, &key, pills_remaining);
                acc.bump_updated_at(updated_at);
            }
            DomainEvent::OccurrenceAnswered {
                instance_id,
                reminder_id,
                user_id,
                reminder_kind,
                scheduled_time,
                status,
                completed_at,
                snoozed_until,
                snooze_count_delta,
                notes,
                units_consumed,
                created_at,
                updated_at,
            } => {
                self.instances_by_reminder
                    .entry(reminder_id.clone())
                    .or_default()
                    .insert(instance_id.clone());
                let acc = self.instances.entry(instance_id.clone()).or_default();
                acc.answers.insert(
                    key,
                    AnswerRecord {
                        reminder_id,
                        user_id,
                        reminder_kind,
                        scheduled_time,
                        status,
                        completed_at,
                        snoozed_until,
                        snooze_count_delta,
                        notes,
                        units_consumed,
                        created_at,
                        updated_at,
                    },
                );
                self.recompute_instance(&instance_id);
            }
            DomainEvent::OccurrenceReopened {
                instance_id,
                reminder_id,
                scheduled_time: _,
                supersedes,
                updated_at,
            } => {
                self.instances_by_reminder
                    .entry(reminder_id)
                    .or_default()
                    .insert(instance_id.clone());
                let acc = self.instances.entry(instance_id.clone()).or_default();
                for id in supersedes {
                    acc.superseded.insert(id);
                }
                acc.max_reopen_updated_at = Some(match acc.max_reopen_updated_at {
                    Some(prev) => prev.max(updated_at),
                    None => updated_at,
                });
                self.recompute_instance(&instance_id);
            }
            DomainEvent::NoticeRecorded {
                notice_id,
                user_id,
                source_kind,
                source_value,
                title,
                sentence,
                received_at,
                external_id,
                resolution,
                resolved_at,
                created_at,
                updated_at,
            } => {
                let acc = self.notices.entry(notice_id).or_default();
                let replace = match &acc.recorded {
                    None => true,
                    Some((prev_key, _)) => &key > prev_key,
                };
                if replace {
                    let min_created_at = acc
                        .recorded
                        .as_ref()
                        .map_or(created_at, |(_, b)| b.min_created_at.min(created_at));
                    acc.recorded = Some((
                        key.clone(),
                        NoticeBase {
                            user_id,
                            source_kind,
                            source_value,
                            title,
                            sentence,
                            received_at,
                            external_id,
                            min_created_at,
                        },
                    ));
                } else if let Some((_, base)) = &mut acc.recorded {
                    base.min_created_at = base.min_created_at.min(created_at);
                }
                lww_set(&mut acc.resolution, &key, (resolution, resolved_at));
                acc.bump_updated_at(updated_at);
            }
            DomainEvent::NoticeResolved {
                notice_id,
                resolution,
                resolved_at,
                updated_at,
            } => {
                let acc = self.notices.entry(notice_id).or_default();
                lww_set(&mut acc.resolution, &key, (resolution, resolved_at));
                acc.bump_updated_at(updated_at);
            }
            DomainEvent::NoticeDeleted {
                notice_id,
                deleted_at,
            } => {
                let acc = self.notices.entry(notice_id).or_default();
                match &acc.deleted_key {
                    Some(prev) if prev >= &key => {}
                    _ => acc.deleted_key = Some(key),
                }
                acc.bump_updated_at(deleted_at);
            }
            DomainEvent::WatchedSourceUpserted {
                source_id,
                user_id,
                kind,
                value,
                label,
                created_at,
                updated_at,
            } => {
                let acc = self.watch_sources.entry(source_id).or_default();
                lww_set(
                    &mut acc.upserted,
                    &key,
                    WatchSourceFields {
                        user_id,
                        kind,
                        value,
                        label,
                    },
                );
                acc.min_created_at = Some(match acc.min_created_at {
                    Some(prev) => prev.min(created_at),
                    None => created_at,
                });
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(updated_at),
                    None => updated_at,
                });
            }
            DomainEvent::WatchedSourceDeleted {
                source_id,
                deleted_at,
            } => {
                let acc = self.watch_sources.entry(source_id).or_default();
                match &acc.deleted_key {
                    Some(prev) if prev >= &key => {}
                    _ => acc.deleted_key = Some(key),
                }
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(deleted_at),
                    None => deleted_at,
                });
            }
            DomainEvent::LocalUserAdopted {
                from_user_id,
                to_user_id,
            } => {
                if from_user_id != to_user_id {
                    self.user_adoptions.insert(key, (from_user_id, to_user_id));
                    self.rebuild_user_remap();
                    let instance_ids: Vec<String> = self.instances.keys().cloned().collect();
                    for id in instance_ids {
                        self.recompute_instance(&id);
                    }
                }
            }
            DomainEvent::ProfileUpserted {
                profile_id,
                user_id,
                name,
                created_at,
                updated_at,
            } => {
                let pid = normalize_profile_id(Some(&profile_id));
                let acc = self.profiles.entry(pid).or_default();
                lww_set(&mut acc.user_id, &key, user_id);
                lww_set(&mut acc.name, &key, name);
                lww_set(&mut acc.active, &key, true);
                acc.min_created_at = Some(match acc.min_created_at {
                    Some(prev) => prev.min(created_at),
                    None => created_at,
                });
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(updated_at),
                    None => updated_at,
                });
            }
            DomainEvent::ProfileArchived {
                profile_id,
                archived_at,
            } => {
                let pid = normalize_profile_id(Some(&profile_id));
                if pid != DEFAULT_PROFILE_ID {
                    let acc = self.profiles.entry(pid).or_default();
                    lww_set(&mut acc.active, &key, false);
                    acc.max_updated_at = Some(match acc.max_updated_at {
                        Some(prev) => prev.max(archived_at),
                        None => archived_at,
                    });
                }
            }
            DomainEvent::SpacingRuleUpserted {
                rule_id,
                user_id,
                profile_id,
                reminder_a_id,
                reminder_b_id,
                min_gap_minutes,
                label,
                active,
                created_at,
                updated_at,
            } => {
                let acc = self.spacing_rules.entry(rule_id).or_default();
                lww_set(
                    &mut acc.upserted,
                    &key,
                    SpacingRuleFields {
                        user_id,
                        profile_id: normalize_profile_id(Some(&profile_id)),
                        reminder_a_id,
                        reminder_b_id,
                        min_gap_minutes,
                        label,
                        active,
                    },
                );
                acc.min_created_at = Some(match acc.min_created_at {
                    Some(prev) => prev.min(created_at),
                    None => created_at,
                });
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(updated_at),
                    None => updated_at,
                });
            }
            DomainEvent::SpacingRuleDeleted {
                rule_id,
                deleted_at,
            } => {
                let acc = self.spacing_rules.entry(rule_id).or_default();
                match &acc.deleted_key {
                    Some(prev) if prev >= &key => {}
                    _ => acc.deleted_key = Some(key),
                }
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(deleted_at),
                    None => deleted_at,
                });
            }
            DomainEvent::PlanUpserted {
                plan_id,
                user_id,
                profile_id,
                name,
                anchor_at,
                anchor_date,
                steps,
                active,
                created_at,
                updated_at,
            } => {
                let acc = self.plans.entry(plan_id).or_default();
                lww_set(
                    &mut acc.upserted,
                    &key,
                    PlanFields {
                        user_id,
                        profile_id: normalize_profile_id(Some(&profile_id)),
                        name,
                        anchor_at,
                        anchor_date,
                        steps,
                        active,
                    },
                );
                acc.min_created_at = Some(match acc.min_created_at {
                    Some(prev) => prev.min(created_at),
                    None => created_at,
                });
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(updated_at),
                    None => updated_at,
                });
            }
            DomainEvent::PlanDeleted {
                plan_id,
                deleted_at,
            } => {
                let acc = self.plans.entry(plan_id).or_default();
                match &acc.deleted_key {
                    Some(prev) if prev >= &key => {}
                    _ => acc.deleted_key = Some(key),
                }
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(deleted_at),
                    None => deleted_at,
                });
            }
            DomainEvent::TemplateUpserted {
                template_id,
                user_id,
                name,
                kind,
                dosage,
                instructions,
                schedule,
                timezone_policy,
                tags,
                pills_per_dose,
                refill_reminder_days,
                rxcui,
                created_at,
                updated_at,
            } => {
                let acc = self.templates.entry(template_id).or_default();
                lww_set(
                    &mut acc.upserted,
                    &key,
                    TemplateFields {
                        user_id,
                        name,
                        kind,
                        dosage,
                        instructions,
                        schedule,
                        timezone_policy,
                        tags,
                        pills_per_dose,
                        refill_reminder_days,
                        rxcui,
                    },
                );
                acc.min_created_at = Some(match acc.min_created_at {
                    Some(prev) => prev.min(created_at),
                    None => created_at,
                });
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(updated_at),
                    None => updated_at,
                });
            }
            DomainEvent::TemplateDeleted {
                template_id,
                deleted_at,
            } => {
                let acc = self.templates.entry(template_id).or_default();
                match &acc.deleted_key {
                    Some(prev) if prev >= &key => {}
                    _ => acc.deleted_key = Some(key),
                }
                acc.max_updated_at = Some(match acc.max_updated_at {
                    Some(prev) => prev.max(deleted_at),
                    None => deleted_at,
                });
            }
            DomainEvent::Unknown => {}
        }
    }

    fn apply_reminder_patch(acc: &mut ReminderAcc, key: &EventKey, patch: ReminderEventPatch) {
        if let Some(name) = patch.name {
            lww_set(&mut acc.name, key, name);
        }
        lww_patch(&mut acc.rxcui, key, patch.rxcui);
        lww_patch(&mut acc.dosage, key, patch.dosage);
        lww_patch(&mut acc.instructions, key, patch.instructions);
        if let Some(schedule) = patch.schedule {
            lww_set(&mut acc.schedule, key, schedule);
        }
        if let Some(timezone_policy) = patch.timezone_policy {
            lww_set(&mut acc.timezone_policy, key, timezone_policy);
        }
        if let Some(priority) = patch.priority {
            lww_set(&mut acc.priority, key, priority);
        }
        if let Some(tags) = patch.tags {
            lww_set(&mut acc.tags, key, tags);
        }
        lww_patch(&mut acc.pills_per_dose, key, patch.pills_per_dose);
        lww_patch(
            &mut acc.refill_reminder_days,
            key,
            patch.refill_reminder_days,
        );
        if let Some(caregiver_ids) = patch.caregiver_ids {
            lww_set(&mut acc.caregiver_ids, key, caregiver_ids);
        }
        if let Some(active) = patch.active {
            lww_set(&mut acc.active, key, active);
        }
        if let Some(pauses) = patch.pauses {
            lww_set(&mut acc.pauses, key, pauses);
        }
        if let Some(overrides) = patch.overrides {
            lww_set(&mut acc.overrides, key, overrides);
        }
        if let Some(notice_rules) = patch.notice_rules {
            lww_set(&mut acc.notice_rules, key, notice_rules);
        }
        if !patch.pills_remaining.is_unchanged() {
            lww_patch(&mut acc.supply_anchor, key, patch.pills_remaining);
        }
    }

    fn rebuild_user_remap(&mut self) {
        self.user_remap.clear();
        for (from, to) in self.user_adoptions.values() {
            if from != to {
                self.user_remap.insert(from.clone(), to.clone());
            }
        }
    }

    fn recompute_instance(&mut self, instance_id: &str) {
        if let Some(acc) = self.instances.get(instance_id) {
            if let Some(projected) = acc.project(instance_id, &self.user_remap) {
                self.projected_instances
                    .insert(instance_id.to_string(), projected);
            } else {
                self.projected_instances.remove(instance_id);
            }
        }
    }

    fn build_reminder(&self, id: &str, acc: &ReminderAcc) -> Option<(Reminder, Option<String>)> {
        let meta = acc.created.as_ref()?;
        let pills_per_dose = acc
            .pills_per_dose
            .as_ref()
            .and_then(|r| r.value);

        let pills_remaining = match acc.supply_anchor.as_ref() {
            None => None,
            Some(anchor) => match anchor.value {
                None => None,
                Some(base) => {
                    if meta.kind != ReminderKind::Medication {
                        Some(base)
                    } else {
                        let per_dose = pills_per_dose
                            .filter(|p| p.is_finite() && *p > 0.0)
                            .unwrap_or(DEFAULT_PILLS_PER_DOSE);
                        let mut deductions: Vec<(&EventKey, f64)> = self
                            .instances_by_reminder
                            .get(id)
                            .map(|inst_ids| {
                                inst_ids
                                    .iter()
                                    .filter_map(|inst_id| {
                                        let p = self.projected_instances.get(inst_id)?;
                                        if p.instance.status != InstanceStatus::Completed {
                                            return None;
                                        }
                                        let wk = p
                                            .winning_key
                                            .as_ref()
                                            .filter(|wk| *wk > &anchor.key)?;
                                        let units = p
                                            .instance
                                            .units_consumed
                                            .filter(|u| u.is_finite() && *u > 0.0)
                                            .unwrap_or(per_dose);
                                        Some((wk, units))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        deductions.sort_by_key(|(a, _)| *a);
                        let mut remaining = if base.is_finite() { base } else { 0.0 };
                        let mut min_scale = if remaining > 0.0 {
                            remaining
                        } else {
                            f64::INFINITY
                        };
                        for (_, units) in deductions {
                            remaining -= units;
                            if units < min_scale {
                                min_scale = units;
                            }
                        }
                        Some(clean_non_negative_supply(remaining, min_scale))
                    }
                }
            },
        };

        let rxcui = acc.rxcui.as_ref().and_then(|r| r.value.clone());
        let reminder = Reminder {
            id: id.to_string(),
            user_id: resolve_user_id(&meta.user_id, &self.user_remap),
            profile_id: meta.profile_id.clone(),
            kind: meta.kind,
            name: acc.name.as_ref()?.value.clone(),
            dosage: acc.dosage.as_ref().and_then(|r| r.value.clone()),
            instructions: acc.instructions.as_ref().and_then(|r| r.value.clone()),
            schedule: acc.schedule.as_ref()?.value.clone(),
            timezone_policy: acc
                .timezone_policy
                .as_ref()
                .map_or(TimezonePolicy::FollowLocalClock, |r| r.value.clone()),
            priority: acc
                .priority
                .as_ref()
                .map_or(Priority::Normal, |r| r.value),
            tags: acc
                .tags
                .as_ref()
                .map_or_else(Vec::new, |r| r.value.clone()),
            pills_remaining,
            pills_per_dose,
            refill_reminder_days: acc.refill_reminder_days.as_ref().and_then(|r| r.value),
            caregiver_ids: acc
                .caregiver_ids
                .as_ref()
                .map_or_else(Vec::new, |r| r.value.clone()),
            active: acc.active.as_ref().is_none_or(|r| r.value),
            created_at: meta.min_created_at,
            updated_at: acc.max_updated_at.unwrap_or(meta.min_created_at),
            pauses: acc
                .pauses
                .as_ref()
                .map_or_else(Vec::new, |r| r.value.clone()),
            overrides: acc
                .overrides
                .as_ref()
                .map_or_else(Vec::new, |r| r.value.clone()),
            notice_rules: acc
                .notice_rules
                .as_ref()
                .map_or_else(Vec::new, |r| r.value.clone()),
        };

        Some((reminder, rxcui))
    }

    pub fn list_reminders(
        &self,
        user_id: &str,
        kind: Option<ReminderKind>,
        include_inactive: bool,
    ) -> Vec<Reminder> {
        self.list_reminders_for_profile(user_id, None, kind, include_inactive)
    }

    pub fn list_reminders_for_profile(
        &self,
        user_id: &str,
        profile_id: Option<&str>,
        kind: Option<ReminderKind>,
        include_inactive: bool,
    ) -> Vec<Reminder> {
        let target_profile = profile_id.map(|p| normalize_profile_id(Some(p)));
        let mut out: Vec<Reminder> = self
            .reminders
            .iter()
            .filter_map(|(id, acc)| self.build_reminder(id, acc).map(|(r, _)| r))
            .filter(|r| {
                r.user_id == user_id
                    && target_profile
                        .as_ref()
                        .is_none_or(|pid| &r.profile_id == pid)
                    && (include_inactive || r.active)
                    && kind.is_none_or(|k| r.kind == k)
            })
            .collect();
        out.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn list_profiles(&self, user_id: &str, include_archived: bool) -> Vec<Profile> {
        let mut has_self = false;
        let mut out: Vec<Profile> = self
            .profiles
            .iter()
            .filter_map(|(id, acc)| acc.project(id, &self.user_remap))
            .filter(|p| p.user_id == user_id)
            .filter(|p| include_archived || p.active)
            .inspect(|p| {
                if p.id == DEFAULT_PROFILE_ID {
                    has_self = true;
                }
            })
            .collect();
        if !has_self {
            out.push(Profile {
                id: DEFAULT_PROFILE_ID.to_string(),
                user_id: user_id.to_string(),
                name: DEFAULT_PROFILE_NAME.to_string(),
                active: true,
                created_at: 0,
                updated_at: 0,
            });
        }
        out.sort_by(|a, b| {
            let a_is_self = a.id == DEFAULT_PROFILE_ID;
            let b_is_self = b.id == DEFAULT_PROFILE_ID;
            b_is_self
                .cmp(&a_is_self)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn get_profile(&self, user_id: &str, profile_id: &str) -> Option<Profile> {
        let trimmed = profile_id.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.list_profiles(user_id, true)
            .into_iter()
            .find(|p| p.id == trimmed)
    }

    pub fn get_reminder(&self, id: &str) -> Option<Reminder> {
        self.reminders
            .get(id)
            .and_then(|acc| self.build_reminder(id, acc).map(|(r, _)| r))
    }

    pub fn get_reminder_rxcui(&self, id: &str) -> Option<String> {
        self.reminders
            .get(id)
            .and_then(|acc| self.build_reminder(id, acc).and_then(|(_, rxcui)| rxcui))
    }

    pub fn list_instances(
        &self,
        user_id: &str,
        reminder_id: Option<&str>,
        reminder_kind: Option<ReminderKind>,
        since: Option<i64>,
        until: Option<i64>,
        status: Option<InstanceStatus>,
    ) -> Vec<ReminderInstance> {
        let mut out: Vec<ReminderInstance> = self
            .projected_instances
            .values()
            .map(|p| &p.instance)
            .filter(|i| {
                i.user_id == user_id
                    && reminder_id.is_none_or(|rid| i.reminder_id == rid)
                    && reminder_kind.is_none_or(|k| i.reminder_kind == k)
                    && since.is_none_or(|s| i.scheduled_time >= s)
                    && until.is_none_or(|u| i.scheduled_time <= u)
                    && status.is_none_or(|st| i.status == st)
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            b.scheduled_time
                .cmp(&a.scheduled_time)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn get_instance(&self, id: &str) -> Option<ReminderInstance> {
        self.projected_instances.get(id).map(|p| p.instance.clone())
    }

    pub fn all_instances_for_occurrence(
        &self,
        user_id: &str,
        reminder_id: &str,
        scheduled_time: i64,
    ) -> Vec<ReminderInstance> {
        let mut out: Vec<ReminderInstance> = self
            .projected_instances
            .values()
            .map(|p| &p.instance)
            .filter(|i| {
                i.user_id == user_id
                    && i.reminder_id == reminder_id
                    && i.scheduled_time == scheduled_time
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn pending_instances_through(&self, user_id: &str, through: i64) -> Vec<ReminderInstance> {
        let mut out: Vec<ReminderInstance> = self
            .projected_instances
            .values()
            .map(|p| &p.instance)
            .filter(|i| {
                i.user_id == user_id
                    && i.status == InstanceStatus::Pending
                    && i.scheduled_time <= through
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.scheduled_time
                .cmp(&b.scheduled_time)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn last_completed_for(
        &self,
        user_id: &str,
        reminder_id: &str,
    ) -> Option<ReminderInstance> {
        let mut matches: Vec<ReminderInstance> = self
            .projected_instances
            .values()
            .map(|p| &p.instance)
            .filter(|i| {
                i.user_id == user_id
                    && i.reminder_id == reminder_id
                    && i.status == InstanceStatus::Completed
            })
            .cloned()
            .collect();
        matches.sort_by(|a, b| {
            b.completed_at
                .cmp(&a.completed_at)
                .then_with(|| b.scheduled_time.cmp(&a.scheduled_time))
                .then_with(|| a.id.cmp(&b.id))
        });
        matches.into_iter().next()
    }

    pub fn active_answer_event_ids(&self, instance_id: &str) -> Vec<String> {
        self.projected_instances
            .get(instance_id)
            .map(|p| p.active_answer_event_ids.clone())
            .unwrap_or_default()
    }

    pub fn list_notices(
        &self,
        user_id: &str,
        resolution: Option<NoticeResolution>,
    ) -> Vec<Notice> {
        let mut out: Vec<Notice> = self
            .notices
            .iter()
            .filter_map(|(id, acc)| acc.project(id, &self.user_remap))
            .filter(|n| n.user_id == user_id && resolution.is_none_or(|r| n.resolution == r))
            .collect();
        out.sort_by(|a, b| {
            b.received_at
                .cmp(&a.received_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn get_notice(&self, id: &str) -> Option<Notice> {
        self.notices
            .get(id)
            .and_then(|acc| acc.project(id, &self.user_remap))
    }

    pub fn find_notice_by_external_id(
        &self,
        user_id: &str,
        external_id: &str,
    ) -> Option<Notice> {
        let mut matches: Vec<Notice> = self
            .notices
            .iter()
            .filter_map(|(id, acc)| acc.project(id, &self.user_remap))
            .filter(|n| n.user_id == user_id && n.external_id.as_deref() == Some(external_id))
            .collect();
        matches.sort_by(|a, b| {
            b.received_at
                .cmp(&a.received_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        matches.into_iter().next()
    }

    pub fn list_watch_sources(&self, user_id: &str) -> Vec<WatchedSource> {
        let mut out: Vec<WatchedSource> = self
            .watch_sources
            .iter()
            .filter_map(|(id, acc)| acc.project(id, &self.user_remap))
            .filter(|w| w.user_id == user_id)
            .collect();
        out.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn get_watch_source(&self, id: &str) -> Option<WatchedSource> {
        self.watch_sources
            .get(id)
            .and_then(|acc| acc.project(id, &self.user_remap))
    }

    pub fn watched_emails(&self, user_id: &str) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for source in self.list_watch_sources(user_id) {
            if source.kind == SourceKind::Email && seen.insert(source.value.clone()) {
                out.push(source.value);
            }
        }
        out
    }

    pub fn list_spacing_rules(
        &self,
        user_id: &str,
        profile_id: Option<&str>,
        include_inactive: bool,
    ) -> Vec<SpacingRule> {
        let target_profile = profile_id.map(|p| normalize_profile_id(Some(p)));
        let mut out: Vec<SpacingRule> = self
            .spacing_rules
            .iter()
            .filter_map(|(id, acc)| acc.project(id, &self.user_remap))
            .filter(|r| {
                r.user_id == user_id
                    && target_profile
                        .as_ref()
                        .is_none_or(|pid| &r.profile_id == pid)
                    && (include_inactive || r.active)
            })
            .collect();
        out.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn get_spacing_rule(&self, id: &str) -> Option<SpacingRule> {
        self.spacing_rules
            .get(id)
            .and_then(|acc| acc.project(id, &self.user_remap))
    }

    pub fn list_plans(
        &self,
        user_id: &str,
        profile_id: Option<&str>,
        include_inactive: bool,
    ) -> Vec<Plan> {
        let target_profile = profile_id.map(|p| normalize_profile_id(Some(p)));
        let mut out: Vec<Plan> = self
            .plans
            .iter()
            .filter_map(|(id, acc)| acc.project(id, &self.user_remap))
            .filter(|p| {
                p.user_id == user_id
                    && target_profile
                        .as_ref()
                        .is_none_or(|pid| &p.profile_id == pid)
                    && (include_inactive || p.active)
            })
            .collect();
        out.sort_by(|a, b| {
            a.anchor_at
                .cmp(&b.anchor_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn get_plan(&self, id: &str) -> Option<Plan> {
        self.plans
            .get(id)
            .and_then(|acc| acc.project(id, &self.user_remap))
    }

    pub fn list_templates(&self, user_id: &str, kind: Option<ReminderKind>) -> Vec<Template> {
        let mut out: Vec<Template> = self
            .templates
            .iter()
            .filter_map(|(id, acc)| acc.project(id, &self.user_remap))
            .filter(|t| t.user_id == user_id && kind.is_none_or(|k| t.kind == k))
            .collect();
        out.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn get_template(&self, id: &str) -> Option<Template> {
        self.templates
            .get(id)
            .and_then(|acc| acc.project(id, &self.user_remap))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hlc(wall_ms: i64, dev: &str) -> Hlc {
        Hlc {
            wall_ms,
            counter: 0,
            device_id: dev.to_string(),
        }
    }

    fn med_created(id: &str, supply: Option<f64>, per_dose: Option<f64>) -> DomainEvent {
        DomainEvent::ReminderCreated {
            reminder_id: id.to_string(),
            user_id: "u1".to_string(),
            profile_id: DEFAULT_PROFILE_ID.to_string(),
            kind: ReminderKind::Medication,
            name: "Med".to_string(),
            rxcui: None,
            dosage: Some("10mg".to_string()),
            instructions: None,
            schedule: ScheduleTimes::Daily {
                times: vec!["09:00".to_string()],
            },
            timezone_policy: TimezonePolicy::FollowLocalClock,
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining: supply,
            pills_per_dose: per_dose,
            refill_reminder_days: Some(7),
            caregiver_ids: Vec::new(),
            active: true,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
            created_at: 100,
            updated_at: 100,
        }
    }

    fn answered(
        inst_id: &str,
        scheduled_time: i64,
        status: InstanceStatus,
        units_consumed: Option<f64>,
        ts: i64,
    ) -> DomainEvent {
        DomainEvent::OccurrenceAnswered {
            instance_id: inst_id.to_string(),
            reminder_id: "med-1".to_string(),
            user_id: "u1".to_string(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time,
            status,
            completed_at: (status == InstanceStatus::Completed).then_some(ts),
            snoozed_until: (status == InstanceStatus::Snoozed).then_some(ts + 60_000),
            snooze_count_delta: i32::from(status == InstanceStatus::Snoozed),
            notes: None,
            units_consumed,
            created_at: scheduled_time,
            updated_at: ts,
        }
    }

    #[test]
    fn variable_units_pn_counter_change_completed_time_and_float_dust() {
        let state = ProjectionState::from_events(vec![
            (hlc(100, "a"), "e0".into(), med_created("med-1", Some(0.3), Some(1.0))),
            (
                hlc(200, "a"),
                "e1".into(),
                answered("i1", 1000, InstanceStatus::Completed, Some(0.1), 200),
            ),
            // ChangeCompletedTime omits units_consumed (`None`): frozen 0.1 must survive!
            (
                hlc(250, "a"),
                "e1b".into(),
                answered("i1", 1000, InstanceStatus::Completed, None, 250),
            ),
            (
                hlc(300, "a"),
                "e2".into(),
                answered("i2", 2000, InstanceStatus::Completed, Some(0.1), 300),
            ),
            // Skipped event carries bogus units_consumed; must be stripped to None on projected instance
            (
                hlc(350, "a"),
                "e3".into(),
                answered("i3", 3000, InstanceStatus::Skipped, Some(5.0), 350),
            ),
            (
                hlc(400, "a"),
                "e4".into(),
                answered("i4", 4000, InstanceStatus::Completed, Some(0.1), 400),
            ),
        ]);

        let rem = state.get_reminder("med-1").unwrap();
        assert_eq!(rem.pills_remaining, Some(0.0));
        assert_eq!(state.get_instance("i1").unwrap().units_consumed, Some(0.1));
        assert_eq!(state.get_instance("i3").unwrap().units_consumed, None);
    }

    #[test]
    fn mixed_none_and_explicit_units_and_reopen_refund() {
        let mut state = ProjectionState::from_events(vec![
            (hlc(100, "a"), "e0".into(), med_created("med-1", Some(10.0), Some(1.0))),
            (
                hlc(200, "a"),
                "e1".into(),
                answered("i1", 1000, InstanceStatus::Completed, Some(2.5), 200),
            ),
            // Legacy instance with None falls back to current pills_per_dose
            (
                hlc(300, "a"),
                "e2".into(),
                answered("i2", 2000, InstanceStatus::Completed, None, 300),
            ),
            // Changing pills_per_dose to 2.0 affects legacy i2 (2.0), NOT frozen i1 (2.5)
            (
                hlc(400, "a"),
                "e3".into(),
                DomainEvent::ReminderFieldUpdated {
                    reminder_id: "med-1".into(),
                    patch: ReminderEventPatch {
                        pills_per_dose: PatchField::Set(2.0),
                        ..Default::default()
                    },
                    updated_at: 400,
                },
            ),
        ]);
        assert_eq!(state.get_reminder("med-1").unwrap().pills_remaining, Some(5.5));

        // Reopen i1 refunds exact 2.5 (leaving 10.0 - 2.0 = 8.0)
        state.apply(
            hlc(500, "a"),
            "e4".into(),
            DomainEvent::OccurrenceReopened {
                instance_id: "i1".into(),
                reminder_id: "med-1".into(),
                scheduled_time: 1000,
                supersedes: vec!["e1".into()],
                updated_at: 500,
            },
        );
        let reopened = state.get_instance("i1").unwrap();
        assert_eq!(reopened.status, InstanceStatus::Pending);
        assert_eq!(reopened.units_consumed, None);
        assert_eq!(state.get_reminder("med-1").unwrap().pills_remaining, Some(8.0));
    }
}
