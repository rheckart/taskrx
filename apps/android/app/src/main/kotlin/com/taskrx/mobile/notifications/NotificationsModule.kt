package com.taskrx.mobile.notifications

import android.app.AlarmManager
import android.content.Context
import androidx.work.WorkManager
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.isMomentAnswered
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.RearmCause
import com.taskrx.core.notifications.dueWhileAwayWithSpacing
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import com.taskrx.core.sweep.MissedVerdict
import com.taskrx.mobile.data.Clock
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.data.ProfilesRepository
import com.taskrx.mobile.data.ReminderInstancesRepository
import com.taskrx.mobile.data.RemindersRepository
import com.taskrx.mobile.data.SpacingRulesRepository
import com.taskrx.mobile.settings.AppSettings
import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import java.time.ZoneId
import kotlinx.coroutines.launch

/**
 * Wires the notification layer. The platform edges are parameters so a test can swap
 * them: [alarmApi] for AlarmManager, [workManager] for WorkManager.
 */
class NotificationsModule(
    private val context: Context,
    private val reminders: RemindersRepository,
    private val instances: ReminderInstancesRepository,
    private val clock: Clock,
    alarmApi: AlarmApi = SystemAlarmApi(context.getSystemService(AlarmManager::class.java)),
    workManager: () -> WorkManager = { WorkManager.getInstance(context) },
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default),
    private val post: (NotificationSpec) -> Unit = { NotificationPoster.post(context, it, now = clock()) },
    private val profiles: ProfilesRepository? = null,
    private val spacingRules: SpacingRulesRepository? = null,
    nagEnabled: (() -> Boolean)? = null,
) {
    private val prefs = NotificationPrefs(context)
    private val settings = AppSettings(context)
    val currentUser = CurrentUser(prefs)
    val snoozes = SnoozeStore(prefs)
    val taps = TapHandler()

    val platform = AndroidPermissionPlatform(context, alarmApi, PromptRecord(prefs))
    val permissions = PermissionGate(platform)

    /** The two Tiers' subsystems. Public for the debug device harness, which reads what each holds. */
    val medicationGateway: TierGateway = AlarmClockGateway(context, alarmApi, ArmedLedger(prefs))
    val taskGateway: TierGateway = LazyTaskGateway { WorkRequestGateway(workManager(), clock) }

    val scheduler =
        NotificationScheduler(
            reminders = reminders,
            instances = instances,
            medication = medicationGateway,
            tasks = taskGateway,
            snoozes = snoozes,
            exactAllowed = alarmApi::canScheduleExactAlarms,
            clock = clock,
            profiles = profiles,
            spacingRules = spacingRules,
            nagEnabled = nagEnabled ?: settings::isNagEnabled,
        )

    fun createChannels() = Channels.ensure(context)

    /** Takes these doses, and the batch notification for their moment, out of the shade. */
    fun dismissPosted(scheduledTime: Long, reminderIds: List<String>, profileId: String? = null) =
        NotificationPoster.dismiss(context, scheduledTime, reminderIds, profileId, now = clock())

    /**
     * Takes down what is showing for moments answered, missed, or snoozed ahead on another
     * device and pulled here (ADR 0016), with the slot card rebuilt from what is left and any
     * "take another dose" prompt the answer made stale. A moment that still has an open `Pending`
     * row keeps its notification, the rule the snooze cancel in [NotificationScheduler] follows.
     * Logged and dropped: the shade is a convenience the answer has already made right in the store.
     */
    suspend fun dismissAnsweredElsewhere(userId: String, answers: List<ReminderInstance>) =
        logged("clearing answered notifications") {
            val now = clock()
            val settled =
                answers.map { it.reminderId to it.scheduledTime }.distinct().filter { (reminderId, time) ->
                    val rows = instances.allForOccurrence(userId, reminderId, time)
                    if (rows.any { it.status == InstanceStatus.Pending }) {
                        false
                    } else {
                        val statuses = rows.map { it.status }
                        isMomentAnswered(statuses) ||
                            rows.any { it.status == InstanceStatus.Missed } ||
                            rows.any { it.status == InstanceStatus.Snoozed && (it.snoozedUntil ?: 0L) > now }
                    }
                }
            for ((time, moment) in settled.groupBy { it.second }) dismissPosted(time, moment.map { it.first })
            for ((reminderId, time) in settled) scheduler.cancelNagsForOccurrence(reminderId, time)
        }

    /**
     * Clears medication shade cards and cancels remaining nags for occurrences the missed sweep
     * just settled past the Grace Period. Tasks stay in the shade because overdue tasks do not
     * expire (ADR 0015).
     */
    suspend fun dismissMissedMedications(verdicts: List<MissedVerdict>) =
        logged("clearing missed notifications") {
            val medVerdicts = verdicts.filter { it.reminderKind == ReminderKind.Medication }
            for ((time, group) in medVerdicts.groupBy { it.scheduledTime }) {
                dismissPosted(time, group.map { it.reminderId })
            }
            for (verdict in medVerdicts) {
                scheduler.cancelNagsForOccurrence(verdict.reminderId, verdict.scheduledTime)
            }
        }

    /**
     * The app came to the foreground. Permission first, and only on the signed-in path
     * (a fresh install's first screen is sign-in; a permission dialog there lands before
     * the person has told the app who they are). Then the reschedule, which does not wait
     * on the answer: alarms are armed either way, and a banner says when they cannot arrive.
     */
    fun onForeground(): Job? {
        val userId = currentUser.get() ?: return null
        permissions.sync()
        return scope.launch { logged("reschedule") { scheduler.rescheduleAll(userId) } }
    }

    /**
     * Logged and dropped, like the Expo layout's `rescheduleAll().catch`: a failed pass
     * must not take the process down (a boot receiver would crash-loop), and the next
     * foreground runs it again.
     */
    private suspend fun logged(what: String, block: suspend () -> Unit) {
        try {
            block()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.e("notifications", "$what failed", e)
        }
    }

    /**
     * The reschedule every write is followed by, so what is armed never lags what is
     * stored. Logged and dropped for the reason [onForeground] documents: the write it
     * follows has already happened, and failing it over a notification would lose nothing
     * the next foreground does not repair.
     */
    suspend fun rescheduleAfterWrite(userId: String) = logged("reschedule after write") { scheduler.rescheduleAll(userId) }

    /** Re-arms on the module's scope after a Settings toggle, so navigating away does not cancel it. */
    fun rescheduleInBackground(userId: String): Job =
        scope.launch { logged("reschedule") { scheduler.rescheduleAll(userId) } }

    /**
     * A system broadcast says the armed state may be stale. After a boot, doses that came due
     * while the phone was off are posted too: their alarms died with the reboot, and re-arming
     * only looks ahead. Which doses is `dueWhileAway` in :core.
     */
    fun rearm(cause: RearmCause): Job? {
        val userId = currentUser.get() ?: return null
        return scope.launch {
            logged("rearm $cause") { scheduler.rescheduleAll(userId, cause) }
            if (cause == RearmCause.Boot) logged("posting doses due while the phone was off") { postDueWhileAway(userId) }
        }
    }

    private suspend fun postDueWhileAway(userId: String) {
        val now = clock()
        val handled =
            instances.list(InstanceFilter(userId = userId, since = now - GRACE_PERIOD_MS, until = now))
                .map { it.reminderId to it.scheduledTime }
                .toSet()
        val rules = spacingRules?.active(userId).orEmpty()
        for (spec in dueWhileAwayWithSpacing(reminders.list(userId), rules, now, handled, ZoneId.systemDefault())) {
            post(spec)
        }
    }
}

/** Defers building the WorkManager-backed gateway to first use, so construction never initializes WorkManager. */
private class LazyTaskGateway(build: () -> TierGateway) : TierGateway {
    private val delegate by lazy(build)

    override suspend fun arm(spec: com.taskrx.core.notifications.NotificationSpec) = delegate.arm(spec)

    override suspend fun cancel(id: String) = delegate.cancel(id)

    override suspend fun armed() = delegate.armed()
}
