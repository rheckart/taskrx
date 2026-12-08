package com.taskrx.core.batch

import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.timeline.TimelineRow
import uniffi.taskrx_core.BatchAction as FfiBatchAction
import uniffi.taskrx_core.TimelineRow as FfiTimelineRow
import uniffi.taskrx_core.batchActionFromWire
import uniffi.taskrx_core.batchNotificationId as ffiBatchNotificationId
import uniffi.taskrx_core.batchNotificationIdForGroup as ffiBatchNotificationIdForGroup
import uniffi.taskrx_core.batchNotificationIdForProfile as ffiBatchNotificationIdForProfile
import uniffi.taskrx_core.batchSlots as ffiBatchSlots
import uniffi.taskrx_core.batchSlotsWithSpacing as ffiBatchSlotsWithSpacing
import uniffi.taskrx_core.batchText as ffiBatchText
import uniffi.taskrx_core.batchTextForProfile as ffiBatchTextForProfile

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

data class BatchSlot(
    val profileId: String,
    val scheduledTime: Long,
    val rows: List<TimelineRow>,
    val batchGroup: String? = null,
)

/** The moments on a day that hold a batch, grouped by `(profileId, scheduledTime)`. */
fun batchSlotsByProfile(rows: List<TimelineRow>): List<BatchSlot> =
    ffiBatchSlots(rows.map(TimelineRow::toFfi)).map {
        BatchSlot(
            profileId = it.profileId,
            scheduledTime = it.scheduledTime,
            rows = it.rows.map(FfiTimelineRow::toDomain),
            batchGroup = it.batchGroup,
        )
    }

/** The moments on a day that hold a batch, split by active [spacingRules] per `(profileId, scheduledTime, batchGroup)`. */
fun batchSlotsWithSpacing(
    rows: List<TimelineRow>,
    spacingRules: List<SpacingRule>,
): List<BatchSlot> =
    ffiBatchSlotsWithSpacing(rows.map(TimelineRow::toFfi), spacingRules.map(SpacingRule::toFfi)).map {
        BatchSlot(
            profileId = it.profileId,
            scheduledTime = it.scheduledTime,
            rows = it.rows.map(FfiTimelineRow::toDomain),
            batchGroup = it.batchGroup,
        )
    }

/** The moments on a day that hold a batch: answerable medication doses grouped by scheduled moment. */
fun batchSlots(rows: List<TimelineRow>): Map<Long, List<TimelineRow>> =
    batchSlotsByProfile(rows).associate { it.scheduledTime to it.rows }

/** The id of the one notification that stands for every dose due at [scheduledTime]. */
fun batchNotificationId(scheduledTime: Long): String = ffiBatchNotificationId(scheduledTime)

/** Profile-scoped batch notification id for [profileId] at [scheduledTime]. */
fun batchNotificationIdForProfile(profileId: String, scheduledTime: Long): String =
    ffiBatchNotificationIdForProfile(profileId, scheduledTime)

/** Profile- and batch-group-scoped notification id for [profileId] at [scheduledTime]. */
fun batchNotificationIdForGroup(profileId: String, scheduledTime: Long, batchGroup: String?): String =
    ffiBatchNotificationIdForGroup(profileId, scheduledTime, batchGroup)

data class BatchText(val title: String, val body: String)

/** The words on a batch notification: how many, and which. */
fun batchText(names: List<String>): BatchText = ffiBatchText(names).let { BatchText(it.title, it.body) }

/** Profile-scoped batch notification words, prefixing the title only when [profileName] is set. */
fun batchTextForProfile(names: List<String>, profileName: String?): BatchText =
    ffiBatchTextForProfile(names, profileName).let { BatchText(it.title, it.body) }
