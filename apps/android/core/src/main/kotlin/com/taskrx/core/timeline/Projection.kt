package com.taskrx.core.timeline

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.TimelineRow as FfiTimelineRow
import uniffi.taskrx_core.TimelineWindow as FfiTimelineWindow
import uniffi.taskrx_core.projectTimeline as ffiProjectTimeline
import uniffi.taskrx_core.timelineRowKey as ffiTimelineRowKey

/** Inclusive `[start, end]` window for timeline projection. */
data class TimelineWindow(val start: Long, val end: Long)

data class TimelineRow(
    val reminderId: String,
    /** `null` until the moment has been answered and an Instance exists. */
    val instanceId: String?,
    val name: String,
    val dosage: String?,
    val kind: ReminderKind,
    val scheduledTime: Long,
    /** `pending` for an Occurrence with no Instance behind it. */
    val status: InstanceStatus,
    val snoozedUntil: Long?,
    val isNext: Boolean,
    val completedAt: Long? = null,
    val doseUnits: Double? = null,
    val profileId: String = DEFAULT_PROFILE_ID,
)

data class ProjectTimelineInput(
    val reminders: List<Reminder>,
    val instances: List<ReminderInstance>,
    val window: TimelineWindow,
    val now: Long,
    /** The zone the Schedules' wall-clock times are read in. */
    val zone: ZoneId = ZoneId.systemDefault(),
    val maxOccurrencesPerReminder: Int = DEFAULT_MAX_OCCURRENCES_PER_REMINDER,
)

private const val DEFAULT_MAX_OCCURRENCES_PER_REMINDER = 64

/** Reminder and scheduled time together — the deduplication key. */
fun timelineRowKey(reminderId: String, scheduledTime: Long): String =
    ffiTimelineRowKey(reminderId, scheduledTime)

/** Projects [input] into chronological timeline rows via `taskrx_core`. */
fun projectTimeline(input: ProjectTimelineInput): List<TimelineRow> =
    ffiCall {
        ffiProjectTimeline(
            reminders = input.reminders.map(Reminder::toFfi),
            instances = input.instances.map(ReminderInstance::toFfi),
            window = FfiTimelineWindow(input.window.start, input.window.end),
            now = input.now,
            zoneId = input.zone.id,
            maxOccurrencesPerReminder = input.maxOccurrencesPerReminder.toLong(),
        )
    }.map(FfiTimelineRow::toDomain)
