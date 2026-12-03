package com.taskrx.core.sync

import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.parseJsonObject
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import uniffi.taskrx_core.scheduleFromServer as ffiScheduleFromServer
import uniffi.taskrx_core.scheduleToServer as ffiScheduleToServer

/** Reads a server schedule, or returns null for anything malformed, delegated to `taskrx_core`. */
fun scheduleFromServer(value: JsonElement?): ScheduleTimes? =
    ffiScheduleFromServer(value?.toString())?.toDomain()

/** [schedule] in the Convex `scheduleTimesValidator` shape, delegated to `taskrx_core`. */
fun scheduleToServer(schedule: ScheduleTimes): JsonObject =
    parseJsonObject(ffiCall { ffiScheduleToServer(schedule.toFfi()) })
