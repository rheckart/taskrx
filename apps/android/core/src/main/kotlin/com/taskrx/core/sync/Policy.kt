package com.taskrx.core.sync

import uniffi.taskrx_core.backoffMillis as ffiBackoffMillis
import uniffi.taskrx_core.isDeadLetterDue as ffiIsDeadLetterDue

const val MAX_ATTEMPTS: Int = 5
const val BACKOFF_BASE_MS: Long = 1_000
const val BACKOFF_MAX_MS: Long = 30_000

/** Milliseconds to wait before retrying after [attempts] consecutive failures. */
fun backoffMillis(attempts: Int): Long = ffiBackoffMillis(attempts)

/** Whether a failure after [attemptsBefore] prior failures reaches [MAX_ATTEMPTS] and should dead-letter. */
fun isDeadLetterDue(attemptsBefore: Int): Boolean = ffiIsDeadLetterDue(attemptsBefore)
