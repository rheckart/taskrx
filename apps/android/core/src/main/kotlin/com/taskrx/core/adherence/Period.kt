package com.taskrx.core.adherence

import com.taskrx.core.internal.ffiCall
import java.time.ZoneId
import uniffi.taskrx_core.adherencePeriod as ffiAdherencePeriod

/** Seven-day adherence window, matching the Missed sweep lookback. */
const val ADHERENCE_PERIOD_DAYS = 7

/** A `[fromMs, toMs]` pair in the shape [computeAdherence] reads. */
data class AdherencePeriod(val fromMs: Long, val toMs: Long)

/** The [days] local calendar days ending with the one [now] falls in, delegated to `taskrx_core`. */
fun adherencePeriod(
    now: Long,
    days: Int,
    zone: ZoneId = ZoneId.systemDefault(),
): AdherencePeriod =
    ffiCall { ffiAdherencePeriod(now, days, zone.id) }.let { AdherencePeriod(it.fromMs, it.toMs) }
