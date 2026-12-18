package com.taskrx.mobile.notifications

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.service.notification.StatusBarNotification
import android.util.Log
import androidx.core.app.NotificationCompat
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.batch.MIN_BATCH_SIZE
import com.taskrx.core.batch.batchNotificationIdForGroup
import com.taskrx.core.batch.batchTextForProfile
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.READY_ID_PREFIX
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.deliveryFor
import com.taskrx.core.notifications.medicationNotificationId
import com.taskrx.core.notifications.parseNagNotificationId
import com.taskrx.core.notifications.taskNotificationId
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import com.taskrx.mobile.MainActivity
import com.taskrx.mobile.R
import com.taskrx.mobile.format.formatTime
import kotlinx.serialization.Serializable
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

@Serializable
internal data class SlotDoseMember(
    val reminderId: String,
    val name: String,
    val dosage: String? = null,
    val body: String = "Time to take",
    val snoozed: Boolean = false,
    val fireAt: Long = 0L,
    val nagIndex: Int? = null,
    val nagTotal: Int? = null,
)

/**
 * Posts and reconciles shade notifications without touching the database: every spec rode in with
 * its trigger, and slot state lives on the active notifications themselves (with a short burst cache
 * bridging Android's asynchronous `notify()` Binder lag when sibling alarms fire together).
 */
object NotificationPoster {
    const val TAG = "notify"

    const val GROUP_MEDICATIONS = "taskrx-meds"
    const val GROUP_TASKS = "taskrx-tasks"
    const val GROUP_AS_NEEDED = "taskrx-as-needed"
    const val GROUP_NOTICES = "taskrx-notices"

    private const val BURST_WINDOW_MS = 2_000L
    private const val MAX_INBOX_LINES = 6
    private const val VISIBLE_LINES_BEFORE_OVERFLOW = 5
    private const val SNOOZE_TITLE_SUFFIX = " (snoozed)"
    private const val TIME_TO_TAKE_DOSAGE_PREFIX = "Time to take ("
    private val NAG_BODY_REGEX = Regex("""^Reminder (\d+) of (\d+): (.*)$""")

    private val json = Json { ignoreUnknownKeys = true }

    private data class BurstKey(
        val managerIdentity: Int,
        val profileId: String,
        val scheduledTime: Long,
        val batchGroup: String?,
    )

    private data class BurstState(
        val members: List<SlotDoseMember>,
        val profileName: String?,
        val alertedWave: String?,
        val updatedAtElapsedMs: Long,
    )

    private data class ParsedSpec(
        val member: SlotDoseMember,
        val profileName: String?,
        val wave: String,
    )

    private val lock = Any()
    private val burstCache = mutableMapOf<BurstKey, BurstState>()

    fun post(context: Context, spec: NotificationSpec, now: Long = System.currentTimeMillis()) {
        Channels.ensure(context)
        val manager = context.getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) {
            // The framework would discard this without an error. Say so, because the
            // alternative is a reminder that fired on time and left no trace.
            Log.w(TAG, "notifications are off; ${spec.id} will be discarded")
        }

        if (spec.asNeeded) {
            postReady(context, manager, spec)
            return
        }

        if (spec.tier == Tier.Task) {
            postTask(context, manager, spec)
            return
        }

