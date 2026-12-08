package com.taskrx.mobile.data

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.addPause
import com.taskrx.core.domain.resumePause
import com.taskrx.core.domain.scheduleToEventJson
import com.taskrx.core.events.EventStore
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** One field of a patch: left alone, or set to a value (which may be null, clearing it). */
sealed interface Change<out T> {
    data object Keep : Change<Nothing>

    data class To<T>(val value: T) : Change<T>
}

data class CreateReminderInput(
    val id: String? = null,
    val userId: String,
    val kind: ReminderKind,
    val name: String,
    val schedule: ScheduleTimes,
    val rxcui: String? = null,
    val dosage: String? = null,
    val instructions: String? = null,
    val priority: Priority? = null,
    val tags: List<String>? = null,
    val pillsRemaining: Double? = null,
    val pillsPerDose: Double? = null,
    val refillReminderDays: Int? = null,
    val caregiverIds: List<String>? = null,
    val profileId: String = DEFAULT_PROFILE_ID,
    val timezonePolicy: TimezonePolicy = TimezonePolicy.FollowLocalClock,
)

/**
 * A patch for [RemindersRepository.update]. A [Change.To] with a null clears the
 * field; [Change.Keep] leaves it. The non-null fields use plain null for "leave".
 */
data class UpdateReminderPatch(
    val name: String? = null,
    val rxcui: Change<String?> = Change.Keep,
    val dosage: Change<String?> = Change.Keep,
    val instructions: Change<String?> = Change.Keep,
    val schedule: ScheduleTimes? = null,
    val timezonePolicy: TimezonePolicy? = null,
    val priority: Priority? = null,
    val tags: List<String>? = null,
    val pillsRemaining: Change<Double?> = Change.Keep,
    val pillsPerDose: Change<Double?> = Change.Keep,
    val refillReminderDays: Change<Int?> = Change.Keep,
    val caregiverIds: List<String>? = null,
    val active: Boolean? = null,
    val pauses: List<PauseWindow>? = null,
    val overrides: List<OccurrenceOverride>? = null,
    val noticeRules: List<NoticeRule>? = null,
)

/**
 * Local repository for Reminders backed by the E2EE [EventStore] log and projection.
 */
