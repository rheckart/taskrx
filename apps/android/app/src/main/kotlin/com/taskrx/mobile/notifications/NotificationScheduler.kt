package com.taskrx.mobile.notifications

import com.taskrx.core.asneeded.takings
import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.DEFAULT_PROFILE_NAME
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.isAnswerable
import com.taskrx.core.domain.isMomentAnswered
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.notifications.NagPolicy
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.RearmCause
import com.taskrx.core.notifications.ReschedulePlan
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.belongsToReminder
import com.taskrx.core.notifications.defaultNagPolicy
import com.taskrx.core.notifications.desiredNotificationsWithSpacing
import com.taskrx.core.notifications.dueWhileAwayWithSpacing
import com.taskrx.core.notifications.expandHorizonNags
import com.taskrx.core.notifications.isNagForOccurrence
import com.taskrx.core.notifications.planReschedule
import com.taskrx.core.notifications.snoozeSpecWithSpacing
import com.taskrx.core.notifications.snoozesToRearm
import com.taskrx.core.notifications.tiersToRearm
import com.taskrx.core.notifications.withHorizonNags
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import com.taskrx.mobile.data.Clock
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.data.ProfilesRepository
import com.taskrx.mobile.data.ReminderInstancesRepository
import com.taskrx.mobile.data.RemindersRepository
import com.taskrx.mobile.data.SpacingRulesRepository
import java.time.ZoneId
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Mirrors archive/expo-rn:apps/mobile/src/notifications/scheduler.ts and snooze.ts. Which notifications
 * should exist, what to cancel and what to create are all :core's (`desiredNotifications`,
 * `planReschedule`); this class reads the store, asks each Tier's gateway what it holds,
 * and makes the calls.
 *
 * **Both Tiers are diffed in one pass.** A pass that knew about one Tier only would
 * compute the other's notifications as stale and cancel them.
 *
 * Serialized by a lock: a foreground and a boot receiver can overlap, and two passes
 * reading the same armed set would both create what is missing.
 */
