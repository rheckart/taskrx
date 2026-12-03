package com.taskrx.core.catchup

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.sweep.SWEEP_LOOKBACK_MS
import com.taskrx.core.timeline.TimelineRow
import java.time.ZoneId
import uniffi.taskrx_core.TimelineRow as FfiTimelineRow
import uniffi.taskrx_core.catchUpDays as ffiCatchUpDays
import uniffi.taskrx_core.catchUpSlots as ffiCatchUpSlots
import uniffi.taskrx_core.needsCatchUp as ffiNeedsCatchUp

/** How far back Catch up reaches: the sweep's own lookback. */
const val CATCH_UP_WINDOW_MS: Long = SWEEP_LOOKBACK_MS

/** One local day's unanswered rows, oldest moment first. */
data class CatchUpDay(val dayStart: Long, val rows: List<TimelineRow>)

/** The rows that need an answer: Missed ones. */
fun needsCatchUp(rows: List<TimelineRow>): List<TimelineRow> =
    ffiNeedsCatchUp(rows.map(TimelineRow::toFfi)).map(FfiTimelineRow::toDomain)

/** [rows] grouped by the local day they were scheduled on, newest day first. */
fun catchUpDays(rows: List<TimelineRow>, zone: ZoneId): List<CatchUpDay> =
    ffiCall { ffiCatchUpDays(rows.map(TimelineRow::toFfi), zone.id) }
        .map { CatchUpDay(it.dayStart, it.rows.map(FfiTimelineRow::toDomain)) }

/** [rows] grouped by the moment they were due. */
fun catchUpSlots(rows: List<TimelineRow>): Map<Long, List<TimelineRow>> =
    ffiCatchUpSlots(rows.map(TimelineRow::toFfi)).associate { it.scheduledTime to it.rows.map(FfiTimelineRow::toDomain) }
