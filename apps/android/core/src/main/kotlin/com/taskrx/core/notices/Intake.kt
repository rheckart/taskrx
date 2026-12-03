package com.taskrx.core.notices

import com.taskrx.core.internal.ffiCall
import java.time.ZoneId
import uniffi.taskrx_core.keptNoticeSentence as ffiKeptNoticeSentence
import uniffi.taskrx_core.noticeSentences as ffiNoticeSentences

/** At most this many sentences are ever offered to the reader: more is a body, not a notice. */
const val MAX_NOTICE_SENTENCES: Int = 2

/** The sentences of [body], trimmed, with empties dropped. */
fun noticeSentences(body: String): List<String> = ffiNoticeSentences(body)

/** The text a Notice keeps from one message, delegated to `taskrx_core`. */
fun keptNoticeSentence(body: String, title: String, now: Long, zone: ZoneId): String? =
    ffiCall { ffiKeptNoticeSentence(body, title, now, zone.id) }
