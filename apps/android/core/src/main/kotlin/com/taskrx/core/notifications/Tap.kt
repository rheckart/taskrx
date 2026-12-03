package com.taskrx.core.notifications

import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.answerRoute as ffiAnswerRoute
import uniffi.taskrx_core.resolveTap as ffiResolveTap
import uniffi.taskrx_core.tapOutcomeLogLine as ffiTapOutcomeLogLine

/** The answer screen's route, kept at the Expo app's path so the deep link stays the same. */
const val ANSWER_ROUTE: String = "dose/log"

data class TapTarget(val reminderId: String, val scheduledTime: Long)

@JvmDefaultWithoutCompatibility
sealed interface TapOutcome {
    val logLine: String
        get() = ffiTapOutcomeLogLine(toFfi())

    data class Ignored(val action: String?) : TapOutcome

    data object NoUsableData : TapOutcome

    data class Navigate(val target: TapTarget, val route: String) : TapOutcome

    data class Open(val route: String) : TapOutcome
}

/** `dose/log?reminderId=..&scheduledTime=..` */
fun answerRoute(target: TapTarget): String = ffiAnswerRoute(target.toFfi())

fun resolveTap(
    isPress: Boolean,
    action: String?,
    reminderId: String?,
    medicationId: String?,
    scheduledTime: String?,
): TapOutcome = ffiResolveTap(isPress, action, reminderId, medicationId, scheduledTime).toDomain()