class RemindersRepository(
    private val eventStoreProvider: () -> EventStore,
    private val clock: Clock = SystemClock,
    private val newId: IdGenerator = RandomUuid,
    private val onWrite: () -> Unit = {},
) {
    constructor(
        eventStore: EventStore,
        clock: Clock = SystemClock,
        newId: IdGenerator = RandomUuid,
        onWrite: () -> Unit = {},
    ) : this({ eventStore }, clock, newId, onWrite)

    private val store: EventStore get() = eventStoreProvider()

    /** Appends a `ReminderCreated` event for a new, active Reminder. */
    suspend fun create(input: CreateReminderInput): Reminder {
        val now = clock()
        val id = input.id ?: newId()
        val reminder =
            Reminder(
                id = id,
                userId = input.userId,
                kind = input.kind,
                name = input.name,
                dosage = input.dosage,
                instructions = input.instructions,
                schedule = input.schedule,
                priority = input.priority ?: Priority.Normal,
                tags = input.tags.orEmpty(),
                pillsRemaining = input.pillsRemaining,
                pillsPerDose = input.pillsPerDose,
                refillReminderDays = input.refillReminderDays,
                caregiverIds = input.caregiverIds.orEmpty(),
                active = true,
                createdAt = now,
                updatedAt = now,
                profileId = normalizeProfileId(input.profileId),
                timezonePolicy = input.timezonePolicy,
            )
        store.createReminder(reminder, input.rxcui, now)
        onWrite()
        return requireNotNull(get(id)) { "Failed to read inserted reminder" }
    }

    suspend fun list(
        userId: String,
        kind: ReminderKind? = null,
        includeInactive: Boolean = false,
        profileId: String? = null,
    ): List<Reminder> =
        store.listRemindersForProfile(userId, profileId?.let(::normalizeProfileId), kind, includeInactive)

    suspend fun get(id: String): Reminder? = store.getReminder(id)

    /**
     * Applies [patch] via `ReminderFieldUpdated` and bumps `updatedAt`. Explicit changes to
     * [UpdateReminderPatch.pillsRemaining] are recorded separately as `SupplySet`.
     */
    suspend fun update(id: String, patch: UpdateReminderPatch): Reminder {
        checkNotNull(store.getReminder(id)) { "Reminder $id not found" }
        val now = clock()
        val patchFields = buildPatchJson(patch)
        if (patchFields.isNotEmpty() || patch.pillsRemaining is Change.Keep) {
            store.updateReminderPatchJson(id, patchFields.toString(), now, now)
        }
        if (patch.pillsRemaining is Change.To) {
            store.setSupply(id, patch.pillsRemaining.value, now, now)
        }
        onWrite()
        return requireNotNull(get(id)) { "Reminder $id disappeared after update" }
    }

    suspend fun pause(id: String, from: Long, until: Long?): Reminder {
        val existing = checkNotNull(get(id)) { "Reminder $id not found" }
        return update(id, UpdateReminderPatch(pauses = addPause(existing.pauses, from, until, clock())))
    }

    suspend fun resume(id: String): Reminder {
        val existing = checkNotNull(get(id)) { "Reminder $id not found" }
        return update(id, UpdateReminderPatch(pauses = resumePause(existing.pauses, clock())))
    }

    suspend fun softDelete(id: String) {
        if (store.getReminder(id) == null) return
        val now = clock()
        store.updateReminderPatchJson(id, """{"active":false}""", now, now)
        onWrite()
    }

    suspend fun getRxcui(id: String): String? = store.getReminderRxcui(id)

    private fun buildPatchJson(patch: UpdateReminderPatch): JsonObject =
        buildJsonObject {
            patch.name?.let { put("name", it) }
            putPatchString("rxcui", patch.rxcui)
            putPatchString("dosage", patch.dosage)
            putPatchString("instructions", patch.instructions)
            patch.schedule?.let { put("schedule", scheduleToEventJson(it)) }
            patch.timezonePolicy?.let { put("timezonePolicy", timezonePolicyJson(it)) }
            patch.priority?.let { put("priority", it.wire) }
            patch.tags?.let { tags -> put("tags", stringsArray(tags)) }
            putPatchDouble("pillsPerDose", patch.pillsPerDose)
            putPatchInt("refillReminderDays", patch.refillReminderDays)
            patch.caregiverIds?.let { ids -> put("caregiverIds", stringsArray(ids)) }
            patch.active?.let { put("active", it) }
            patch.pauses?.let { pauses ->
                put(
                    "pauses",
                    buildJsonArray {
                        for (w in pauses) {
                            add(
                                buildJsonObject {
                                    put("from", w.from)
                                    w.until?.let { put("until", it) }
                                },
                            )
                        }
                    },
                )
            }
            patch.overrides?.let { overrides ->
                put(
                    "overrides",
                    buildJsonArray {
                        for (o in overrides) {
                            add(
                                buildJsonObject {
                                    put("from", o.from)
                                    put("to", o.to)
                                    o.noticeId?.let { put("noticeId", it) }
                                },
                            )
                        }
                    },
                )
            }
            patch.noticeRules?.let { rules ->
                put(
                    "noticeRules",
                    buildJsonArray {
                        for (r in rules) {
                            add(
                                buildJsonObject {
                                    put("sourceKind", r.sourceKind.wire)
                                    put("sourceValue", r.sourceValue)
                                    put("terms", stringsArray(r.terms))
                                },
                            )
                        }
                    },
                )
            }
        }

    private fun kotlinx.serialization.json.JsonObjectBuilder.putPatchString(
        key: String,
        change: Change<String?>,
    ) {
        when (change) {
            Change.Keep -> Unit
            is Change.To -> put(key, patchOp(change.value?.let(::JsonPrimitive)))
        }
    }

    private fun kotlinx.serialization.json.JsonObjectBuilder.putPatchDouble(
        key: String,
        change: Change<Double?>,
    ) {
        when (change) {
            Change.Keep -> Unit
            is Change.To -> put(key, patchOp(change.value?.let(::JsonPrimitive)))
        }
    }

    private fun kotlinx.serialization.json.JsonObjectBuilder.putPatchInt(
        key: String,
        change: Change<Int?>,
    ) {
        when (change) {
            Change.Keep -> Unit
            is Change.To -> put(key, patchOp(change.value?.let(::JsonPrimitive)))
        }
    }

    private fun patchOp(value: JsonPrimitive?): JsonObject =
        buildJsonObject {
            if (value == null || value == JsonNull) {
                put("op", "clear")
            } else {
                put("op", "set")
                put("value", value)
            }
        }

    private fun stringsArray(values: List<String>): JsonArray =
        buildJsonArray { values.forEach { add(JsonPrimitive(it)) } }

    companion object {
        internal fun timezonePolicyJson(policy: TimezonePolicy): JsonObject =
            when (policy) {
                TimezonePolicy.FollowLocalClock -> buildJsonObject { put("type", "followLocalClock") }
                is TimezonePolicy.FixedZone ->
                    buildJsonObject {
                        put("type", "fixedZone")
                        put("zoneId", policy.zoneId)
                    }
            }
    }
}
