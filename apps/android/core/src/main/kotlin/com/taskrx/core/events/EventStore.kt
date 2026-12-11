package com.taskrx.core.events

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.plan.PlanProposal
import com.taskrx.core.template.Template
import uniffi.taskrx_core.FfiEventStore
import uniffi.taskrx_core.ImportReport as FfiImportReport
import uniffi.taskrx_core.IngestReport as FfiIngestReport
import uniffi.taskrx_core.Notice as FfiNotice
import uniffi.taskrx_core.Plan as FfiPlan
import uniffi.taskrx_core.Profile as FfiProfile
import uniffi.taskrx_core.Reminder as FfiReminder
import uniffi.taskrx_core.ReminderInstance as FfiReminderInstance
import uniffi.taskrx_core.SpacingRule as FfiSpacingRule
import uniffi.taskrx_core.Template as FfiTemplate
import uniffi.taskrx_core.WatchedSource as FfiWatchedSource
import uniffi.taskrx_core.generateRecoveryKey as ffiGenerateRecoveryKey
import uniffi.taskrx_core.mailboxPubkeyForRecoveryKey as ffiMailboxPubkeyForRecoveryKey
import uniffi.taskrx_core.sealNoticeEnvelopeJson as ffiSealNoticeEnvelopeJson
import uniffi.taskrx_core.validateRecoveryKey as ffiValidateRecoveryKey

/** Summary returned by [EventStore.importLegacySnapshotJson]. */
data class EventImportReport(
    val remindersImported: Int,
    val instancesImported: Int,
    val noticesImported: Int,
    val watchSourcesImported: Int,
    val eventsCreated: Int,
    val eventsSkipped: Int,
)

/** Summary returned by [EventStore.ingestRemoteEventsJson]. */
data class EventIngestReport(
    val accepted: Int,
    val duplicates: Int,
    val rejected: Int,
    val highestServerSeq: Long?,
)

/** Parameters for [EventStore.answerOccurrence]. */
data class AnswerOccurrenceInput(
    val instanceId: String,
    val reminderId: String,
    val userId: String,
    val reminderKind: ReminderKind,
    val scheduledTime: Long,
    val status: InstanceStatus,
    val completedAt: Long?,
    val snoozedUntil: Long?,
    val snoozeCountDelta: Int,
    val notes: String?,
    val createdAt: Long,
    val updatedAt: Long,
    val unitsConsumed: Double? = null,
)

/** Recovery key and sealed-notice envelope helpers backed by `taskrx_core`. */
object RecoveryKeys {
    fun generate(): String = ffiGenerateRecoveryKey()

    fun isValid(recoveryKey: String): Boolean = ffiValidateRecoveryKey(recoveryKey)

    fun mailboxPubkey(recoveryKey: String): String =
        ffiCall { ffiMailboxPubkeyForRecoveryKey(recoveryKey) }

    fun sealNoticeEnvelopeJson(
        recipientPubkeyBase64: String,
        eventId: String,
        hlcWallMs: Long,
        hlcCounter: Long,
        deviceId: String,
        domainEventJson: String,
    ): String =
        ffiCall {
            ffiSealNoticeEnvelopeJson(
                recipientPubkeyBase64,
                eventId,
                hlcWallMs,
                hlcCounter,
                deviceId,
                domainEventJson,
            )
        }
}

private fun FfiImportReport.toDomain(): EventImportReport =
    EventImportReport(
        remindersImported = remindersImported,
        instancesImported = instancesImported,
        noticesImported = noticesImported,
        watchSourcesImported = watchSourcesImported,
        eventsCreated = eventsCreated,
        eventsSkipped = eventsSkipped,
    )

private fun FfiIngestReport.toDomain(): EventIngestReport =
    EventIngestReport(
        accepted = accepted,
        duplicates = duplicates,
        rejected = rejected,
        highestServerSeq = highestServerSeq,
    )

/**
 * Pure-JVM facade over the Rust encrypted SQLite WAL + HLC event store (`FfiEventStore`).
 * Zero Android dependencies; safe for unit tests and Android callers alike.
 */
