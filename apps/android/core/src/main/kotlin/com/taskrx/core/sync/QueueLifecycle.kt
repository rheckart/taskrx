package com.taskrx.core.sync

import uniffi.taskrx_core.QueueFailureOutcome as FfiOutcome
import uniffi.taskrx_core.QueuePhase as FfiPhase
import uniffi.taskrx_core.afterFailure as ffiAfterFailure
import uniffi.taskrx_core.queuePhase as ffiQueuePhase

/** The persisted phase of a queued change. */
enum class QueuePhase {
    Waiting,
    DeadLettered,
}

/** What a failed attempt means for the entry. */
sealed interface QueueFailureOutcome {
    val attempts: Int
    val pauseMs: Long

    data class Retry(override val attempts: Int, override val pauseMs: Long) : QueueFailureOutcome
    data class DeadLetter(override val attempts: Int, override val pauseMs: Long) : QueueFailureOutcome
}

/** The phase a stored `dead_letter` flag represents. */
fun queuePhase(deadLetter: Boolean): QueuePhase =
    when (ffiQueuePhase(deadLetter)) {
        FfiPhase.WAITING -> QueuePhase.Waiting
        FfiPhase.DEAD_LETTERED -> QueuePhase.DeadLettered
    }

/** What happens after an entry that had [attemptsBefore] failures fails once more. */
fun afterFailure(attemptsBefore: Int): QueueFailureOutcome =
    when (val outcome = ffiAfterFailure(attemptsBefore)) {
        is FfiOutcome.Retry -> QueueFailureOutcome.Retry(outcome.attempts, outcome.pauseMs)
        is FfiOutcome.DeadLetter -> QueueFailureOutcome.DeadLetter(outcome.attempts, outcome.pauseMs)
    }
