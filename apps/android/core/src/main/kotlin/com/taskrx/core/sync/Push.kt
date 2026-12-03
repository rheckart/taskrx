package com.taskrx.core.sync

import com.taskrx.core.internal.ffiMessage
import com.taskrx.core.internal.parseJsonObject
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import uniffi.taskrx_core.FfiPushCall
import uniffi.taskrx_core.TaskRxCoreException
import uniffi.taskrx_core.instanceCreateCall as ffiInstanceCreateCall
import uniffi.taskrx_core.instanceUpdateCall as ffiInstanceUpdateCall
import uniffi.taskrx_core.noticeCreateCall as ffiNoticeCreateCall
import uniffi.taskrx_core.noticeDeleteCall as ffiNoticeDeleteCall
import uniffi.taskrx_core.noticeUpdateCall as ffiNoticeUpdateCall
import uniffi.taskrx_core.reminderCreateCall as ffiReminderCreateCall
import uniffi.taskrx_core.reminderDeleteCall as ffiReminderDeleteCall
import uniffi.taskrx_core.reminderUpdateCall as ffiReminderUpdateCall
import uniffi.taskrx_core.watchSourceCreateCall as ffiWatchSourceCreateCall
import uniffi.taskrx_core.watchSourceDeleteCall as ffiWatchSourceDeleteCall
import uniffi.taskrx_core.watchSourceUpdateCall as ffiWatchSourceUpdateCall

/** One Convex function call: `module:name` and its arguments. */
data class PushCall(val function: String, val args: Map<String, Any?>)

/** The entry cannot be turned into a call. Retried like any failure, and dead-lettered at the limit. */
class PushRejected(message: String) : Exception(message)

object ConvexFunctions {
    const val REMINDERS_CREATE = "reminders:create"
    const val REMINDERS_UPDATE = "reminders:update"
    const val REMINDERS_SOFT_DELETE = "reminders:softDelete"
    const val REMINDERS_GET_BY_LOCAL_ID = "reminders:getByLocalId"
    const val REMINDERS_LIST = "reminders:list"
    const val INSTANCES_CREATE = "reminderInstances:create"
    const val INSTANCES_MARK_COMPLETED = "reminderInstances:markCompleted"
    const val INSTANCES_SNOOZE = "reminderInstances:snooze"
    const val INSTANCES_MARK_SKIPPED = "reminderInstances:markSkipped"
    const val INSTANCES_MARK_MISSED = "reminderInstances:markMissed"
    const val INSTANCES_REOPEN = "reminderInstances:reopen"
    const val INSTANCES_GET_BY_LOCAL_ID = "reminderInstances:getByLocalId"
    const val INSTANCES_LIST = "reminderInstances:list"
    const val NOTICES_CREATE = "notices:create"
    const val NOTICES_UPDATE = "notices:update"
    const val NOTICES_REMOVE = "notices:remove"
    const val NOTICES_GET_BY_LOCAL_ID = "notices:getByLocalId"
    const val NOTICES_LIST = "notices:list"
    const val WATCH_SOURCES_CREATE = "watchSources:create"
    const val WATCH_SOURCES_UPDATE = "watchSources:update"
    const val WATCH_SOURCES_REMOVE = "watchSources:remove"
    const val WATCH_SOURCES_GET_BY_LOCAL_ID = "watchSources:getByLocalId"
    const val WATCH_SOURCES_LIST = "watchSources:list"
    const val RXNORM_SEARCH = "rxnorm:search"
}

/** A JSON value as the plain Kotlin value the Convex client sends (every number -> Double). */
fun toWire(value: JsonElement): Any? =
    when (value) {
        is JsonNull -> null
        is JsonObject -> toWireObject(value)
        is JsonArray -> value.map(::toWire)
        is JsonPrimitive ->
            when {
                value.isString -> value.content
                value.content == "true" -> true
                value.content == "false" -> false
                else -> value.content.toDouble()
            }
    }

private fun toWireObject(obj: JsonObject): Map<String, Any?> = obj.mapValues { (_, element) -> toWire(element) }

private fun pushCall(block: () -> FfiPushCall): PushCall =
    try {
        val call = block()
        PushCall(call.function, toWireObject(parseJsonObject(call.argsJson)))
    } catch (e: TaskRxCoreException) {
        throw PushRejected(ffiMessage(e))
    }

fun reminderCreateCall(payload: JsonObject): PushCall = pushCall { ffiReminderCreateCall(payload.toString()) }

fun reminderUpdateCall(payload: JsonObject, convexId: String): PushCall =
    pushCall { ffiReminderUpdateCall(payload.toString(), convexId) }

fun reminderDeleteCall(convexId: String): PushCall = pushCall { ffiReminderDeleteCall(convexId) }

fun instanceCreateCall(payload: JsonObject, parentConvexId: String): PushCall =
    pushCall { ffiInstanceCreateCall(payload.toString(), parentConvexId) }

fun instanceUpdateCall(payload: JsonObject, convexId: String): PushCall =
    pushCall { ffiInstanceUpdateCall(payload.toString(), convexId) }

fun noticeCreateCall(payload: JsonObject): PushCall = pushCall { ffiNoticeCreateCall(payload.toString()) }

fun noticeUpdateCall(payload: JsonObject, convexId: String): PushCall =
    pushCall { ffiNoticeUpdateCall(payload.toString(), convexId) }

fun noticeDeleteCall(convexId: String): PushCall = pushCall { ffiNoticeDeleteCall(convexId) }

fun watchSourceCreateCall(payload: JsonObject): PushCall = pushCall { ffiWatchSourceCreateCall(payload.toString()) }

fun watchSourceUpdateCall(payload: JsonObject, convexId: String): PushCall =
    pushCall { ffiWatchSourceUpdateCall(payload.toString(), convexId) }

fun watchSourceDeleteCall(convexId: String): PushCall = pushCall { ffiWatchSourceDeleteCall(convexId) }
