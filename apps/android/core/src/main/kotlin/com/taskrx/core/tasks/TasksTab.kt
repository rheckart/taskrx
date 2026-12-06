package com.taskrx.core.tasks

import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toFfi
import com.taskrx.core.timeline.TimelineWindow
import java.time.ZoneId
import uniffi.taskrx_core.assembleTasksTab as ffiAssembleTasksTab
import uniffi.taskrx_core.taskWindow as ffiTaskWindow

/** The most moments one Reminder may contribute to the Tasks tab's window. */
const val TASK_WINDOW_MAX_OCCURRENCES = 512

/** The window the Tasks tab projects: the start of the local day seven back to the end of day +7. */
fun taskWindow(now: Long, zone: ZoneId): TimelineWindow =
    ffiCall { ffiTaskWindow(now, zone.id) }.let { TimelineWindow(it.start, it.end) }

data class TasksTabInput(
    val reminders: List<Reminder>,
    val instances: List<ReminderInstance>,
    val olderInstances: List<ReminderInstance>,
    val now: Long,
    val zone: ZoneId,
)

/** The Tasks tab's sections, from what is stored and what the Schedules predict. */
fun assembleTasksTab(input: TasksTabInput): TaskSections =
    ffiCall {
        ffiAssembleTasksTab(
            reminders = input.reminders.map(Reminder::toFfi),
            instances = input.instances.map(ReminderInstance::toFfi),
            olderInstances = input.olderInstances.map(ReminderInstance::toFfi),
            now = input.now,
            zoneId = input.zone.id,
        )
    }.toDomain()
