package com.taskrx.mobile.data

import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStep
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.events.EventStore
import com.taskrx.core.plan.PlanProposal

/**
 * Local repository for profile-scoped Anchored Plans and human-approved Plan Proposals (ADR 0024).
 *
 * Creating, editing, or shifting a Plan never mutates Reminders by itself; Reminders change only
 * when the user explicitly approves proposals and [applyProposals] is called.
 */
class PlansRepository(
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
    ): List<Plan> = store.listPlans(userId, profileId?.let(::normalizeProfileId), includeInactive)

    suspend fun active(userId: String, profileId: String? = null): List<Plan> =
        list(userId, profileId = profileId, includeInactive = false)

    suspend fun get(id: String): Plan? = store.getPlan(id)

    suspend fun upsert(
        userId: String,
        profileId: String,
        name: String,
        anchorAt: Long,
        anchorDate: String? = null,
        steps: List<PlanStep>,
        active: Boolean = true,
        id: String? = null,
    ): Plan {
        val planId = id?.trim()?.ifEmpty { null } ?: newId()
        val now = clock()
        val existing = store.getPlan(planId)
        val plan =
            Plan(
                id = planId,
                userId = userId,
                profileId = normalizeProfileId(profileId),
                name = name.trim(),
                anchorAt = anchorAt,
                anchorDate = anchorDate?.trim()?.ifEmpty { null },
                steps = steps,
                active = active,
                createdAt = existing?.createdAt ?: now,
                updatedAt = now,
            )
        store.upsertPlan(plan, now)
        onWrite()
        return store.getPlan(planId) ?: plan
    }

    suspend fun shiftAnchor(planId: String, anchorAt: Long, anchorDate: String? = null): Plan {
        val existing = checkNotNull(store.getPlan(planId)) { "Plan $planId not found" }
        val now = clock()
        val shifted =
            existing.copy(
                anchorAt = anchorAt,
                anchorDate = anchorDate?.trim()?.ifEmpty { null },
                updatedAt = now,
            )
        store.upsertPlan(shifted, now)
        onWrite()
        return store.getPlan(planId) ?: shifted
    }

    suspend fun delete(planId: String) {
        val now = clock()
        store.deletePlan(planId, now, now)
        onWrite()
    }

    suspend fun applyProposals(proposals: List<PlanProposal>): List<String> {
        val now = clock()
        val eventIds = store.applyPlanProposals(proposals, now, now)
        if (eventIds.isNotEmpty()) onWrite()
        return eventIds
    }
}
