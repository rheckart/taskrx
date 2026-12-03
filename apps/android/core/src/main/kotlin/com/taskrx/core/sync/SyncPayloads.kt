package com.taskrx.core.sync

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.parseJsonObject
import com.taskrx.core.internal.toFfi
import kotlinx.serialization.json.JsonObject
import uniffi.taskrx_core.SyncInstancePayloadInput
import uniffi.taskrx_core.SyncNoticePayloadInput
import uniffi.taskrx_core.SyncReminderPayloadInput
import uniffi.taskrx_core.SyncWatchSourcePayloadInput
import uniffi.taskrx_core.instancePayload as ffiInstancePayload
import uniffi.taskrx_core.noticeDeletePayload as ffiNoticeDeletePayload
import uniffi.taskrx_core.noticePayload as ffiNoticePayload
import uniffi.taskrx_core.reminderDeletePayload as ffiReminderDeletePayload
import uniffi.taskrx_core.reminderPayload as ffiReminderPayload
import uniffi.taskrx_core.watchSourceDeletePayload as ffiWatchSourceDeletePayload
import uniffi.taskrx_core.watchSourcePayload as ffiWatchSourcePayload

/** Payload shapes written into `sync_queue`, delegated to `taskrx_core`. */
object SyncPayloads {
    fun scheduleForServer(schedule: ScheduleTimes): JsonObject = scheduleToServer(schedule)

    @Suppress("LongParameterList")
    fun reminder(
        localId: String,
        userId: String,
        kind: ReminderKind,
        name: String,
        rxcui: String?,
        dosage: String?,
        instructions: String?,
        schedule: ScheduleTimes,
        priority: Priority?,
        tags: List<String>?,
        pillsRemaining: Double?,
        pillsPerDose: Double?,
        refillReminderDays: Int?,
        caregiverIds: List<String>?,
        active: Boolean,
        createdAt: Long,
        updatedAt: Long,
        pauses: List<PauseWindow>? = null,
        overrides: List<OccurrenceOverride>? = null,
        noticeRules: List<NoticeRule>? = null,
    ): JsonObject =
        parseJsonObject(
            ffiCall {
                ffiReminderPayload(
                    SyncReminderPayloadInput(
                        localId = localId,
                        userId = userId,
                        kind = kind.toFfi(),
                        name = name,
                        rxcui = rxcui,
                        dosage = dosage,
                        instructions = instructions,
                        schedule = schedule.toFfi(),
                        priority = priority?.toFfi(),
                        tags = tags,
                        pillsRemaining = pillsRemaining,
                        pillsPerDose = pillsPerDose,
                        refillReminderDays = refillReminderDays,
                        caregiverIds = caregiverIds,
                        active = active,
                        createdAt = createdAt,
                        updatedAt = updatedAt,
                        pauses = pauses?.map(PauseWindow::toFfi),
                        overrides = overrides?.map(OccurrenceOverride::toFfi),
                        noticeRules = noticeRules?.map(NoticeRule::toFfi),
                    ),
                )
            },
        )

    fun reminderDelete(localId: String, userId: String, deletedAt: Long): JsonObject =
        parseJsonObject(ffiCall { ffiReminderDeletePayload(localId, userId, deletedAt) })

    fun notice(
        localId: String,
        userId: String,
        sourceKind: SourceKind,
        sourceValue: String,
        title: String,
        sentence: String?,
        receivedAt: Long,
        externalId: String?,
        resolution: NoticeResolution,
        resolvedAt: Long?,
        createdAt: Long,
        updatedAt: Long,
    ): JsonObject =
        parseJsonObject(
            ffiCall {
                ffiNoticePayload(
                    SyncNoticePayloadInput(
                        localId = localId,
                        userId = userId,
                        sourceKind = sourceKind.toFfi(),
                        sourceValue = sourceValue,
                        title = title,
                        sentence = sentence,
                        receivedAt = receivedAt,
                        externalId = externalId,
                        resolution = resolution.toFfi(),
                        resolvedAt = resolvedAt,
                        createdAt = createdAt,
                        updatedAt = updatedAt,
                    ),
                )
            },
        )

    fun watchSource(
        localId: String,
        userId: String,
        kind: SourceKind,
        value: String,
        label: String,
        createdAt: Long,
        updatedAt: Long,
    ): JsonObject =
        parseJsonObject(
            ffiCall {
                ffiWatchSourcePayload(
                    SyncWatchSourcePayloadInput(
                        localId = localId,
                        userId = userId,
                        kind = kind.toFfi(),
                        value = value,
                        label = label,
                        createdAt = createdAt,
                        updatedAt = updatedAt,
                    ),
                )
            },
        )

    fun noticeDelete(userId: String, deletedAt: Long, convexId: String? = null): JsonObject =
        parseJsonObject(ffiCall { ffiNoticeDeletePayload(userId, deletedAt, convexId) })

    fun watchSourceDelete(userId: String, deletedAt: Long, convexId: String? = null): JsonObject =
        parseJsonObject(ffiCall { ffiWatchSourceDeletePayload(userId, deletedAt, convexId) })

    @Suppress("LongParameterList")
    fun instance(
        localId: String,
        userId: String,
        reminderId: String,
        reminderKind: ReminderKind,
        scheduledTime: Long,
        status: InstanceStatus,
        completedAt: Long?,
        snoozedUntil: Long?,
        snoozeCount: Int,
        notes: String?,
        createdAt: Long,
        updatedAt: Long,
    ): JsonObject =
        parseJsonObject(
            ffiCall {
                ffiInstancePayload(
                    SyncInstancePayloadInput(
                        localId = localId,
                        userId = userId,
                        reminderId = reminderId,
                        reminderKind = reminderKind.toFfi(),
                        scheduledTime = scheduledTime,
                        status = status.toFfi(),
                        completedAt = completedAt,
                        snoozedUntil = snoozedUntil,
                        snoozeCount = snoozeCount,
                        notes = notes,
                        createdAt = createdAt,
                        updatedAt = updatedAt,
                    ),
                )
            },
        )
}
