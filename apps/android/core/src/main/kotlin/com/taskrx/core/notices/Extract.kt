package com.taskrx.core.notices

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import uniffi.taskrx_core.FfiReadDate
import uniffi.taskrx_core.readDateMoment as ffiReadDateMoment
import uniffi.taskrx_core.readNoticeDate as ffiReadNoticeDate

/** The time a notice's date takes when the notice names none: the parser's default. */
val DEFAULT_NOTICE_TIME: LocalTime = LocalTime.of(9, 0)

/** Why a sentence yielded no date. Each is a different sentence to show the person. */
enum class UnreadReason {
    NoDate,
    Ambiguous,
    Competing,
    Impossible,
}

sealed interface ReadDate {
    data class Found(
        val date: LocalDate,
        val time: LocalTime?,
        val matchedText: String,
    ) : ReadDate {
        /** The instant this reading names, using [fallback] when the sentence named no time. */
        fun moment(zone: ZoneId, fallback: LocalTime = DEFAULT_NOTICE_TIME): Long =
            ffiCall { ffiReadDateMoment(date.toFfi(), time?.toFfi(), fallback.toFfi(), zone.id) }
    }

    data class Unread(val reason: UnreadReason) : ReadDate
}

/** Reads the one date [text] names, as of [now] in [zone], delegated to `taskrx_core`. */
fun readNoticeDate(text: String, now: Long, zone: ZoneId = ZoneId.systemDefault()): ReadDate =
    when (val reading = ffiCall { ffiReadNoticeDate(text, now, zone.id) }) {
        is FfiReadDate.Found ->
            ReadDate.Found(
                date = reading.date.toDomain(),
                time = reading.time?.toDomain(),
                matchedText = reading.matchedText,
            )
        is FfiReadDate.Unread -> ReadDate.Unread(reading.reason.toDomain())
    }
