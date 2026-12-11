package com.taskrx.mobile.ui.today

import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.asneeded.takings
import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.isAnswerable
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.withOverride
import com.taskrx.core.spacing.SpacingStatus
import com.taskrx.core.spacing.spacingStatusesForProfile
import com.taskrx.core.tasks.TaskRescheduleOutcome
import com.taskrx.core.tasks.TaskReschedulePlan
import com.taskrx.core.tasks.planTaskReschedule
import com.taskrx.core.time.takenAtOrNull
import com.taskrx.mobile.data.CreateReminderInstanceInput
import com.taskrx.mobile.format.formatDayTime
import com.taskrx.mobile.format.undoToast
import com.taskrx.mobile.undo.UndoResult
import com.taskrx.core.time.localDayBounds
import com.taskrx.core.tasks.TaskSections
import com.taskrx.core.tasks.TasksTabInput
import com.taskrx.core.tasks.assembleTasksTab
import com.taskrx.core.tasks.taskWindow
import com.taskrx.core.undo.undoableInstanceIds
import com.taskrx.core.timeline.ProjectTimelineInput
import com.taskrx.core.timeline.TimelineRow
import com.taskrx.core.timeline.TimelineWindow
import com.taskrx.core.timeline.projectTimeline
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.asneeded.AsNeededEntry
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.data.UpdateReminderPatch
import com.taskrx.mobile.dose.RecordResult
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

data class TodayState(
    /** 0 is today, -1 yesterday. Positive only on the Tasks tab: see [TodayViewModel.nextDay]. */
    val dayOffset: Int = 0,
    /** Local midnight of the day shown, for naming it. */
    val windowStart: Long,
    val rows: List<TimelineRow> = emptyList(),
    val loading: Boolean = true,
    val refreshing: Boolean = false,
    val error: String? = null,
    /** Show only what is still to do. The rows are all kept, so turning it off needs no re-read. On to begin with: a day opens on what is left. */
    val hideCompleted: Boolean = true,
    /** The Instances whose answer can be taken back from the row (see [TodayViewModel.undo]). */
    val undoable: Set<String> = emptySet(),
    /** The Tasks tab's Overdue, Due today and Upcoming: Overdue reaches back past the week ahead. */
    val sections: TaskSections = TaskSections(emptyList(), emptyList(), emptyList()),
    /** The tab open: the day is split by Kind, medications first. The projection stays Kind-neutral; only the screen filters. */
    val kind: ReminderKind = ReminderKind.Medication,
    /** Whether the person picked a tab. Until they do, the tab follows [defaultKind]. */
    val kindChosen: Boolean = false,
    /** Medications taken as needed, for the card at the top of the Medications tab. Not part of any day's rows. */
    val asNeeded: List<AsNeededEntry> = emptyList(),
    /** The move dialog, when one is open: the occurrence, its Reminder and the rows already minted for it. */
    val move: MoveDraft? = null,
    /** Notices still waiting for a decision: the More menu's count. */
    val noticeCount: Int = 0,
    /** Active spacing rules for the active profile, used to split batches deterministically (ADR 0024). */
    val spacingRules: List<SpacingRule> = emptyList(),
    /** Active user-declared spacing waits keyed by reminder id (ADR 0024). */
    val spacingByReminderId: Map<String, SpacingStatus> = emptyMap(),
    /** Names of reminders in the active profile so spacing lines can name the partner reminder. */
    val reminderNamesById: Map<String, String> = emptyMap(),
    /** Fixed IANA zone ids keyed by reminder id, for showing fixed-timezone badges on Today rows. */
    val fixedZonesByReminderId: Map<String, String> = emptyMap(),
) {
    /** The rows of the open tab, done or not. */
    val tabRows: List<TimelineRow>
        get() = rows.filter { it.kind == kind }

    /** What the list draws: every row of the open tab, or all but the completed and skipped ones. */
    val visibleRows: List<TimelineRow>
        get() = if (hideCompleted) tabRows.filter { it.status != InstanceStatus.Completed && it.status != InstanceStatus.Skipped } else tabRows

    /**
     * Whether the day can move forward. A medication's day stops at today: on a future day every dose
     * is ahead of now, and the Occurrences it shows are guesses. A task is worth looking ahead for.
     */
    val canGoForward: Boolean
        get() = kind == ReminderKind.Task || dayOffset < 0

    /** How many rows of each Kind still want an answer, for the badge on its tab. */
    val toDoByKind: Map<ReminderKind, Int>
        get() =
            mapOf(
                // Medications keep the day view, so their count is the day's answerable rows.
                ReminderKind.Medication to rows.count { it.kind == ReminderKind.Medication && isAnswerable(it.status) },
                // Tasks count what the Tasks tab shows as waiting: every Overdue row, and the
                // answerable rows of today. Upcoming is ahead, so it is not a badge.
                ReminderKind.Task to sections.overdue.size + sections.dueToday.count { isAnswerable(it.status) },
            )
}

