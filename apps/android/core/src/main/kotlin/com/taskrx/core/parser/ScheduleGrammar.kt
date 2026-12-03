package com.taskrx.core.parser

import uniffi.taskrx_core.ScheduleParseResult as FfiScheduleParseResult
import uniffi.taskrx_core.isGrammarToken as ffiIsGrammarToken
import uniffi.taskrx_core.parseScheduleGrammar as ffiParseScheduleGrammar

sealed interface ScheduleParseResult {
    data class Success(
        val daysOfWeek: List<Int>?,
        val times: List<String>,
    ) : ScheduleParseResult

    data class Failure(
        val error: String,
        val unparseableTokens: List<String>,
    ) : ScheduleParseResult
}

/** True when a token looks like schedule grammar rather than free text. */
fun isGrammarToken(token: String): Boolean = ffiIsGrammarToken(token)

/** Parse a schedule phrase into days and times via `taskrx_core`. */
fun parseScheduleGrammar(input: String?): ScheduleParseResult =
    when (val result = ffiParseScheduleGrammar(input)) {
        is FfiScheduleParseResult.Success -> ScheduleParseResult.Success(result.daysOfWeek, result.times)
        is FfiScheduleParseResult.Failure -> ScheduleParseResult.Failure(result.error, result.unparseableTokens)
    }
