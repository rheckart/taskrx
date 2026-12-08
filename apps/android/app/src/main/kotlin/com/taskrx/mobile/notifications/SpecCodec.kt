package com.taskrx.mobile.notifications

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.Tier
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

@Serializable
private class WireSpec(
    val id: String,
    val tier: String,
    val fireAt: Long,
    val title: String,
    val body: String,
    val reminderId: String,
    val scheduledTime: Long,
    val snoozed: Boolean = false,
    val asNeeded: Boolean = false,
    val profileId: String = DEFAULT_PROFILE_ID,
    val batchGroup: String? = null,
)

/**
 * The wire form of a [NotificationSpec]: what rides in the PendingIntent to the alarm
 * receiver, in the WorkManager input to the worker, and in the record kept of a snooze.
 *
 * The Tier travels as its frozen wire word, not an enum name. Decoding is total: a
 * payload nobody can read is `null`, never an exception thrown into a broadcast.
 */
object SpecCodec {
    private val json = Json { ignoreUnknownKeys = true }

    fun encode(spec: NotificationSpec): String =
        json.encodeToString(
            WireSpec(
                id = spec.id,
                tier = spec.tier.wire,
                fireAt = spec.fireAt,
                title = spec.title,
                body = spec.body,
                reminderId = spec.reminderId,
                scheduledTime = spec.scheduledTime,
                snoozed = spec.snoozed,
                asNeeded = spec.asNeeded,
                profileId = normalizeProfileId(spec.profileId),
                batchGroup = spec.batchGroup?.trim()?.ifEmpty { null },
            ),
        )

    fun decode(text: String?): NotificationSpec? {
        if (text == null) return null
        val wire = runCatching { json.decodeFromString<WireSpec>(text) }.getOrNull() ?: return null
        val tier = Tier.entries.firstOrNull { it.wire == wire.tier } ?: return null
        return NotificationSpec(
            id = wire.id,
            tier = tier,
            fireAt = wire.fireAt,
            title = wire.title,
            body = wire.body,
            reminderId = wire.reminderId,
            scheduledTime = wire.scheduledTime,
            snoozed = wire.snoozed,
            asNeeded = wire.asNeeded,
            profileId = normalizeProfileId(wire.profileId),
            batchGroup = wire.batchGroup?.trim()?.ifEmpty { null },
        )
    }
}
