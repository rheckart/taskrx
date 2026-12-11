package com.taskrx.mobile.notifications

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.service.notification.StatusBarNotification
import android.util.Log
import androidx.core.app.NotificationCompat
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.batch.MIN_BATCH_SIZE
import com.taskrx.core.batch.batchNotificationIdForGroup
import com.taskrx.core.batch.batchTextForProfile
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.notifications.ChannelImportance
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.READY_ID_PREFIX
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.deliveryFor
import com.taskrx.core.notifications.medicationNotificationId
import com.taskrx.core.notifications.parseNagNotificationId
import com.taskrx.mobile.MainActivity

/**
 * Posts a notification when its alarm or work request fires. No database read: the spec
 * rode in with the trigger, so a dose posts even if storage cannot be opened.
 */
object NotificationPoster {
    const val TAG = "notify"

    fun post(context: Context, spec: NotificationSpec) {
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

        val delivery = deliveryFor(spec.tier)
        val profileId = normalizeProfileId(spec.profileId)
        val batchGroup = normalizeBatchGroup(spec.batchGroup)
        val (profileName, bareName) = splitProfilePrefix(spec.title)
        val parsedNag = parseNagNotificationId(spec.id)
        val isNag = parsedNag != null
        // Nags replace the base dose card in the shade rather than stacking duplicate notifications,
        // keeping batch counts accurate and letting dismiss() clear the card automatically.
        val notifyTag =
            if (isNag) {
                medicationNotificationId(spec.reminderId, spec.scheduledTime)
            } else {
                spec.id
            }
        val contentText =
            if (isNag && !spec.body.startsWith("Reminder ")) {
                "Reminder ${parsedNag.index}: ${spec.body}"
            } else {
                spec.body
            }
        val builder =
            NotificationCompat.Builder(context, delivery.channelId)
                .setSmallIcon(android.R.drawable.ic_popup_reminder)
                .setContentTitle(spec.title)
                .setContentText(contentText)
                .setPriority(
                    if (delivery.importance == ChannelImportance.High) NotificationCompat.PRIORITY_HIGH else NotificationCompat.PRIORITY_DEFAULT,
                )
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setAutoCancel(true)
                .setContentIntent(tapIntent(context, spec, notifyTag))
                // Read back off the shade to find the other doses due at this moment in the same batch group: no database read.
                .addExtras(
                    Bundle().apply {
                        if (spec.tier == Tier.Medication) putBoolean(EXTRA_DOSE, true)
                        putString(EXTRA_REMINDER, spec.reminderId)
                        putLong(EXTRA_TIME, spec.scheduledTime)
                        putString(EXTRA_NAME, bareName)
                        putString(EXTRA_PROFILE, profileId)
                        if (profileName != null) putString(EXTRA_PROFILE_NAME, profileName)
                        if (batchGroup != null) putString(EXTRA_BATCH_GROUP, batchGroup)
                    },
                )
        // Either Kind can be answered from the shade. A dose can also be snoozed and joins a batch
        // only with other doses sharing `(profileId, scheduledTime, batchGroup)`; a task never batches.
        val actions = if (spec.tier == Tier.Medication) DOSE_ACTIONS else TASK_ACTIONS
        val scope = if (spec.tier == Tier.Medication) "dose" else "task"
        for ((action, label) in actions) {
            builder.addAction(
                0,
                label,
                actionIntent(
                    context = context,
                    action = action,
                    profileId = profileId,
                    scheduledTime = spec.scheduledTime,
                    batchGroup = batchGroup,
                    reminderIds = arrayListOf(spec.reminderId),
                    scope = "$scope/${Uri.encode(notifyTag)}",
                ),
            )
        }
        manager.notify(notifyTag, 0, builder.build())
        if (spec.tier == Tier.Medication) {
            // `notify` is queued, so the shade may not list this dose yet; name it here rather than lean on that.
            val showing = doseEntries(manager, profileId, spec.scheduledTime, batchGroup)
            val entries = showing.map { it.reminderId to it.name }
            val resolvedEntries = if (entries.any { it.first == spec.reminderId }) entries else entries + (spec.reminderId to bareName)
            val resolvedProfileName = profileName ?: showing.firstNotNullOfOrNull { it.profileName }
            showBatch(context, manager, profileId, spec.scheduledTime, batchGroup, resolvedEntries, resolvedProfileName)
        }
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
                .setSmallIcon(android.R.drawable.ic_popup_reminder)
                .setContentTitle(spec.title)
                .setContentText(spec.body)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setAutoCancel(true)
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

    private data class DoseShadeEntry(val reminderId: String, val name: String, val profileName: String?)

    /** `(reminderId, name, profileName)` of each dose in the shade for `(profileId, scheduledTime, batchGroup)`. */
    private fun doseEntries(
        manager: NotificationManager,
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
    ): List<DoseShadeEntry> {
        val targetProfile = normalizeProfileId(profileId)
        val targetGroup = normalizeBatchGroup(batchGroup)
        return doses(manager, targetProfile, scheduledTime, targetGroup).mapNotNull { sbn ->
            val extras = sbn.notification.extras
            val id = extras.getString(EXTRA_REMINDER) ?: return@mapNotNull null
            val rawName = extras.getString(EXTRA_NAME) ?: id
            val explicitProfileName = extras.getString(EXTRA_PROFILE_NAME)
            val (parsedPrefix, bareName) =
                if (explicitProfileName != null) explicitProfileName to rawName else splitProfilePrefix(rawName)
            DoseShadeEntry(id, bareName, parsedPrefix)
        }.distinctBy { it.reminderId }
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
        doseEntries(context.getSystemService(NotificationManager::class.java), profileId, scheduledTime, batchGroup)
            .map { it.reminderId }
            .distinct()

    private fun doses(
        manager: NotificationManager,
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
    ): List<StatusBarNotification> {
        val targetProfile = normalizeProfileId(profileId)
        val targetGroup = normalizeBatchGroup(batchGroup)
        return manager.activeNotifications.filter {
            val extras = it.notification.extras
            extras.getBoolean(EXTRA_DOSE) &&
                extras.getLong(EXTRA_TIME) == scheduledTime &&
                normalizeProfileId(extras.getString(EXTRA_PROFILE)) == targetProfile &&
                normalizeBatchGroup(extras.getString(EXTRA_BATCH_GROUP)) == targetGroup
        }
    }

    /**
     * Two or more doses in the shade for one `(profileId, scheduledTime, batchGroup)` get a batch
     * notification that answers only that group. Rebuilt from what is showing on every post, so
     * alarms that fire in the same second converge: the last one to post sees every dose in the
     * group and writes the full list. It never alerts: each dose already did.
     */
    private fun showBatch(
        context: Context,
        manager: NotificationManager,
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
        showing: List<Pair<String, String>>,
        profileName: String?,
    ) {
        val normalizedProfile = normalizeProfileId(profileId)
        val normalizedGroup = normalizeBatchGroup(batchGroup)
        val batchId = batchNotificationIdForGroup(normalizedProfile, scheduledTime, normalizedGroup)
        if (showing.size < MIN_BATCH_SIZE) {
            manager.cancel(batchId, 0)
            return
        }
        val reminderIds = ArrayList(showing.map { it.first }.distinct())
        val names = showing.map { it.second }
        val text = batchTextForProfile(names, profileName)
        val groupPath = normalizedGroup?.let { "/${Uri.encode(it)}" } ?: ""
        val builder =
            NotificationCompat.Builder(context, deliveryFor(Tier.Medication).channelId)
                .setSmallIcon(android.R.drawable.ic_popup_reminder)
                .setContentTitle(text.title)
                .setContentText(text.body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(text.body))
                .setCategory(NotificationCompat.CATEGORY_REMINDER)
                .setSilent(true)
                .setOnlyAlertOnce(true)
                .addExtras(
                    Bundle().apply {
                        putString(EXTRA_PROFILE, normalizedProfile)
                        putLong(EXTRA_TIME, scheduledTime)
                        if (profileName != null) putString(EXTRA_PROFILE_NAME, profileName)
                        if (normalizedGroup != null) putString(EXTRA_BATCH_GROUP, normalizedGroup)
                        putStringArrayList(EXTRA_BATCH_REMINDERS, reminderIds)
                    },
                )
                .setContentIntent(
                    PendingIntent.getActivity(
                        context,
                        0,
                        Intent(context, MainActivity::class.java)
                            .setData(Uri.parse("taskrx://batch-open/${Uri.encode(normalizedProfile)}/$scheduledTime$groupPath"))
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                    ),
                )
        for ((action, label) in ACTION_LABELS) {
            builder.addAction(
                0,
                label,
                actionIntent(
                    context = context,
                    action = action,
                    profileId = normalizedProfile,
                    scheduledTime = scheduledTime,
                    batchGroup = normalizedGroup,
                    reminderIds = reminderIds,
                    scope = "batch",
                ),
            )
        }
        manager.notify(batchId, 0, builder.build())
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
     * Removes the shade entries of [reminderIds] at [scheduledTime], doses and tasks alike.
     * Affected `(profileId, batchGroup)` batch notifications are rebuilt from the doses that
     * remain in each group, or removed when fewer than a batch are left, without disturbing
     * another profile or another spaced batch group.
     */
    fun dismiss(
        context: Context,
        scheduledTime: Long,
        reminderIds: List<String>,
        profileId: String? = null,
    ) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val reminderSet = reminderIds.toSet()
        val affectedGroups = linkedSetOf<Pair<String, String?>>()
        val profileNamesById = mutableMapOf<String, String>()

        for (sbn in manager.activeNotifications) {
            val extras = sbn.notification.extras
            if (extras.getLong(EXTRA_TIME) != scheduledTime) continue
            val pid = normalizeProfileId(extras.getString(EXTRA_PROFILE))
            val group = normalizeBatchGroup(extras.getString(EXTRA_BATCH_GROUP))
            extras.getString(EXTRA_PROFILE_NAME)?.let { profileNamesById.putIfAbsent(pid, it) }
            val remId = extras.getString(EXTRA_REMINDER)
            val batchReminders = extras.getStringArrayList(EXTRA_BATCH_REMINDERS)
            if (remId != null && remId in reminderSet) {
                affectedGroups += pid to group
                manager.cancel(sbn.tag, sbn.id)
            } else if (batchReminders != null && batchReminders.any { it in reminderSet }) {
                affectedGroups += pid to group
            }
        }
        if (affectedGroups.isEmpty() && profileId != null) {
            affectedGroups += normalizeProfileId(profileId) to null
        }

        for ((pid, group) in affectedGroups) {
            val remaining = doseEntries(manager, pid, scheduledTime, group).filterNot { it.reminderId in reminderSet }
            val resolvedName = remaining.firstNotNullOfOrNull { it.profileName } ?: profileNamesById[pid]
            showBatch(context, manager, pid, scheduledTime, group, remaining.map { it.reminderId to it.name }, resolvedName)
        }
        dismissReady(manager, reminderIds)
    }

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

    /**
     * Opens the app on the answer screen, Kind-neutral: the same intent for a dose and a
     * task, carrying `reminderId` and `scheduledTime` as strings exactly as the Expo
     * payload did.
     */
    private fun tapIntent(context: Context, spec: NotificationSpec, notifyTag: String = spec.id): PendingIntent {
        val intent =
            Intent(context, MainActivity::class.java)
                .setAction(TapHandler.ACTION_TAP)
                .setData(Uri.parse("taskrx://tap/${Uri.encode(notifyTag)}"))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                .putExtra(TapHandler.EXTRA_REMINDER_ID, spec.reminderId)
                .putExtra(TapHandler.EXTRA_SCHEDULED_TIME, spec.scheduledTime.toString())
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }
}
