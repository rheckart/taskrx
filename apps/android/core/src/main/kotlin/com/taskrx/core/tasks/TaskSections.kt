package com.taskrx.core.tasks

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.timeline.TimelineRow
import java.time.ZoneId
import uniffi.taskrx_core.TaskSections as FfiTaskSections
import uniffi.taskrx_core.TimelineRow as FfiTimelineRow
import uniffi.taskrx_core.sectionTasks as ffiSectionTasks

/** One local day of Upcoming rows, oldest day first. */
data class UpcomingDay(val dayStart: Long, val rows: List<TimelineRow>)

/** The Tasks tab: what is overdue, what is due today, and the week ahead. */
data class TaskSections(
    val overdue: List<TimelineRow>,
    val dueToday: List<TimelineRow>,
    val upcoming: List<UpcomingDay>,
)

internal fun FfiTaskSections.toDomain(): TaskSections =
    TaskSections(
        overdue = overdue.map(FfiTimelineRow::toDomain),
        dueToday = dueToday.map(FfiTimelineRow::toDomain),
        upcoming = upcoming.map { UpcomingDay(it.dayStart, it.rows.map(FfiTimelineRow::toDomain)) },
    )

/** The three sections for the Tasks tab, delegated to `taskrx_core`. */
fun sectionTasks(
    rows: List<TimelineRow>,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): TaskSections =
    ffiCall { ffiSectionTasks(rows.map(TimelineRow::toFfi), now, zone.id) }.toDomain()