class EventStore private constructor(
    private val ffi: FfiEventStore,
) : AutoCloseable {
    companion object {
        fun open(path: String, recoveryKey: String, deviceId: String): EventStore =
            EventStore(ffiCall { FfiEventStore.open(path, recoveryKey, deviceId) })

        fun openInMemory(recoveryKey: String, deviceId: String): EventStore =
            EventStore(ffiCall { FfiEventStore.openInMemory(recoveryKey, deviceId) })
    }

    fun mailboxPubkeyBase64(): String = ffiCall { ffi.mailboxPubkeyBase64() }

    fun appendEventsJson(eventsJson: String, nowMs: Long): String =
        ffiCall { ffi.appendEventsJson(eventsJson, nowMs) }

    fun createReminder(reminder: Reminder, rxcui: String?, nowMs: Long): String =
        ffiCall { ffi.createReminder(reminder.toFfi(), rxcui, nowMs) }

    fun updateReminderPatchJson(
        reminderId: String,
        patchJson: String,
        updatedAt: Long,
        nowMs: Long,
    ): String = ffiCall { ffi.updateReminderPatchJson(reminderId, patchJson, updatedAt, nowMs) }

    fun setSupply(
        reminderId: String,
        pillsRemaining: Double?,
        updatedAt: Long,
        nowMs: Long,
    ): String = ffiCall { ffi.setSupply(reminderId, pillsRemaining, updatedAt, nowMs) }

    fun answerOccurrence(input: AnswerOccurrenceInput, nowMs: Long): String =
        ffiCall { ffi.answerOccurrence(input.toFfi(), nowMs) }

    fun reopenOccurrence(instanceId: String, updatedAt: Long, nowMs: Long): String =
        ffiCall { ffi.reopenOccurrence(instanceId, updatedAt, nowMs) }

    fun recordNotice(notice: Notice, nowMs: Long): String =
        ffiCall { ffi.recordNotice(notice.toFfi(), nowMs) }

    fun resolveNotice(
        noticeId: String,
        resolution: NoticeResolution,
        resolvedAt: Long?,
        updatedAt: Long,
        nowMs: Long,
    ): String = ffiCall { ffi.resolveNotice(noticeId, resolution.toFfi(), resolvedAt, updatedAt, nowMs) }

    fun deleteNotice(noticeId: String, deletedAt: Long, nowMs: Long): String =
        ffiCall { ffi.deleteNotice(noticeId, deletedAt, nowMs) }

    fun upsertWatchSource(source: WatchedSource, nowMs: Long): String =
        ffiCall { ffi.upsertWatchSource(source.toFfi(), nowMs) }

    fun deleteWatchSource(sourceId: String, deletedAt: Long, nowMs: Long): String =
        ffiCall { ffi.deleteWatchSource(sourceId, deletedAt, nowMs) }

    fun upsertProfile(profile: Profile, nowMs: Long): String =
        ffiCall { ffi.upsertProfile(profile.toFfi(), nowMs) }

    fun archiveProfile(profileId: String, archivedAt: Long, nowMs: Long): String =
        ffiCall { ffi.archiveProfile(profileId, archivedAt, nowMs) }

    fun adoptLocalUser(fromUserId: String, toUserId: String, nowMs: Long): String =
        ffiCall { ffi.adoptLocalUser(fromUserId, toUserId, nowMs) }

    fun ingestRemoteEventsJson(wireEventsJson: String): EventIngestReport =
        ffiCall { ffi.ingestRemoteEventsJson(wireEventsJson) }.toDomain()

    fun pendingEventsJson(): String = ffiCall { ffi.pendingEventsJson() }

    fun pendingCount(): Long = ffiCall { ffi.pendingCount() }

    fun markPushedJson(acksJson: String): Long = ffiCall { ffi.markPushedJson(acksJson) }

    fun lastServerSeq(): Long? = ffiCall { ffi.lastServerSeq() }

    fun setLastServerSeq(seq: Long) = ffiCall { ffi.setLastServerSeq(seq) }

    fun metaGet(key: String): String? = ffiCall { ffi.metaGet(key) }

    fun metaSet(key: String, value: String) = ffiCall { ffi.metaSet(key, value) }

    fun importLegacySnapshotJson(snapshotJson: String, nowMs: Long): EventImportReport =
        ffiCall { ffi.importLegacySnapshotJson(snapshotJson, nowMs) }.toDomain()

    fun listReminders(
        userId: String,
        kind: ReminderKind?,
        includeInactive: Boolean,
    ): List<Reminder> =
        ffiCall { ffi.listReminders(userId, kind?.toFfi(), includeInactive) }.map(FfiReminder::toDomain)

    fun listRemindersForProfile(
        userId: String,
        profileId: String? = null,
        kind: ReminderKind? = null,
        includeInactive: Boolean = false,
    ): List<Reminder> =
        ffiCall { ffi.listRemindersForProfile(userId, profileId, kind?.toFfi(), includeInactive) }.map(FfiReminder::toDomain)

    fun listProfiles(userId: String, includeArchived: Boolean = false): List<Profile> =
        ffiCall { ffi.listProfiles(userId, includeArchived) }.map(FfiProfile::toDomain)

    fun getProfile(userId: String, profileId: String): Profile? =
        ffiCall { ffi.getProfile(userId, profileId) }?.toDomain()

    fun getReminder(id: String): Reminder? =
        ffiCall { ffi.getReminder(id) }?.toDomain()

    fun getReminderRxcui(id: String): String? =
        ffiCall { ffi.getReminderRxcui(id) }

    fun listInstances(
        userId: String,
        reminderId: String?,
        reminderKind: ReminderKind?,
        since: Long?,
        until: Long?,
        status: InstanceStatus?,
    ): List<ReminderInstance> =
        ffiCall {
            ffi.listInstances(
                userId = userId,
                reminderId = reminderId,
                reminderKind = reminderKind?.toFfi(),
                since = since,
                until = until,
                status = status?.toFfi(),
            )
        }.map(FfiReminderInstance::toDomain)

    fun getInstance(id: String): ReminderInstance? =
        ffiCall { ffi.getInstance(id) }?.toDomain()

    fun allInstancesForOccurrence(
        userId: String,
        reminderId: String,
        scheduledTime: Long,
    ): List<ReminderInstance> =
        ffiCall { ffi.allInstancesForOccurrence(userId, reminderId, scheduledTime) }
            .map(FfiReminderInstance::toDomain)

    fun pendingInstancesThrough(userId: String, through: Long): List<ReminderInstance> =
        ffiCall { ffi.pendingInstancesThrough(userId, through) }
            .map(FfiReminderInstance::toDomain)

    fun lastCompletedFor(userId: String, reminderId: String): ReminderInstance? =
        ffiCall { ffi.lastCompletedFor(userId, reminderId) }?.toDomain()

    fun activeAnswerEventIds(instanceId: String): List<String> =
        ffiCall { ffi.activeAnswerEventIds(instanceId) }

    fun listNotices(userId: String, resolution: NoticeResolution?): List<Notice> =
        ffiCall { ffi.listNotices(userId, resolution?.toFfi()) }.map(FfiNotice::toDomain)

    fun getNotice(id: String): Notice? =
        ffiCall { ffi.getNotice(id) }?.toDomain()

    fun findNoticeByExternalId(userId: String, externalId: String): Notice? =
        ffiCall { ffi.findNoticeByExternalId(userId, externalId) }?.toDomain()

    fun listWatchSources(userId: String): List<WatchedSource> =
        ffiCall { ffi.listWatchSources(userId) }.map(FfiWatchedSource::toDomain)

    fun getWatchSource(id: String): WatchedSource? =
        ffiCall { ffi.getWatchSource(id) }?.toDomain()

    fun watchedEmails(userId: String): List<String> =
        ffiCall { ffi.watchedEmails(userId) }

    fun upsertSpacingRule(rule: SpacingRule, nowMs: Long): String =
        ffiCall { ffi.upsertSpacingRule(rule.toFfi(), nowMs) }

    fun deleteSpacingRule(ruleId: String, deletedAt: Long, nowMs: Long): String =
        ffiCall { ffi.deleteSpacingRule(ruleId, deletedAt, nowMs) }

    fun listSpacingRules(
        userId: String,
        profileId: String? = null,
        includeInactive: Boolean = false,
    ): List<SpacingRule> =
        ffiCall { ffi.listSpacingRules(userId, profileId, includeInactive) }.map(FfiSpacingRule::toDomain)

    fun getSpacingRule(id: String): SpacingRule? =
        ffiCall { ffi.getSpacingRule(id) }?.toDomain()

    fun upsertPlan(plan: Plan, nowMs: Long): String =
        ffiCall { ffi.upsertPlan(plan.toFfi(), nowMs) }

    fun deletePlan(planId: String, deletedAt: Long, nowMs: Long): String =
        ffiCall { ffi.deletePlan(planId, deletedAt, nowMs) }

    fun listPlans(
        userId: String,
        profileId: String? = null,
        includeInactive: Boolean = false,
    ): List<Plan> =
        ffiCall { ffi.listPlans(userId, profileId, includeInactive) }.map(FfiPlan::toDomain)

    fun getPlan(id: String): Plan? =
        ffiCall { ffi.getPlan(id) }?.toDomain()

    fun applyPlanProposals(
        proposals: List<PlanProposal>,
        updatedAt: Long,
        nowMs: Long,
    ): List<String> =
        ffiCall { ffi.applyPlanProposals(proposals.map(PlanProposal::toFfi), updatedAt, nowMs) }

    fun upsertTemplate(template: Template, nowMs: Long): String =
        ffiCall { ffi.upsertTemplate(template.toFfi(), nowMs) }

    fun deleteTemplate(templateId: String, deletedAt: Long, nowMs: Long): String =
        ffiCall { ffi.deleteTemplate(templateId, deletedAt, nowMs) }

    fun listTemplates(userId: String, kind: ReminderKind? = null): List<Template> =
        ffiCall { ffi.listTemplates(userId, kind?.toFfi()) }.map(FfiTemplate::toDomain)

    fun getTemplate(id: String): Template? =
        ffiCall { ffi.getTemplate(id) }?.toDomain()

    override fun close() {
        ffi.close()
    }
}
