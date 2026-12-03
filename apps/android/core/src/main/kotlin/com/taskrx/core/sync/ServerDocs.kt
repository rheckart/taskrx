package com.taskrx.core.sync

import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement
import uniffi.taskrx_core.ServerInstance as FfiServerInstance
import uniffi.taskrx_core.ServerNotice as FfiServerNotice
import uniffi.taskrx_core.ServerWatchedSource as FfiServerWatchedSource
import uniffi.taskrx_core.instanceToPulled as ffiInstanceToPulled
import uniffi.taskrx_core.instanceToPulledWith as ffiInstanceToPulledWith
import uniffi.taskrx_core.noticeToPulled as ffiNoticeToPulled
import uniffi.taskrx_core.parentLocalIds as ffiParentLocalIds
import uniffi.taskrx_core.serverReminderToPulled as ffiServerReminderToPulled
import uniffi.taskrx_core.watchedSourceToPulled as ffiWatchedSourceToPulled

data class PulledReminder(
    val reminder: Reminder,
    val convexId: String,
    val rxcui: String?,
)

data class PulledReminderInstance(
    val instance: ReminderInstance,
    val convexId: String,
)

data class PulledNotice(
    val notice: Notice,
    val convexId: String,
)

data class PulledWatchedSource(
    val source: WatchedSource,
    val convexId: String,
)

@Serializable
data class ServerReminder(
    @SerialName("_id") val id: String,
    @SerialName("_creationTime") val creationTime: Double = 0.0,
    val localId: String,
    val userId: String,
    val kind: String,
    val name: String,
    val rxcui: String? = null,
    val dosage: String? = null,
    val instructions: String? = null,
    val schedule: JsonElement,
    val priority: String,
    val tags: List<String> = emptyList(),
    val pillsRemaining: Double? = null,
    val pillsPerDose: Double? = null,
    val refillReminderDays: Double? = null,
    val caregiverIds: List<String> = emptyList(),
    val active: Boolean,
    val createdAt: Double,
    val updatedAt: Double,
    val deletedAt: Double? = null,
    val pauses: JsonElement? = null,
    val overrides: JsonElement? = null,
    val noticeRules: JsonElement? = null,
)

@Serializable
data class ServerInstance(
    @SerialName("_id") val id: String,
    @SerialName("_creationTime") val creationTime: Double = 0.0,
    val localId: String,
    val userId: String,
    val reminderId: String,
    val reminderKind: String,
    val scheduledTime: Double,
    val status: String,
    val completedAt: Double? = null,
    val snoozedUntil: Double? = null,
    val snoozeCount: Double = 0.0,
    val notes: String? = null,
    val createdAt: Double,
    val updatedAt: Double,
)

@Serializable
data class ServerNotice(
    @SerialName("_id") val id: String,
    val localId: String,
    val userId: String,
    val sourceKind: String,
    val sourceValue: String,
    val title: String,
    val sentence: String? = null,
    val receivedAt: Double,
    val externalId: String? = null,
    val resolution: String,
    val resolvedAt: Double? = null,
    val createdAt: Double,
    val updatedAt: Double,
)

@Serializable
data class ServerWatchedSource(
    @SerialName("_id") val id: String,
    val localId: String,
    val userId: String,
    val kind: String,
    val value: String,
    val label: String,
    val createdAt: Double,
    val updatedAt: Double,
)

private fun ServerInstance.toFfi(): FfiServerInstance =
    FfiServerInstance(
        id = id,
        localId = localId,
        userId = userId,
        reminderId = reminderId,
        reminderKind = reminderKind,
        scheduledTime = scheduledTime,
        status = status,
        completedAt = completedAt,
        snoozedUntil = snoozedUntil,
        snoozeCount = snoozeCount,
        notes = notes,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

private fun ServerNotice.toFfi(): FfiServerNotice =
    FfiServerNotice(
        id = id,
        localId = localId,
        userId = userId,
        sourceKind = sourceKind,
        sourceValue = sourceValue,
        title = title,
        sentence = sentence,
        receivedAt = receivedAt,
        externalId = externalId,
        resolution = resolution,
        resolvedAt = resolvedAt,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

private fun ServerWatchedSource.toFfi(): FfiServerWatchedSource =
    FfiServerWatchedSource(
        id = id,
        localId = localId,
        userId = userId,
        kind = kind,
        value = value,
        label = label,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

object ServerDocs {
    private val json = Json { ignoreUnknownKeys = true }

    fun reminders(list: JsonElement): List<ServerReminder> = json.decodeFromJsonElement(list)

    fun instances(list: JsonElement): List<ServerInstance> = json.decodeFromJsonElement(list)

    fun notices(list: JsonElement): List<ServerNotice> = json.decodeFromJsonElement(list)

    fun watchSources(list: JsonElement): List<ServerWatchedSource> = json.decodeFromJsonElement(list)

    fun toPulled(doc: ServerReminder): PulledReminder? =
        ffiCall { ffiServerReminderToPulled(json.encodeToString(ServerReminder.serializer(), doc)) }
            ?.let { PulledReminder(it.reminder.toDomain(), it.convexId, it.rxcui) }

    fun parentLocalIds(reminders: List<ServerReminder>): Map<String, String> =
        ffiCall { ffiParentLocalIds(json.encodeToString(ListSerializer(ServerReminder.serializer()), reminders)) }

    fun toPulled(doc: ServerInstance, parents: Map<String, String>): PulledReminderInstance? =
        ffiInstanceToPulledWith(doc.toFfi(), parents)
            ?.let { PulledReminderInstance(it.instance.toDomain(), it.convexId) }

    fun toPulled(doc: ServerInstance, localReminderId: String): PulledReminderInstance? =
        ffiInstanceToPulled(doc.toFfi(), localReminderId)
            ?.let { PulledReminderInstance(it.instance.toDomain(), it.convexId) }

    fun toPulled(doc: ServerNotice): PulledNotice? =
        ffiNoticeToPulled(doc.toFfi())?.let { PulledNotice(it.notice.toDomain(), it.convexId) }

    fun toPulled(doc: ServerWatchedSource): PulledWatchedSource? =
        ffiWatchedSourceToPulled(doc.toFfi())?.let { PulledWatchedSource(it.source.toDomain(), it.convexId) }
}
