package com.taskrx.core.parser

import com.taskrx.core.domain.Reminder
import com.taskrx.core.internal.toDomain
import uniffi.taskrx_core.ParseReminderOptions as FfiParseReminderOptions
import uniffi.taskrx_core.parseReminder as ffiParseReminder

data class ParseReminderOptions(
    val id: String,
    val userId: String,
    val now: Long,
)

data class ReminderParseResult(
    val reminder: Reminder?,
    val unparsedTokens: List<String>,
    val errors: List<String>,
)

/** Parses [input] into a [Reminder] plus any unplaced tokens, delegated to `taskrx_core`. */
fun parseReminder(input: String, options: ParseReminderOptions): ReminderParseResult =
    ffiParseReminder(
        input = input,
        options = FfiParseReminderOptions(options.id, options.userId, options.now),
    ).let {
        ReminderParseResult(
            reminder = it.reminder?.toDomain(),
            unparsedTokens = it.unparsedTokens,
            errors = it.errors,
        )
    }
