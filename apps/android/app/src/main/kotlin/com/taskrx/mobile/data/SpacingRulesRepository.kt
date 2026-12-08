package com.taskrx.mobile.data

import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.events.EventStore

/**
 * Local repository for profile-scoped user-declared Spacing Rules (ADR 0024).
 */
class SpacingRulesRepository(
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

    suspend fun list(
        userId: String,
        profileId: String? = null,
        includeInactive: Boolean = false,
    ): List<SpacingRule> = store.listSpacingRules(userId, profileId?.let(::normalizeProfileId), includeInactive)

    suspend fun active(userId: String, profileId: String? = null): List<SpacingRule> =
        list(userId, profileId = profileId, includeInactive = false)

    suspend fun get(id: String): SpacingRule? = store.getSpacingRule(id)

    suspend fun upsert(
        userId: String,
        profileId: String,
        reminderAId: String,
        reminderBId: String,
        minGapMinutes: Int,
        label: String? = null,
        active: Boolean = true,
        id: String? = null,
    ): SpacingRule {
        val ruleId = id?.trim()?.ifEmpty { null } ?: newId()
        val now = clock()
        val existing = store.getSpacingRule(ruleId)
        val rule =
            SpacingRule(
                id = ruleId,
                userId = userId,
                profileId = normalizeProfileId(profileId),
                reminderAId = reminderAId.trim(),
                reminderBId = reminderBId.trim(),
                minGapMinutes = minGapMinutes,
                label = label?.trim()?.ifEmpty { null },
                active = active,
                createdAt = existing?.createdAt ?: now,
                updatedAt = now,
            )
        store.upsertSpacingRule(rule, now)
        onWrite()
        return store.getSpacingRule(ruleId) ?: rule
    }

    suspend fun delete(ruleId: String) {
        val now = clock()
        store.deleteSpacingRule(ruleId, now, now)
        onWrite()
    }
}