        synchronized(lock) {
            postScheduledMedication(context, manager, spec, now)
        }
    }

    /** Clears all active notifications and drops any in-flight burst coalescing state for [context]. */
    fun cancelAll(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val managerId = System.identityHashCode(manager)
        synchronized(lock) {
            manager.cancelAll()
            burstCache.keys.removeAll { it.managerIdentity == managerId }
        }
    }

    private fun postScheduledMedication(
        context: Context,
        manager: NotificationManager,
        spec: NotificationSpec,
        now: Long,
    ) {
        val managerId = System.identityHashCode(manager)
        val elapsed = SystemClock.elapsedRealtime()
        pruneExpiredBurstEntries(elapsed)

        val profileId = normalizeProfileId(spec.profileId)
        val batchGroup = normalizeBatchGroup(spec.batchGroup)
        val key = BurstKey(managerId, profileId, spec.scheduledTime, batchGroup)
        val parsed = parseMedicationSpec(spec)

        val activeSlot = matchingActiveDoses(manager, profileId, spec.scheduledTime, batchGroup)
        val cached = burstCache[key]?.takeIf { elapsed - it.updatedAtElapsedMs in 0L..BURST_WINDOW_MS }

        val activeMembers = activeSlot.flatMap { readMembersFromNotification(it.notification.extras) }
        val activeProfileName = activeSlot.firstNotNullOfOrNull { it.notification.extras.getString(EXTRA_PROFILE_NAME) }
        val activeWave = activeSlot.firstNotNullOfOrNull { it.notification.extras.getString(EXTRA_ALERT_WAVE) }

        val useCached =
            if (activeSlot.isNotEmpty()) {
                cached != null
            } else {
                cached != null &&
                    cached.alertedWave == parsed.wave &&
                    cached.members.none { it.reminderId == parsed.member.reminderId }
            }

        val combinedById = LinkedHashMap<String, SlotDoseMember>()
        for (member in activeMembers) combinedById[member.reminderId] = member
        if (useCached && cached != null) {
            for (member in cached.members) combinedById.putIfAbsent(member.reminderId, member)
        }
        combinedById[parsed.member.reminderId] = parsed.member

        val members = sortMembers(combinedById.values)
        val resolvedProfileName = parsed.profileName ?: activeProfileName ?: if (useCached) cached?.profileName else null
        val existingWave = (if (useCached) cached?.alertedWave else null) ?: activeWave
        val silent = existingWave == parsed.wave

        renderMedicationSlot(
            context = context,
            manager = manager,
            profileId = profileId,
            scheduledTime = spec.scheduledTime,
            batchGroup = batchGroup,
            members = members,
            profileName = resolvedProfileName,
            silent = silent,
            alertWave = parsed.wave,
            now = now,
            staleActive = activeSlot,
        )

        burstCache[key] =
            BurstState(
                members = members,
                profileName = resolvedProfileName,
                alertedWave = parsed.wave,
                updatedAtElapsedMs = elapsed,
            )
    }

    private fun renderMedicationSlot(
        context: Context,
        manager: NotificationManager,
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
        members: List<SlotDoseMember>,
        profileName: String?,
        silent: Boolean,
        alertWave: String?,
        now: Long,
        staleActive: List<StatusBarNotification> = emptyList(),
    ) {
        if (members.isEmpty()) return

        val batchId = batchNotificationIdForGroup(profileId, scheduledTime, batchGroup)
        val subText = slotSubText(scheduledTime, members)
        val timeoutMs = remainingGraceMs(scheduledTime, members, now)

        if (members.size < MIN_BATCH_SIZE) {
            val member = members.single()
            val notifyTag = medicationNotificationId(member.reminderId, scheduledTime)
            manager.cancel(batchId, 0)
            for (sbn in staleActive) {
                if (sbn.tag != notifyTag) manager.cancel(sbn.tag, sbn.id)
            }

            val baseTitle =
                if (member.snoozed) {
                    buildString {
                        append(member.name)
                        member.dosage?.let { append(" ($it)") }
                        append(SNOOZE_TITLE_SUFFIX)
                    }
                } else {
                    member.name
                }
            val title = prefixProfile(baseTitle, profileName)
            val builder =
                NotificationCompat.Builder(context, deliveryFor(Tier.Medication).channelId)
                    .setSmallIcon(R.drawable.ic_notif_pill)
                    .setContentTitle(title)
                    .setContentText(member.body)
                    .setSubText(subText)
                    .setPriority(NotificationCompat.PRIORITY_HIGH)
                    .setCategory(NotificationCompat.CATEGORY_REMINDER)
                    .setAutoCancel(true)
                    .setWhen(scheduledTime)
                    .setShowWhen(true)
                    .setGroup(GROUP_MEDICATIONS)
                    .applyAlertBehavior(silent)
                    .setContentIntent(tapIntent(context, member.reminderId, scheduledTime, notifyTag))
                    .addExtras(
                        Bundle().apply {
                            putBoolean(EXTRA_DOSE, true)
                            putString(EXTRA_REMINDER, member.reminderId)
                            putLong(EXTRA_TIME, scheduledTime)
                            putString(EXTRA_NAME, member.name)
                            putString(EXTRA_PROFILE, profileId)
                            if (profileName != null) putString(EXTRA_PROFILE_NAME, profileName)
                            if (batchGroup != null) putString(EXTRA_BATCH_GROUP, batchGroup)
                            putString(EXTRA_SLOT_MEMBERS, encodeMembers(members))
                            if (alertWave != null) putString(EXTRA_ALERT_WAVE, alertWave)
                        },
                    )
            if (timeoutMs != null) builder.setTimeoutAfter(timeoutMs)

            for ((action, label) in DOSE_ACTIONS) {
                builder.addAction(
                    0,
                    label,
                    actionIntent(
                        context = context,
                        action = action,
                        profileId = profileId,
                        scheduledTime = scheduledTime,
                        batchGroup = batchGroup,
                        reminderIds = arrayListOf(member.reminderId),
                        scope = "dose/${Uri.encode(notifyTag)}",
                    ),
                )
            }
            manager.notify(notifyTag, 0, builder.build())
            return
        }

        for (member in members) {
            manager.cancel(medicationNotificationId(member.reminderId, scheduledTime), 0)
        }
        for (sbn in staleActive) {
            if (sbn.tag != batchId) manager.cancel(sbn.tag, sbn.id)
        }

        val reminderIds = ArrayList(members.map { it.reminderId })
        val text = batchTextForProfile(members.map { it.name }, profileName)
        val allSnoozed = members.all { it.snoozed }
        val inbox =
            NotificationCompat.InboxStyle()
                .setBigContentTitle(text.title)
                .setSummaryText(subText)
        val shownMembers = if (members.size > MAX_INBOX_LINES) members.take(VISIBLE_LINES_BEFORE_OVERFLOW) else members
        for (member in shownMembers) {
            val line =
                buildString {
                    append(member.name)
                    member.dosage?.let { append(" · $it") }
                    if (member.snoozed && !allSnoozed) append(SNOOZE_TITLE_SUFFIX)
                }
            inbox.addLine(line)
        }
        if (members.size > MAX_INBOX_LINES) {
            inbox.addLine("+${members.size - VISIBLE_LINES_BEFORE_OVERFLOW} more")
        }

        val builder =
            NotificationCompat.Builder(context, deliveryFor(Tier.Medication).channelId)
                .setSmallIcon(R.drawable.ic_notif_pill)
                .setContentTitle(text.title)
                .setContentText(text.body)
                .setSubText(subText)
                .setStyle(inbox)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setAutoCancel(true)
                .setWhen(scheduledTime)
                .setShowWhen(true)
                .setGroup(GROUP_MEDICATIONS)
                .applyAlertBehavior(silent)
                .setContentIntent(batchTapIntent(context, profileId, scheduledTime, batchGroup))
                .addExtras(
                    Bundle().apply {
                        putBoolean(EXTRA_DOSE, true)
                        putString(EXTRA_PROFILE, profileId)
                        putLong(EXTRA_TIME, scheduledTime)
                        if (profileName != null) putString(EXTRA_PROFILE_NAME, profileName)
                        if (batchGroup != null) putString(EXTRA_BATCH_GROUP, batchGroup)
                        putStringArrayList(EXTRA_BATCH_REMINDERS, reminderIds)
                        putString(EXTRA_SLOT_MEMBERS, encodeMembers(members))
                        if (alertWave != null) putString(EXTRA_ALERT_WAVE, alertWave)
                    },
                )
        if (timeoutMs != null) builder.setTimeoutAfter(timeoutMs)

        for ((action, label) in ACTION_LABELS) {
            builder.addAction(
                0,
                label,
                actionIntent(
                    context = context,
                    action = action,
                    profileId = profileId,
                    scheduledTime = scheduledTime,
                    batchGroup = batchGroup,
                    reminderIds = reminderIds,
                    scope = "batch",
                ),
            )
        }
        manager.notify(batchId, 0, builder.build())
    }

    private fun postTask(context: Context, manager: NotificationManager, spec: NotificationSpec) {
        val profileId = normalizeProfileId(spec.profileId)
        val (profileName, bareName) = splitProfilePrefix(spec.title)
        val notifyTag = taskNotificationId(spec.reminderId, spec.scheduledTime)
        val builder =
            NotificationCompat.Builder(context, deliveryFor(Tier.Task).channelId)
                .setSmallIcon(android.R.drawable.ic_popup_reminder)
                .setContentTitle(spec.title)
                .setContentText(spec.body)
                .setSubText(formatTime(spec.scheduledTime))
                .setPriority(NotificationCompat.PRIORITY_DEFAULT)
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setAutoCancel(true)
                .setWhen(spec.scheduledTime)
                .setShowWhen(true)
                .setGroup(GROUP_TASKS)
                .setContentIntent(tapIntent(context, spec.reminderId, spec.scheduledTime, notifyTag))
                .addExtras(
                    Bundle().apply {
                        putString(EXTRA_REMINDER, spec.reminderId)
                        putLong(EXTRA_TIME, spec.scheduledTime)
                        putString(EXTRA_NAME, bareName)
                        putString(EXTRA_PROFILE, profileId)
                        if (profileName != null) putString(EXTRA_PROFILE_NAME, profileName)
                    },
                )
        for ((action, label) in TASK_ACTIONS) {
            builder.addAction(
                0,
                label,
                actionIntent(
                    context = context,
                    action = action,
                    profileId = profileId,
                    scheduledTime = spec.scheduledTime,
                    batchGroup = null,
                    reminderIds = arrayListOf(spec.reminderId),
                    scope = "task/${Uri.encode(notifyTag)}",
                ),
            )
        }
        manager.notify(notifyTag, 0, builder.build())
    }

    /**
     * "You can take another dose" of an as-needed medication. Take and Skip only, and no Snooze: the
     * wait it announces is over, and there is nothing due that could be deferred. It is not a dose
     * of the shade as far as a batch is concerned (no `EXTRA_DOSE`), and a tap opens Today, where
     * the medication's card is, because no Occurrence stands behind it for an answer screen to find.
     */
    private fun postReady(context: Context, manager: NotificationManager, spec: NotificationSpec) {
        val open =
            PendingIntent.getActivity(
                context,
                0,
                Intent(context, MainActivity::class.java)
                    .setData(Uri.parse("taskrx://ready/${Uri.encode(spec.id)}"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        val builder =
            NotificationCompat.Builder(context, deliveryFor(spec.tier).channelId)
                .setSmallIcon(R.drawable.ic_notif_pill)
                .setContentTitle(spec.title)
                .setContentText(spec.body)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setAutoCancel(true)
                .setWhen(spec.fireAt)
                .setShowWhen(true)
                .setGroup(GROUP_AS_NEEDED)
                .setContentIntent(open)
        for ((wire, label) in READY_ACTIONS) {
            val intent =
                Intent(context, AsNeededActionReceiver::class.java)
                    .setAction(AsNeededActionReceiver.ACTION_ANSWER)
                    .setData(Uri.parse("taskrx://ready-action/${Uri.encode(spec.id)}/$wire"))
                    .putExtra(AsNeededActionReceiver.EXTRA_ACTION, wire)
                    .putExtra(AsNeededActionReceiver.EXTRA_REMINDER_ID, spec.reminderId)
                    .putExtra(AsNeededActionReceiver.EXTRA_NOTIFICATION_ID, spec.id)
            builder.addAction(0, label, PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
        }
        manager.notify(spec.id, 0, builder.build())
    }

    /**
     * One heads-up that a Notice may move a task. It rides the existing task channel (the
     * channel ids are frozen) and opens the Notices list; no action applies anything from the
     * shade, because every move is confirmed with both moments in front of the person (D10).
     */
    fun postNotice(context: Context, noticeId: String, title: String, body: String) {
        Channels.ensure(context)
        val manager = context.getSystemService(NotificationManager::class.java)
        val builder =
            NotificationCompat.Builder(context, deliveryFor(Tier.Task).channelId)
                .setSmallIcon(android.R.drawable.ic_popup_reminder)
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(body))
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setAutoCancel(true)
                .setGroup(GROUP_NOTICES)
                .setContentIntent(
                    PendingIntent.getActivity(
                        context,
                        0,
                        Intent(context, MainActivity::class.java)
                            .setAction(TapHandler.ACTION_NOTICES)
                            .setData(Uri.parse("taskrx://notices/${Uri.encode(noticeId)}"))
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                    ),
                )
        manager.notify("notice-$noticeId", 0, builder.build())
    }

    /**
     * Every dose in the shade for `(profileId, scheduledTime, batchGroup)`. A batch button was built
     * from the shade as it looked when it was posted, and alarms that fire together can leave it a
     * dose short; the button asks again when it is pressed, strictly scoped to its own [batchGroup]
     * so spaced doses (ADR 0024) are never swept across groups.
     */
    fun doseReminderIds(
        context: Context,
        scheduledTime: Long,
        profileId: String = DEFAULT_PROFILE_ID,
        batchGroup: String? = null,
    ): List<String> =
        synchronized(lock) {
            val manager = context.getSystemService(NotificationManager::class.java)
            val normalizedProfile = normalizeProfileId(profileId)
            val normalizedGroup = normalizeBatchGroup(batchGroup)
            val elapsed = SystemClock.elapsedRealtime()
            val fromActive =
                matchingActiveDoses(manager, normalizedProfile, scheduledTime, normalizedGroup)
                    .flatMap { sbn ->
                        val extras = sbn.notification.extras
                        val members = readMembersFromNotification(extras).map { it.reminderId }
                        val batchReminders = extras.getStringArrayList(EXTRA_BATCH_REMINDERS).orEmpty()
                        members + batchReminders
                    }
            val cached =
                burstCache[BurstKey(System.identityHashCode(manager), normalizedProfile, scheduledTime, normalizedGroup)]
                    ?.takeIf { elapsed - it.updatedAtElapsedMs in 0L..BURST_WINDOW_MS }
                    ?.members
                    ?.map { it.reminderId }
                    .orEmpty()
            (fromActive + cached).distinct()
        }

    /**
     * Removes the shade entries of [reminderIds] at [scheduledTime], doses and tasks alike.
     * Affected `(profileId, batchGroup)` medication slot cards shrink silently in place, restore
     * to a solo dose card when one dose remains, or clear entirely when none remain, without
     * disturbing another profile or another spaced batch group.
     */
    fun dismiss(
        context: Context,
        scheduledTime: Long,
        reminderIds: List<String>,
        profileId: String? = null,
        now: Long = System.currentTimeMillis(),
    ) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val reminderSet = reminderIds.toSet()
        if (reminderSet.isEmpty()) return

        synchronized(lock) {
            val managerId = System.identityHashCode(manager)
            val elapsed = SystemClock.elapsedRealtime()
            pruneExpiredBurstEntries(elapsed)

            val activeBySlot = linkedMapOf<Pair<String, String?>, MutableList<StatusBarNotification>>()
            for (sbn in manager.activeNotifications) {
                val extras = sbn.notification.extras
                if (extras.getLong(EXTRA_TIME) != scheduledTime) continue
                if (!extras.getBoolean(EXTRA_DOSE)) {
                    val remId = extras.getString(EXTRA_REMINDER)
                    if (remId != null && remId in reminderSet) {
                        manager.cancel(sbn.tag, sbn.id)
                    }
                    continue
                }
                val pid = normalizeProfileId(extras.getString(EXTRA_PROFILE))
                val group = normalizeBatchGroup(extras.getString(EXTRA_BATCH_GROUP))
                activeBySlot.getOrPut(pid to group) { mutableListOf() }.add(sbn)
            }

            val cachedSlots =
                burstCache.keys
                    .filter { it.managerIdentity == managerId && it.scheduledTime == scheduledTime }
                    .map { it.profileId to it.batchGroup }
                    .toSet()

            val allSlots = LinkedHashSet<Pair<String, String?>>().apply {
                addAll(activeBySlot.keys)
                addAll(cachedSlots)
                if (isEmpty() && profileId != null) add(normalizeProfileId(profileId) to null)
            }

            for ((pid, group) in allSlots) {
                val slotNotifications = activeBySlot[pid to group].orEmpty()
                val burstKey = BurstKey(managerId, pid, scheduledTime, group)
                val cached = burstCache[burstKey]?.takeIf { elapsed - it.updatedAtElapsedMs in 0L..BURST_WINDOW_MS }

                val existingMembersById = LinkedHashMap<String, SlotDoseMember>()
                for (sbn in slotNotifications) {
                    for (member in readMembersFromNotification(sbn.notification.extras)) {
                        existingMembersById[member.reminderId] = member
                    }
                }
                if (cached != null) {
                    for (member in cached.members) {
                        existingMembersById.putIfAbsent(member.reminderId, member)
                    }
                }

                val activeBatchReminders =
                    slotNotifications.flatMap { it.notification.extras.getStringArrayList(EXTRA_BATCH_REMINDERS).orEmpty() }
                val slotAffected =
                    existingMembersById.keys.any { it in reminderSet } ||
                        activeBatchReminders.any { it in reminderSet }
                if (!slotAffected) continue

                val remaining = sortMembers(existingMembersById.values.filterNot { it.reminderId in reminderSet })
                if (remaining.isEmpty()) {
                    manager.cancel(batchNotificationIdForGroup(pid, scheduledTime, group), 0)
                    for (sbn in slotNotifications) manager.cancel(sbn.tag, sbn.id)
                    burstCache.remove(burstKey)
                } else {
                    val resolvedName =
                        slotNotifications.firstNotNullOfOrNull { it.notification.extras.getString(EXTRA_PROFILE_NAME) }
                            ?: cached?.profileName
                    val existingWave =
                        cached?.alertedWave
                            ?: slotNotifications.firstNotNullOfOrNull { it.notification.extras.getString(EXTRA_ALERT_WAVE) }
                    renderMedicationSlot(
                        context = context,
                        manager = manager,
                        profileId = pid,
                        scheduledTime = scheduledTime,
                        batchGroup = group,
                        members = remaining,
                        profileName = resolvedName,
                        silent = true,
                        alertWave = existingWave,
                        now = now,
                        staleActive = slotNotifications,
                    )
                    burstCache[burstKey] =
                        BurstState(
                            members = remaining,
                            profileName = resolvedName,
                            alertedWave = existingWave,
                            updatedAtElapsedMs = elapsed,
                        )
                }
            }

            // Ensure direct canonical tags are cancelled even if notifications were just queued before dismiss.
            for (id in reminderSet) {
                manager.cancel(medicationNotificationId(id, scheduledTime), 0)
                manager.cancel(taskNotificationId(id, scheduledTime), 0)
            }
            dismissReady(manager, reminderIds)
        }
    }

    private fun matchingActiveDoses(
        manager: NotificationManager,
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
    ): List<StatusBarNotification> =
        manager.activeNotifications.filter {
            val extras = it.notification.extras
            extras.getBoolean(EXTRA_DOSE) &&
                extras.getLong(EXTRA_TIME) == scheduledTime &&
                normalizeProfileId(extras.getString(EXTRA_PROFILE)) == profileId &&
                normalizeBatchGroup(extras.getString(EXTRA_BATCH_GROUP)) == batchGroup
        }

    private fun readMembersFromNotification(extras: Bundle): List<SlotDoseMember> {
        val rawJson = extras.getString(EXTRA_SLOT_MEMBERS)
        if (!rawJson.isNullOrEmpty()) {
            val decoded = runCatching { json.decodeFromString<List<SlotDoseMember>>(rawJson) }.getOrNull()
            if (!decoded.isNullOrEmpty()) return decoded
        }
        val id = extras.getString(EXTRA_REMINDER) ?: return emptyList()
        val rawName = extras.getString(EXTRA_NAME) ?: id
        val (_, bareName) = splitProfilePrefix(rawName)
        return listOf(SlotDoseMember(reminderId = id, name = bareName))
    }

    private fun encodeMembers(members: List<SlotDoseMember>): String = json.encodeToString(members)

    private fun parseMedicationSpec(spec: NotificationSpec): ParsedSpec {
        val (profileName, afterProfile) = splitProfilePrefix(spec.title)
        val parsedNag = parseNagNotificationId(spec.id)
        val bodyMatch = NAG_BODY_REGEX.matchEntire(spec.body)
        val nagIndex = bodyMatch?.groupValues?.get(1)?.toIntOrNull() ?: parsedNag?.index
        val nagTotal = bodyMatch?.groupValues?.get(2)?.toIntOrNull()
        val strippedBody = bodyMatch?.groupValues?.get(3) ?: spec.body
        val soloBody =
            if (parsedNag != null && !spec.body.startsWith("Reminder ")) {
                "Reminder ${parsedNag.index}: ${spec.body}"
            } else {
                spec.body
            }

        val (bareName, dosage) =
            if (spec.snoozed) {
                val withoutSnooze =
                    if (afterProfile.endsWith(SNOOZE_TITLE_SUFFIX)) {
                        afterProfile.removeSuffix(SNOOZE_TITLE_SUFFIX)
                    } else {
                        afterProfile
                    }
                val (namePart, titleDosage) = splitTrailingParens(withoutSnooze)
                namePart to (titleDosage ?: extractBodyDosage(strippedBody))
            } else {
                afterProfile to extractBodyDosage(strippedBody)
            }

        val wave =
            when {
                parsedNag != null -> "nag-${parsedNag.index}"
                spec.snoozed -> "snooze-${spec.fireAt}"
                else -> "base"
            }

        return ParsedSpec(
            member =
                SlotDoseMember(
                    reminderId = spec.reminderId,
                    name = bareName,
                    dosage = dosage,
                    body = soloBody,
                    snoozed = spec.snoozed,
                    fireAt = spec.fireAt,
                    nagIndex = nagIndex,
                    nagTotal = nagTotal,
                ),
            profileName = profileName,
            wave = wave,
        )
    }

    private fun extractBodyDosage(body: String): String? =
        if (body.startsWith(TIME_TO_TAKE_DOSAGE_PREFIX) && body.endsWith(")")) {
            body.removePrefix(TIME_TO_TAKE_DOSAGE_PREFIX).dropLast(1).trim().ifEmpty { null }
        } else {
            null
        }

    private fun splitTrailingParens(text: String): Pair<String, String?> {
        if (!text.endsWith(")")) return text to null
        var depth = 0
        var openIdx = -1
        for (i in text.lastIndex downTo 0) {
            when (text[i]) {
                ')' -> depth++
                '(' -> {
                    depth--
                    if (depth == 0) {
                        openIdx = i
                        break
                    }
                }
            }
        }
        if (openIdx < 2 || text[openIdx - 1] != ' ') return text to null
        val namePart = text.substring(0, openIdx - 1).trim()
        val inner = text.substring(openIdx + 1, text.lastIndex).trim()
        return if (namePart.isNotEmpty() && inner.isNotEmpty()) namePart to inner else text to null
    }

    private fun slotSubText(scheduledTime: Long, members: List<SlotDoseMember>): String {
        val timeLabel = formatTime(scheduledTime)
        val maxNag = members.filter { it.nagIndex != null }.maxByOrNull { it.nagIndex!! }
        val suffix =
            when {
                maxNag != null ->
                    if (maxNag.nagTotal != null) "Reminder ${maxNag.nagIndex} of ${maxNag.nagTotal}" else "Reminder ${maxNag.nagIndex}"
                members.all { it.snoozed } -> "Snoozed"
                else -> null
            }
        return listOfNotNull(timeLabel, suffix).joinToString(" · ")
    }

    private fun remainingGraceMs(scheduledTime: Long, members: List<SlotDoseMember>, now: Long): Long? {
        val deadline =
            members.maxOf { member ->
                val anchor = if (member.snoozed) maxOf(scheduledTime, member.fireAt) else scheduledTime
                anchor + GRACE_PERIOD_MS
            }
        return (deadline - now).takeIf { it > 0L }
    }

    private fun sortMembers(members: Collection<SlotDoseMember>): List<SlotDoseMember> =
        members.sortedWith(compareBy<SlotDoseMember>({ it.name }, { it.reminderId }))

    private fun pruneExpiredBurstEntries(elapsed: Long) {
        burstCache.entries.removeAll { (_, state) -> elapsed - state.updatedAtElapsedMs !in 0L..BURST_WINDOW_MS }
    }

    private fun NotificationCompat.Builder.applyAlertBehavior(silent: Boolean): NotificationCompat.Builder =
        if (silent) {
            setSilent(true)
                .setOnlyAlertOnce(true)
        } else {
            setSilent(false)
                .setOnlyAlertOnce(false)
                .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_ALL)
        }

    private fun prefixProfile(title: String, profileName: String?): String =
        if (profileName.isNullOrBlank()) title else "[$profileName] $title"

    private fun normalizeBatchGroup(raw: String?): String? = raw?.trim()?.ifEmpty { null }

    internal fun splitProfilePrefix(title: String): Pair<String?, String> {
        if (!title.startsWith("[")) return null to title
        val close = title.indexOf("] ")
        if (close <= 1) return null to title
        val profileName = title.substring(1, close).trim()
        val rest = title.substring(close + 2)
        if (profileName.isEmpty() || rest.isEmpty()) return null to title
        return profileName to rest
    }

    /**
     * One PendingIntent per `(scope, profile, moment, batchGroup, action)`, where the scope is the
     * batch or one dose. A PendingIntent is identified by its action and data, never its extras, so
     * without a distinct data URI per batch group a second split batch at the same moment would
     * overwrite the first's buttons and answer the wrong doses.
     */
    private fun actionIntent(
        context: Context,
        action: BatchAction,
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
        reminderIds: ArrayList<String>,
        scope: String,
    ): PendingIntent {
        val normalizedProfile = normalizeProfileId(profileId)
        val normalizedGroup = normalizeBatchGroup(batchGroup)
        val groupPath = if (scope == "batch" && normalizedGroup != null) "/${Uri.encode(normalizedGroup)}" else ""
        val intent =
            Intent(context, BatchActionReceiver::class.java)
                .setAction(BatchActionReceiver.ACTION_BATCH)
                .setData(Uri.parse("taskrx://$scope/${Uri.encode(normalizedProfile)}/$scheduledTime$groupPath/${action.wire}"))
                .putExtra(BatchActionReceiver.EXTRA_ACTION, action.wire)
                .putExtra(BatchActionReceiver.EXTRA_PROFILE_ID, normalizedProfile)
                .putExtra(BatchActionReceiver.EXTRA_TIME, scheduledTime)
                .putExtra(BatchActionReceiver.EXTRA_WHOLE_MOMENT, scope == "batch")
                .putStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS, reminderIds)
                .apply {
                    if (normalizedGroup != null) putExtra(BatchActionReceiver.EXTRA_BATCH_GROUP, normalizedGroup)
                }
        return PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    /**
     * "You can take another dose" for these medications, wherever they were taken from. A dose recorded
     * on Today or by hand starts a new wait, so a prompt still in the shade is out of date, and its Take
     * button would record a second dose with no question asked.
     */
    private fun dismissReady(manager: NotificationManager, reminderIds: List<String>) {
        for (sbn in manager.activeNotifications) {
            val tag = sbn.tag ?: continue
            if (reminderIds.any { tag.startsWith("$READY_ID_PREFIX$it-") }) manager.cancel(tag, sbn.id)
        }
    }

    private val READY_ACTIONS = listOf(AsNeededActionReceiver.TAKE to "Take", AsNeededActionReceiver.SKIP to "Skip")
    private val DOSE_ACTIONS = listOf(BatchAction.Take to "Take", BatchAction.Snooze to "Snooze", BatchAction.Skip to "Skip")
    private val TASK_ACTIONS = listOf(BatchAction.Take to "Done", BatchAction.Skip to "Skip")
    private val ACTION_LABELS = listOf(BatchAction.Take to "Take all", BatchAction.Snooze to "Snooze all", BatchAction.Skip to "Skip all")

    private const val EXTRA_DOSE = "taskrx.dose"
    private const val EXTRA_REMINDER = "taskrx.reminderId"
    private const val EXTRA_TIME = "taskrx.scheduledTime"
    private const val EXTRA_NAME = "taskrx.name"
    private const val EXTRA_PROFILE = "taskrx.profileId"
    private const val EXTRA_PROFILE_NAME = "taskrx.profileName"
    private const val EXTRA_BATCH_GROUP = "taskrx.batchGroup"
    private const val EXTRA_BATCH_REMINDERS = "taskrx.batchReminderIds"
    private const val EXTRA_SLOT_MEMBERS = "taskrx.slotMembers"
    private const val EXTRA_ALERT_WAVE = "taskrx.alertWave"

    /**
     * Opens the app on the answer screen, Kind-neutral: the same intent for a dose and a
     * task, carrying `reminderId` and `scheduledTime` as strings exactly as the Expo
     * payload did.
     */
    private fun tapIntent(context: Context, reminderId: String, scheduledTime: Long, notifyTag: String): PendingIntent {
        val intent =
            Intent(context, MainActivity::class.java)
                .setAction(TapHandler.ACTION_TAP)
                .setData(Uri.parse("taskrx://tap/${Uri.encode(notifyTag)}"))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                .putExtra(TapHandler.EXTRA_REMINDER_ID, reminderId)
                .putExtra(TapHandler.EXTRA_SCHEDULED_TIME, scheduledTime.toString())
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    /** Opens the Slot Quick-Answer screen for a merged medication slot card. */
    private fun batchTapIntent(
        context: Context,
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
    ): PendingIntent {
        val normalizedProfile = normalizeProfileId(profileId)
        val normalizedGroup = normalizeBatchGroup(batchGroup)
        val groupPath = normalizedGroup?.let { "/${Uri.encode(it)}" } ?: ""
        val intent =
            Intent(context, MainActivity::class.java)
                .setAction(TapHandler.ACTION_BATCH)
                .setData(Uri.parse("taskrx://batch-open/${Uri.encode(normalizedProfile)}/$scheduledTime$groupPath"))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                .putExtra(TapHandler.EXTRA_PROFILE_ID, normalizedProfile)
                .putExtra(TapHandler.EXTRA_SCHEDULED_TIME, scheduledTime.toString())
                .apply {
                    if (normalizedGroup != null) putExtra(TapHandler.EXTRA_BATCH_GROUP, normalizedGroup)
                }
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }
}