class NotificationScheduler(
    private val reminders: RemindersRepository,
    private val instances: ReminderInstancesRepository,
    private val medication: TierGateway,
    private val tasks: TierGateway,
    private val snoozes: SnoozeStore,
    private val exactAllowed: () -> Boolean,
    private val clock: Clock,
    private val zone: () -> ZoneId = { ZoneId.systemDefault() },
    private val profiles: ProfilesRepository? = null,
    private val spacingRules: SpacingRulesRepository? = null,
    private val nagEnabled: () -> Boolean = { false },
    private val nagPolicy: () -> NagPolicy = ::defaultNagPolicy,
) {
    private val lock = Mutex()

    private companion object {
        const val DAY_MS = 24 * 60 * 60_000L
    }

    private fun gateway(tier: Tier): TierGateway =
        when (tier) {
            Tier.Medication -> medication
            Tier.Task -> tasks
        }

    /**
     * Reads the user's Reminders from the local store (never from the network: that is why
     * reminders fire offline) and brings what is armed in line with them. [cause] is set
     * when the system has told us the armed state may be stale.
     */
    suspend fun rescheduleAll(userId: String, cause: RearmCause? = null): ReschedulePlan =
        // The READ is inside the lock, not before it. A pass that read first and then
        // waited its turn would diff against Reminders another pass had since changed,
        // and cancel what that pass had just armed (a foreground racing a write).
        lock.withLock { arm(userId, reminders.list(userId), cause) }

    private suspend fun arm(userId: String, list: List<Reminder>, cause: RearmCause?): ReschedulePlan {
        val now = clock()
        val profileList = profiles?.active(userId).orEmpty()
        val spacingList = spacingRules?.active(userId).orEmpty()
        val sig = profileSignature(profileList)
        val previousSig = snoozes.profileSignature()
        val profilesChanged = previousSig != null && previousSig != sig
        val spacingSig = spacingSignature(spacingList)
        val previousSpacingSig = snoozes.spacingSignature()
        val spacingChanged = previousSpacingSig != null && previousSpacingSig != spacingSig
        val rearm =
            buildSet {
                if (cause != null) addAll(tiersToRearm(cause))
                if (profilesChanged) {
                    add(Tier.Medication)
                    add(Tier.Task)
                }
                if (spacingChanged) {
                    add(Tier.Medication)
                }
            }

        // A snooze that has fired is just a leftover record; cancelling it also
        // clears the ledger's claim on it. Only a dose's: a task's work request that is due
        // but not yet run is late (Doze), not stale, and cancelling it would lose the
        // reminder. A task request that has run is finished and needs no cancel.
        snoozes.pruneExpired(now).filter { it.tier == Tier.Medication }.forEach { gateway(it.tier).cancel(it.id) }

        // A snooze is armed for one Occurrence, and the person can answer that Occurrence on
        // another device (ADR 0016). Once every row at the moment is an answer, the snooze has
        // nothing left to remind about. `planReschedule` never cancels a snooze, so it is done here.
        for (spec in snoozes.all()) {
            val rows = instances.allForOccurrence(userId, spec.reminderId, spec.scheduledTime)
            if (isMomentAnswered(rows.map { it.status })) {
                snoozes.removeForOccurrence(spec.reminderId, spec.scheduledTime).forEach { gateway(it.tier).cancel(it.id) }
            }
        }

        // A moment the person already completed or skipped (taken early, say) must not ring,
        // and a future task snoozed to a later time rings at its snooze instead of twice.
        val windowSince = (now - GRACE_PERIOD_MS).coerceAtLeast(0L)
        val recentAndFuture = instances.list(InstanceFilter(userId = userId, since = windowSince))
        val answered =
            recentAndFuture
                .filter {
                    it.scheduledTime >= now && (
                        !isAnswerable(it.status) ||
                            (it.reminderKind == ReminderKind.Task && it.status == InstanceStatus.Snoozed && (it.snoozedUntil ?: 0L) > now)
                    )
                }
                .mapTo(HashSet()) { it.reminderId to it.scheduledTime }
        val baseDesired =
            desiredNotificationsWithSpacing(
                reminders = list,
                profiles = profileList,
                spacingRules = spacingList,
                now = now,
                zone = zone(),
                answered = answered,
                takings = takingsOf(userId, list, now),
            )
        val desired =
            if (nagEnabled()) {
                val statuses = nagStatusesByOccurrence(recentAndFuture)
                val policy = nagPolicy()
                val createdById = list.associate { it.id to it.createdAt }
                val recentInGrace =
                    dueWhileAwayWithSpacing(list, spacingList, now, emptySet(), zone())
                        .filter { spec ->
                            val createdAt = createdById[spec.reminderId] ?: Long.MAX_VALUE
                            createdAt < spec.scheduledTime
                        }
                        .map { prefixProfileTitle(it, profileList) }
                withHorizonNags(baseDesired, now, statuses, policy) +
                    expandHorizonNags(recentInGrace, now, statuses, policy)
            } else {
                baseDesired
            }
        val armed = medication.armed() + tasks.armed()
        val plan = planReschedule(desired, armed, exactAllowed(), rearm)

        val tierOf = armed.associate { it.id to it.tier }
        for (id in plan.cancel) gateway(tierOf.getValue(id)).cancel(id)

        // `desired` is doses first, so if arming throws part-way, what is already
        // armed is the medication set.
        for (spec in plan.create) gateway(spec.tier).arm(spec)

        if (profilesChanged || spacingChanged) {
            for (spec in snoozes.all().filter { it.fireAt > now }) {
                val reminder = reminders.get(spec.reminderId) ?: continue
                val updated = snoozeSpecWithSpacing(reminder, profileList, spacingList, spec.scheduledTime, spec.fireAt, now)
                snoozes.put(updated)
                if (cause == null) gateway(updated.tier).arm(updated)
            }
        }
        if (cause != null) {
            for (spec in snoozesToRearm(snoozes.all(), cause, now)) gateway(spec.tier).arm(spec)
        }
        snoozes.setProfileSignature(sig)
        snoozes.setSpacingSignature(spacingSig)
        return plan
    }

    private fun profileSignature(profiles: List<Profile>): String {
        val active = profiles.filter { it.active }
        return if (active.size <= 1) "single" else active.sortedBy { it.id }.joinToString("|") { "${it.id}=${it.name}" }
    }

    private fun spacingSignature(rules: List<SpacingRule>): String {
        val active = rules.filter { it.active && it.minGapMinutes > 0 }
        return if (active.isEmpty()) {
            "none"
        } else {
            active
                .sortedWith(compareBy<SpacingRule>({ it.profileId }, { it.id }))
                .joinToString("|") { "${it.profileId}:${it.id}:${it.reminderAId}:${it.reminderBId}:${it.minGapMinutes}" }
        }
    }

    private fun nagStatusesByOccurrence(rows: List<ReminderInstance>): Map<Pair<String, Long>, InstanceStatus> {
        val result = HashMap<Pair<String, Long>, InstanceStatus>()
        for (row in rows) {
            val key = row.reminderId to row.scheduledTime
            val existing = result[key]
            if (existing == null || nagStatusPriority(row.status) > nagStatusPriority(existing)) {
                result[key] = row.status
            }
        }
        return result
    }

    private fun nagStatusPriority(status: InstanceStatus): Int =
        when (status) {
            InstanceStatus.Completed -> 4
            InstanceStatus.Skipped -> 3
            InstanceStatus.Missed -> 2
            InstanceStatus.Snoozed -> 1
            InstanceStatus.Pending -> 0
        }

    private fun prefixProfileTitle(spec: NotificationSpec, profiles: List<Profile>): NotificationSpec {
        if (profiles.count { it.active } <= 1) return spec
        val pid = normalizeProfileId(spec.profileId)
        val label =
            profiles.firstOrNull { it.id == pid }?.name?.trim()?.ifEmpty { null }
                ?: if (pid == DEFAULT_PROFILE_ID) DEFAULT_PROFILE_NAME else null
        return if (label != null) spec.copy(title = "[$label] ${spec.title}") else spec
    }

    /**
     * When each as-needed medication's doses were taken, for the prompt that says it can be taken
     * again. Empty (and unread) when there is no such medication. Two days back, by the Instance's
     * own moment, covers the 24-hour window with room for a time that was moved after the fact.
     */
    private suspend fun takingsOf(userId: String, list: List<Reminder>, now: Long): Map<String, List<Long>> {
        val asNeeded = list.filter { it.schedule is AsNeededTimes }.mapTo(HashSet()) { it.id }
        if (asNeeded.isEmpty()) return emptyMap()
        val recent = instances.list(InstanceFilter(userId = userId, since = now - 2 * DAY_MS))
        return asNeeded.associateWith { takings(recent, it) }
    }

    /**
     * Defers one Occurrence. Returns false, arming nothing, for a Reminder this device
     * cannot find: a row of no known Kind has no Tier, and guessing "medication" is how a
     * task once took the alarm-clock primitive.
     *
     * [snoozeUntil] is an instant, not a duration, because the caller has already written
     * it to the Instance.
     */
    suspend fun snooze(reminderId: String, scheduledTime: Long, snoozeUntil: Long): Boolean {
        val reminder = reminders.get(reminderId) ?: return false
        val profileList = profiles?.active(reminder.userId).orEmpty()
        val spacingList = spacingRules?.active(reminder.userId).orEmpty()
        val spec = snoozeSpecWithSpacing(reminder, profileList, spacingList, scheduledTime, snoozeUntil, clock())
        lock.withLock {
            for (prior in snoozes.removeForOccurrence(reminderId, scheduledTime)) {
                gateway(prior.tier).cancel(prior.id)
            }
            cancelNagsLocked(reminderId, scheduledTime)
            snoozes.put(spec)
            gateway(spec.tier).arm(spec)
        }
        return true
    }

    /** Cancels all armed nag alarms for one Occurrence (`nag-{reminderId}-{scheduledTime}-*`). */
    suspend fun cancelNagsForOccurrence(reminderId: String, scheduledTime: Long) =
        lock.withLock { cancelNagsLocked(reminderId, scheduledTime) }

    private suspend fun cancelNagsLocked(reminderId: String, scheduledTime: Long) {
        for (entry in medication.armed().filter { isNagForOccurrence(it.id, reminderId, scheduledTime) }) {
            medication.cancel(entry.id)
        }
    }

    /**
     * Cancels the deferred reminder of one Occurrence, for an undo. Only that moment's: a
     * Reminder's other snoozes stay armed, which [cancelForReminder] would not allow. The
     * Occurrence's own notification, if it is still ahead, is armed again by the reschedule
     * that follows every write.
     */
    suspend fun cancelSnooze(reminderId: String, scheduledTime: Long) =
        lock.withLock {
            for (spec in snoozes.removeForOccurrence(reminderId, scheduledTime)) gateway(spec.tier).cancel(spec.id)
        }

    /** Cancels everything armed for [reminderId] in all id namespaces (dose, task, snooze, ready, nag). */
    suspend fun cancelForReminder(reminderId: String) =
        lock.withLock {
            val armed = medication.armed() + tasks.armed()
            for (entry in armed.filter { belongsToReminder(it.id, reminderId) }) gateway(entry.tier).cancel(entry.id)
            snoozes.removeForReminder(reminderId)
        }
}
