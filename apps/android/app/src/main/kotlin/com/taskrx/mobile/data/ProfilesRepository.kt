package com.taskrx.mobile.data

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.events.EventStore

/**
 * Local repository for Profiles backed by the E2EE [EventStore] log and projection.
 */
class ProfilesRepository(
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

    suspend fun list(userId: String, includeArchived: Boolean = false): List<Profile> =
        store.listProfiles(userId, includeArchived)

    suspend fun active(userId: String): List<Profile> = list(userId, includeArchived = false)

    suspend fun get(userId: String, profileId: String): Profile? =
        store.getProfile(userId, normalizeProfileId(profileId))

    suspend fun create(userId: String, name: String, id: String? = null): Profile {
        val trimmed = name.trim()
        require(trimmed.isNotEmpty()) { "Profile name cannot be blank" }
        val profileId = id?.let(::normalizeProfileId) ?: newId()
        require(profileId != DEFAULT_PROFILE_ID) { "Use rename for the default profile" }
        val now = clock()
        val profile =
            Profile(
                id = profileId,
                userId = userId,
                name = trimmed,
                active = true,
                createdAt = now,
                updatedAt = now,
            )
        store.upsertProfile(profile, now)
        onWrite()
        return store.getProfile(userId, profileId) ?: profile
    }

    suspend fun rename(userId: String, profileId: String, name: String): Profile {
        val targetId = normalizeProfileId(profileId)
        val trimmed = name.trim()
        require(trimmed.isNotEmpty()) { "Profile name cannot be blank" }
        val now = clock()
        val existing = store.getProfile(userId, targetId) ?: list(userId, includeArchived = true).firstOrNull { it.id == targetId }
        val profile =
            Profile(
                id = targetId,
                userId = userId,
                name = trimmed,
                active = existing?.active ?: true,
                createdAt = existing?.createdAt ?: now,
                updatedAt = now,
            )
        store.upsertProfile(profile, now)
        onWrite()
        return store.getProfile(userId, targetId) ?: profile
    }

    suspend fun archive(profileId: String) {
        val now = clock()
        store.archiveProfile(normalizeProfileId(profileId), now, now)
        onWrite()
    }
}