private const val DAY_MS = 24 * 60 * 60_000L

/**
 * The Today timeline. Mirrors archive/expo-rn:apps/mobile/app/(app)/index.tsx.
 *
 * Every rule about what the day contains lives in :core's `projectTimeline`. This class
 * does three things only: pick the window, read the two tables, and hand what comes back
 * to the screen. If a decision about ordering, deduplication or what counts as "next"
 * ever appears below, it is in the wrong file.
 *
 * The one thing it does beyond read-and-project is run the missed sweep, so a moment that
 * has run out of time reads as Missed here rather than as still waiting for an answer.
 * That is an ordering, not a decision, and the ordering is deliberate: the day is shown
 * first and re-projected after, so a long absence never leaves someone looking at a
 * skeleton while hundreds of rows are written.
 */
class TodayViewModel(
    private val app: AppContainer,
    private val zone: () -> ZoneId = { ZoneId.systemDefault() },
    /** The missed sweep: `(userId, now)` to how many it recorded. A parameter so a test can make it fail. */
    private val sweep: suspend (String, Long) -> Int = app.sweep::run,
    private val log: (String, Throwable) -> Unit = { what, e -> Log.e("today", what, e) },
    private val toast: (ToastRequest) -> Unit = app.toaster::show,
    /** Takes an answer back, by Instance id. A parameter so a test can make it fail. */
    private val undoAnswer: suspend (String) -> UndoResult = app.undo::undo,
) : ViewModel() {
    private val mutable =
        MutableStateFlow(TodayState(windowStart = localDayBounds(app.clock(), 0, zone()).start))
    val state: StateFlow<TodayState> = mutable

    /** Loads are serialized: a second one waits for the first, so the sweep never overlaps itself here. */
    private val loads = Mutex()

    fun previousDay(): Job = moveTo(mutable.value.dayOffset - 1)

    /** Forward only as far as today for medications; without limit for tasks. */
    fun nextDay(): Job = moveTo(mutable.value.dayOffset + 1)

    fun today(): Job = moveTo(0)

    fun selectKind(kind: ReminderKind): Job {
        mutable.update { it.copy(kind = kind, kindChosen = true) }
        // Medications do not look ahead: leaving a future day of tasks comes back to today.
        return if (kind == ReminderKind.Medication && mutable.value.dayOffset > 0) today() else Job().also { it.complete() }
    }

    /** Records a dose of an as-needed medication as taken now, and re-reads so its countdown starts. */
    fun takeAsNeeded(medication: Reminder): Job =
        viewModelScope.launch {
            try {
                if (app.doses.record(medication, app.clock()) == RecordResult.AlreadyRecorded) {
                    toast(ToastRequest(app.appContext.getString(R.string.today_toast_already_recorded_this_time), ToastKind.Error))
                } else {
                    toast(ToastRequest(app.appContext.getString(R.string.today_toast_recorded_as_taken, medication.name), ToastKind.Success))
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("recording an as-needed dose failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.common_could_not_record), ToastKind.Error))
            }
            loads.withLock { load() }
        }

    fun toggleHideCompleted() = mutable.update { it.copy(hideCompleted = !it.hideCompleted) }

    /**
     * Moves the time a completed dose was taken to [hour]:[minute] on the day it was
     * scheduled for. A time that has not happened yet is refused: a dose cannot have been
     * taken in the future.
     */
    fun changeTakenTime(row: TimelineRow, hour: Int, minute: Int): Job =
        viewModelScope.launch {
            val instanceId = row.instanceId ?: return@launch
            if (row.status != InstanceStatus.Completed) return@launch
            val taken = takenAtOrNull(row.scheduledTime, hour, minute, app.clock(), zone())
            if (taken == null) {
                toast(ToastRequest(app.appContext.getString(R.string.common_time_not_happened), ToastKind.Error))
                return@launch
            }
            try {
                app.instances.changeCompletedAt(instanceId, taken)
                // A dose of an as-needed medication starts its wait from when it was taken.
                app.notifications.rescheduleAfterWrite(app.session.userId)
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_time_updated), ToastKind.Success))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("changing the time taken failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_could_not_change_time), ToastKind.Error))
            }
            loads.withLock { load() }
        }

    /** Takes a row's answer back: a take, a skip or a snooze. The day is re-read afterwards. */
    fun undo(row: TimelineRow): Job =
        viewModelScope.launch {
            val instanceId = row.instanceId ?: return@launch
            try {
                toast(undoToast(undoAnswer(instanceId)))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("undoing an answer failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.common_could_not_undo), ToastKind.Error))
            }
            loads.withLock { load() }
        }

    /**
     * Takes, snoozes or skips every dose in [rows], which share one moment. Which rows form
     * a batch is `batchSlots` in :core; this only reports how it went and re-reads the day.
     * [hour] and [minute], for a Take, are when the doses were taken; without them it is now.
     */
    fun answerSlot(rows: List<TimelineRow>, action: BatchAction, hour: Int? = null, minute: Int? = null): Job =
        viewModelScope.launch {
            val first = rows.firstOrNull() ?: return@launch
            // A time only means something for a Take; the screen asks for one when a dose was missed.
            var takenAt: Long? = null
            if (action == BatchAction.Take && hour != null && minute != null) {
                takenAt = takenAtOrNull(first.scheduledTime, hour, minute, app.clock(), zone())
                if (takenAt == null) {
                    toast(ToastRequest(app.appContext.getString(R.string.common_time_not_happened), ToastKind.Error))
                    return@launch
                }
            }
            try {
                val result = app.batch.answer(action, first.scheduledTime, rows.map { it.reminderId }, takenAt)
                toast(
                    if (result.failed > 0) {
                        ToastRequest(
                            app.appContext.getString(R.string.today_toast_could_not_answer_partial, result.failed, rows.size),
                            ToastKind.Error,
                        )
                    } else {
                        val message =
                            when (action) {
                                BatchAction.Take -> app.appContext.getString(R.string.today_toast_doses_taken, result.changed)
                                BatchAction.Skip -> app.appContext.getString(R.string.today_toast_doses_skipped, result.changed)
                                BatchAction.Snooze ->
                                    app.appContext.getString(
                                        R.string.today_toast_doses_snoozed,
                                        result.changed,
                                        app.settings.snoozeMinutes.value,
                                    )
                            }
                        ToastRequest(message, if (action == BatchAction.Snooze) ToastKind.Info else ToastKind.Success)
                    },
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("answering a slot failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_could_not_answer_doses), ToastKind.Error))
            }
            loads.withLock { load() }
        }

    /**
     * Answers one task from its row, without the answer screen: Done, Snooze or Skip.
     *
     * A late Done is stamped with the moment the task was due, as Catch up does, so clearing
     * up after the fact reads consistently however it was reached. Done, Snoozed and Skipped
     * are the words here — a task is not a dose, so the slot path's "doses taken" would be wrong.
     */
    fun answerTask(row: TimelineRow, action: BatchAction): Job =
        viewModelScope.launch {
            try {
                val takenAt = if (action == BatchAction.Take) row.scheduledTime else null
                val result = app.batch.answer(action, row.scheduledTime, listOf(row.reminderId), takenAt)
                toast(
                    if (result.failed > 0) {
                        ToastRequest(app.appContext.getString(R.string.today_toast_could_not_answer_task, row.name), ToastKind.Error)
                    } else {
                        when (action) {
                            BatchAction.Take ->
                                ToastRequest(app.appContext.getString(R.string.today_toast_task_done, row.name), ToastKind.Success)
                            BatchAction.Skip ->
                                ToastRequest(app.appContext.getString(R.string.today_toast_task_skipped, row.name), ToastKind.Success)
                            BatchAction.Snooze ->
                                ToastRequest(
                                    app.appContext.getString(
                                        R.string.today_toast_task_snoozed,
                                        row.name,
                                        app.settings.snoozeMinutes.value,
                                    ),
                                    ToastKind.Info,
                                )
                        }
                    },
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("answering a task from its row failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_could_not_answer_task, row.name), ToastKind.Error))
            }
            loads.withLock { load() }
        }

    /**
     * Opens the move dialog for one task row.
     *
     * The Instances already minted for that moment are read here, not in the dialog, because
     * whether a move is allowed depends on them: an answered row is history, and an open one
     * has its time written to the server with no path to update it. Reading them is also why
     * this is not done from the answer screen - opening that mints a `pending` row, which
     * would refuse the very move the person came to make.
     */
    fun beginMove(row: TimelineRow): Job =
        viewModelScope.launch {
            try {
                val reminder = app.reminders.get(row.reminderId) ?: return@launch
                val instances = app.instances.allForOccurrence(app.session.userId, row.reminderId, row.scheduledTime)
                mutable.update { it.copy(move = MoveDraft(row, reminder, instances)) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("opening a move failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_could_not_open_task), ToastKind.Error))
            }
        }

    fun cancelMove() = mutable.update { it.copy(move = null) }

    /**
     * Reschedules the occurrence the dialog is showing to [to], using `:core`'s
     * [planTaskReschedule]: an open moment moves via an override (or updating `OnceTimes` when
     * pulled earlier), while an overdue, opened, or snoozed moment defers via a `Snoozed`
     * Reminder Instance.
     */
    fun confirmMove(to: Long): Job =
        viewModelScope.launch {
            val draft = mutable.value.move ?: return@launch
            val userId = app.session.userId
            val now = app.clock()
            val outcome = planTaskReschedule(draft.reminder, draft.row.scheduledTime, to, now, draft.instances)
            if (outcome !is TaskRescheduleOutcome.Allowed) {
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_cannot_move), ToastKind.Error))
                return@launch
            }

            try {
                when (val plan = outcome.plan) {
                    is TaskReschedulePlan.MoveOverride -> {
                        app.reminders.update(
                            draft.reminder.id,
                            UpdateReminderPatch(
                                overrides =
                                    draft.reminder.overrides.withOverride(
                                        OccurrenceOverride(from = plan.from, to = plan.to),
                                    ),
                            ),
                        )
                        app.notifications.rescheduleAfterWrite(userId)
                        mutable.update { it.copy(move = null) }
                        toast(ToastRequest(app.appContext.getString(R.string.today_toast_task_moved, draft.row.name), ToastKind.Success))
                    }
                    is TaskReschedulePlan.RescheduleOnce -> {
                        app.reminders.update(
                            draft.reminder.id,
                            UpdateReminderPatch(
                                schedule = onceTimes(plan.to),
                                overrides = emptyList(),
                            ),
                        )
                        app.notifications.rescheduleAfterWrite(userId)
                        mutable.update { it.copy(move = null) }
                        toast(ToastRequest(app.appContext.getString(R.string.today_toast_task_moved, draft.row.name), ToastKind.Success))
                    }
                    is TaskReschedulePlan.DeferInstance -> {
                        var instance = app.instances.findAnswerableForOccurrence(userId, draft.reminder.id, plan.scheduledTime)
                        if (instance == null) {
                            if (app.instances.findAnyForOccurrence(userId, draft.reminder.id, plan.scheduledTime) != null) {
                                toast(ToastRequest(app.appContext.getString(R.string.today_toast_cannot_move), ToastKind.Error))
                                return@launch
                            }
                            instance =
                                app.instances.create(
                                    CreateReminderInstanceInput(
                                        userId = userId,
                                        reminderId = draft.reminder.id,
                                        reminderKind = draft.reminder.kind,
                                        scheduledTime = plan.scheduledTime,
                                    ),
                                )
                        }
                        app.instances.markSnoozed(instance.id, plan.until)
                        val armed =
                            try {
                                val didArm = app.notifications.scheduler.snooze(draft.reminder.id, plan.scheduledTime, plan.until)
                                app.notifications.rescheduleAfterWrite(userId)
                                app.notifications.dismissPosted(plan.scheduledTime, listOf(draft.reminder.id))
                                didArm
                            } catch (e: CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                log("arming rescheduled task failed", e)
                                false
                            }
                        mutable.update { it.copy(move = null) }
                        val message =
                            if (armed) {
                                app.appContext.getString(
                                    R.string.today_toast_task_rescheduled_for,
                                    draft.row.name,
                                    formatDayTime(plan.until, zone()),
                                )
                            } else {
                                app.appContext.getString(R.string.common_put_off_for_now)
                            }
                        toast(ToastRequest(message, ToastKind.Info))
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("moving a task failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_could_not_move, draft.row.name), ToastKind.Error))
            }
            loads.withLock { load() }
        }

    private fun moveTo(requested: Int): Job {        val offset = if (mutable.value.canGoForward) requested else minOf(0, requested)
        if (offset == mutable.value.dayOffset) return Job().also { it.complete() }
        mutable.update { it.copy(dayOffset = offset, loading = true) }
        return refresh()
    }

    /** Re-reads the day. Called on every resume, and on pull-to-refresh also syncs with Relay first. */
    fun refresh(pulled: Boolean = false): Job =
        viewModelScope.launch {
            if (pulled) {
                mutable.update { it.copy(refreshing = true) }
                app.sync?.syncNow()
            }
            loads.withLock { load() }
        }

    private suspend fun load() {
        val userId = app.session.userId
        val now = app.clock()
        val offset = mutable.value.dayOffset
        val window = localDayBounds(now, offset, zone())
        mutable.update { it.copy(windowStart = window.start) }

        suspend fun project() {
            // No Kind filter: the day is both Kinds interleaved. `includeInactive`
            // because a stopped reminder's recorded Instances are still part of the day;
            // which of them predict new Occurrences is the projection's decision.
            val profileId = app.activeProfileId.value
            val reminders = app.reminders.list(userId, includeInactive = true, profileId = profileId)
            val instances = app.instances.list(InstanceFilter(userId, since = window.start, until = window.end))
            val projected =
                projectTimeline(ProjectTimelineInput(reminders, instances, TimelineWindow(window.start, window.end), now, zone()))
            // On a day ahead every row is ahead of now, so the first would be badged NEXT: "do this now"
            // about something not due for a day.
            val rows = if (offset > 0) projected.map { it.copy(isNext = false) } else projected

            // The Tasks tab is not one day: :core's `assembleTasksTab` decides its rows from a
            // fortnight's projection, the stored task rows from before it, and the latest moment
            // of a task with no row at all. This reads those two sets of rows.
            val tasksWindow = taskWindow(now, zone())
            val sections =
                assembleTasksTab(
                    TasksTabInput(
                        reminders = reminders,
                        instances = app.instances.list(InstanceFilter(userId, since = tasksWindow.start, until = tasksWindow.end)),
                        olderInstances = app.instances.list(InstanceFilter(userId, reminderKind = ReminderKind.Task, until = tasksWindow.start - 1)),
                        now = now,
                        zone = zone(),
                    ),
                )

            val undoable = undoableInstanceIds(rows + sections.overdue + sections.dueToday + sections.upcoming.flatMap { it.rows }, reminders, zone())
            // Nobody with no medication to take should open on an empty Medications tab: it opens on
            // Tasks until they have one, or choose a tab themselves.
            val noMedications =
                reminders.none { it.kind == ReminderKind.Medication && it.active } &&
                    rows.none { it.kind == ReminderKind.Medication && isAnswerable(it.status) }
            val opensOn = if (noMedications) ReminderKind.Task else ReminderKind.Medication
            val spacingRules = app.spacingRules.active(userId, profileId)
            val asNeededReminders =
                reminders.filter { it.active && it.kind == ReminderKind.Medication && it.schedule is AsNeededTimes }.sortedBy { it.name.lowercase() }
            val recentInstances =
                if (asNeededReminders.isNotEmpty() || spacingRules.isNotEmpty()) {
                    // Two days back, by the Instance's own moment: room for a time moved after the fact.
                    app.instances.list(InstanceFilter(userId, since = now - 2 * DAY_MS))
                } else {
                    emptyList()
                }
            val asNeeded = asNeededReminders.map { AsNeededEntry(it, it.schedule as AsNeededTimes, takings(recentInstances, it.id)) }
            val spacingByReminderId =
                if (spacingRules.isEmpty()) {
                    emptyMap()
                } else {
                    spacingStatusesForProfile(reminders, profileId, spacingRules, recentInstances, now)
                        .associateBy { it.reminderId }
                }
            val reminderNamesById = reminders.associate { it.id to it.name }
            val fixedZonesByReminderId =
                reminders.mapNotNull { r ->
                    (r.timezonePolicy as? TimezonePolicy.FixedZone)?.let { r.id to it.zoneId }
                }.toMap()
            // A different day was asked for while this one was reading; its load follows.
            if (mutable.value.dayOffset == offset) {
                mutable.update {
                    it.copy(
                        rows = rows,
                        sections = sections,
                        undoable = undoable,
                        asNeeded = asNeeded,
                        error = null,
                        kind = if (it.kindChosen) it.kind else opensOn,
                        noticeCount = app.notices.unresolvedCount(userId),
                        spacingRules = spacingRules,
                        spacingByReminderId = spacingByReminderId,
                        reminderNamesById = reminderNamesById,
                        fixedZonesByReminderId = fixedZonesByReminderId,
                    )
                }
            }
        }

        try {
            project()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            mutable.update { it.copy(error = e.message ?: app.appContext.getString(R.string.common_unknown_error)) }
        } finally {
            // Another day asked for while this one read: its load is queued and clears
            // loading itself, so this one must not reveal the old day under the new heading.
            mutable.update { if (it.dayOffset == offset) it.copy(loading = false, refreshing = false) else it }
        }

        // After the day is on screen, and the day is re-projected only if it recorded something.
        try {
            if (sweep(userId, now) > 0) project()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // Not surfaced: the timeline above is correct either way, and the sweep runs again on the next resume.
            log("sweep after timeline read failed", e)
        }
    }
}
