package com.taskrx.core.parser

import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.isSavableDraft as ffiIsSavableDraft
import uniffi.taskrx_core.readPhrase as ffiReadPhrase
import uniffi.taskrx_core.withKind as ffiWithKind
import uniffi.taskrx_core.withName as ffiWithName

/** The fields a person reviews and corrects before a Reminder is written. */
data class ReminderDraft(
    val kind: ReminderKind,
    val name: String,
    val schedule: ScheduleTimes,
    val priority: Priority,
    val dosage: String?,
    val instructions: String?,
    val pillsRemaining: Double?,
    val pillsPerDose: Double?,
    val refillReminderDays: Int?,
    val rxcui: String?,
    val unparsedTokens: List<String>,
)

data class ReadPhraseOptions(
    /** Unix ms. Anchors an `every N hours` schedule; see [ParseReminderOptions]. */
    val now: Long,
)

data class PhraseReading(
    val understood: Boolean,
    val draft: ReminderDraft,
    val reasons: List<String>,
)

/** Reads [phrase] into a draft, along with whether the parser understood it, via `taskrx_core`. */
fun readPhrase(phrase: String, options: ReadPhraseOptions): PhraseReading =
    ffiReadPhrase(phrase, options.now).let {
        PhraseReading(
            understood = it.understood,
            draft = it.draft.toDomain(),
            reasons = it.reasons,
        )
    }

/** Re-Kinds a draft, dropping what the new Kind cannot carry. */
fun withKind(draft: ReminderDraft, kind: ReminderKind): ReminderDraft =
    ffiWithKind(draft.toFfi(), kind.toFfi()).toDomain()

/** Renames a draft, dropping the RxNorm identity attached to the old name. */
fun withName(draft: ReminderDraft, name: String): ReminderDraft =
    ffiWithName(draft.toFfi(), name).toDomain()

/** Whether a draft can be written as a Reminder. */
fun isSavableDraft(draft: ReminderDraft): Boolean =
    ffiIsSavableDraft(draft.toFfi())
