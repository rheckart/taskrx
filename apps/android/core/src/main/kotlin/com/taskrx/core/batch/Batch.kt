package com.taskrx.core.batch

import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.timeline.TimelineRow
import uniffi.taskrx_core.BatchAction as FfiBatchAction
import uniffi.taskrx_core.TimelineRow as FfiTimelineRow
import uniffi.taskrx_core.batchActionFromWire
import uniffi.taskrx_core.batchNotificationId as ffiBatchNotificationId
import uniffi.taskrx_core.batchSlots as ffiBatchSlots
import uniffi.taskrx_core.batchText as ffiBatchText

/** Two doses at one moment is already a batch: one tap beats two. */
const val MIN_BATCH_SIZE: Int = 2

/** What a batch button does to every dose in the batch. */
enum class BatchAction(val wire: String) {
    Take("take"),
    Snooze("snooze"),
    Skip("skip"),
    ;

    companion object {
        /** `null` for a word nobody sent, so a stray intent does nothing. */
        fun fromWire(wire: String?): BatchAction? =
            batchActionFromWire(wire)?.let {
                when (it) {
                    FfiBatchAction.TAKE -> Take
                    FfiBatchAction.SNOOZE -> Snooze
                    FfiBatchAction.SKIP -> Skip
                }
            }
    }
}

/** The moments on a day that hold a batch: answerable medication doses grouped by scheduled moment. */
fun batchSlots(rows: List<TimelineRow>): Map<Long, List<TimelineRow>> =
    ffiBatchSlots(rows.map(TimelineRow::toFfi)).associate { it.scheduledTime to it.rows.map(FfiTimelineRow::toDomain) }

/** The id of the one notification that stands for every dose due at [scheduledTime]. */
fun batchNotificationId(scheduledTime: Long): String = ffiBatchNotificationId(scheduledTime)

data class BatchText(val title: String, val body: String)

/** The words on a batch notification: how many, and which. */
fun batchText(names: List<String>): BatchText = ffiBatchText(names).let { BatchText(it.title, it.body) }
