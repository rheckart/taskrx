package com.taskrx.core.notices

import com.taskrx.core.internal.ffiCall
import java.time.ZoneId
import uniffi.taskrx_core.readSharedMoment as ffiReadSharedMoment

/** A suggested moment read out of shared text, for pre-filling the picker. */
data class SharedMoment(
    /** Resolved epoch ms to pre-fill the "Once" schedule picker. */
    val at: Long,
    /** The words the suggestion came from (e.g. "tomorrow at 5pm", "Dec 4"). */
    val matchedText: String,
)

/** Reads a suggested date and time from [text] as of [now] in [zone], delegated to `taskrx_core`. */
fun readSharedMoment(text: String, now: Long, zone: ZoneId = ZoneId.systemDefault()): SharedMoment? =
    ffiCall { ffiReadSharedMoment(text, now, zone.id) }?.let { SharedMoment(it.at, it.matchedText) }
