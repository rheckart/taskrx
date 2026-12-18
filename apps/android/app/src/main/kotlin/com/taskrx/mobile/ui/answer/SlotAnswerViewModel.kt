package com.taskrx.mobile.ui.answer

import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.DEFAULT_PROFILE_NAME
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.isAnswerable
import com.taskrx.core.domain.normalizeProfileId
import com.taskrx.core.spacing.batchGroupForReminder
import com.taskrx.core.time.localDayBounds
import com.taskrx.core.timeline.ProjectTimelineInput
import com.taskrx.core.timeline.TimelineRow
import com.taskrx.core.timeline.TimelineWindow
import com.taskrx.core.timeline.projectTimeline
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** State of the Slot Quick-Answer screen opened from a merged medication slot notification. */
sealed interface SlotAnswerState {
    data object Loading : SlotAnswerState

    data object InvalidLink : SlotAnswerState

    data class Failed(val message: String) : SlotAnswerState

    data class Loaded(
        val profileId: String,
        val profileName: String?,
        val scheduledTime: Long,
        val batchGroup: String?,
        val rows: List<TimelineRow>,
        val busy: Boolean = false,
    ) : SlotAnswerState
}

/**
 * Loads and answers the medications belonging to one `(profileId, scheduledTime, batchGroup)`
 * slot so a merged shade notification tap lets the person answer doses individually or in bulk.
 */
class SlotAnswerViewModel(
    private val app: AppContainer,
    private val toast: (ToastRequest) -> Unit = app.toaster::show,
    private val log: (String, Throwable) -> Unit = { what, e -> Log.e("slot", what, e) },
    private val zone: () -> ZoneId = { ZoneId.systemDefault() },
) : ViewModel() {
    private val mutable = MutableStateFlow<SlotAnswerState>(SlotAnswerState.Loading)
    val state: StateFlow<SlotAnswerState> = mutable

    private var targetProfileId: String? = null
    private var targetScheduledTime: Long? = null
    private var targetBatchGroup: String? = null

    fun load(profileId: String?, scheduledTime: Long?, batchGroup: String?): Job {
        if (scheduledTime == null) {
            mutable.value = SlotAnswerState.InvalidLink
            return Job().also { it.complete() }
        }
        val normalizedProfile = normalizeProfileId(profileId)
        val normalizedGroup = batchGroup?.trim()?.ifEmpty { null }
        targetProfileId = normalizedProfile
        targetScheduledTime = scheduledTime
        targetBatchGroup = normalizedGroup
        return viewModelScope.launch {
            mutable.value = readState(normalizedProfile, scheduledTime, normalizedGroup)
        }
    }

    fun refresh(): Job {
        val profileId = targetProfileId
        val scheduledTime = targetScheduledTime
        val batchGroup = targetBatchGroup
        if (profileId == null || scheduledTime == null) return Job().also { it.complete() }
        return viewModelScope.launch {
            mutable.value = readState(profileId, scheduledTime, batchGroup)
        }
    }

    fun answerAll(action: BatchAction): Job {
        val loaded = mutable.value as? SlotAnswerState.Loaded ?: return Job().also { it.complete() }
        if (loaded.busy) return Job().also { it.complete() }
        val openIds = loaded.rows.filter { isAnswerable(it.status) }.map { it.reminderId }
        if (openIds.isEmpty()) return Job().also { it.complete() }
        return submitAnswer(loaded, action, openIds)
    }

    fun answerOne(reminderId: String, action: BatchAction): Job {
        val loaded = mutable.value as? SlotAnswerState.Loaded ?: return Job().also { it.complete() }
        if (loaded.busy) return Job().also { it.complete() }
        return submitAnswer(loaded, action, listOf(reminderId))
    }

    private fun submitAnswer(
        loaded: SlotAnswerState.Loaded,
        action: BatchAction,
        reminderIds: List<String>,
    ): Job =
        viewModelScope.launch {
            mutable.update { if (it is SlotAnswerState.Loaded) it.copy(busy = true) else it }
            try {
                val result = app.batch.answer(action, loaded.scheduledTime, reminderIds)
                if (result.failed > 0) {
                    toast(
                        ToastRequest(
                            app.appContext.getString(R.string.today_toast_could_not_answer_partial, result.failed, reminderIds.size),
                            ToastKind.Error,
                        ),
                    )
                } else if (reminderIds.size == 1) {
                    val rowName = loaded.rows.firstOrNull { it.reminderId == reminderIds.single() }?.name.orEmpty()
                    toast(singleDoseToast(action, rowName))
                } else {
                    toast(batchDoseToast(action, result.changed))
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("answering slot doses failed", e)
                toast(ToastRequest(app.appContext.getString(R.string.today_toast_could_not_answer_doses), ToastKind.Error))
            }
            mutable.value = readState(loaded.profileId, loaded.scheduledTime, loaded.batchGroup)
        }

    private fun singleDoseToast(action: BatchAction, name: String): ToastRequest =
        when (action) {
            BatchAction.Take ->
                ToastRequest(app.appContext.getString(R.string.today_toast_recorded_as_taken, name), ToastKind.Success)
            BatchAction.Skip ->
                ToastRequest(app.appContext.getString(R.string.today_toast_task_skipped, name), ToastKind.Success)
            BatchAction.Snooze ->
                ToastRequest(
                    app.appContext.getString(R.string.answer_snoozed_toast, app.settings.snoozeMinutes.value),
                    ToastKind.Info,
                )
        }

    private fun batchDoseToast(action: BatchAction, changed: Int): ToastRequest {
        val message =
            when (action) {
                BatchAction.Take -> app.appContext.getString(R.string.today_toast_doses_taken, changed)
                BatchAction.Skip -> app.appContext.getString(R.string.today_toast_doses_skipped, changed)
                BatchAction.Snooze ->
                    app.appContext.getString(
                        R.string.today_toast_doses_snoozed,
                        changed,
                        app.settings.snoozeMinutes.value,
                    )
            }
        return ToastRequest(message, if (action == BatchAction.Snooze) ToastKind.Info else ToastKind.Success)
    }

    private suspend fun readState(
        profileId: String,
        scheduledTime: Long,
        batchGroup: String?,
    ): SlotAnswerState =
        try {
            val userId = app.session.userId
            val now = app.clock()
            val currentZone = zone()
            val window = localDayBounds(scheduledTime, 0, currentZone)
            val reminders = app.reminders.list(userId, kind = ReminderKind.Medication, includeInactive = true, profileId = profileId)
            val instances =
                app.instances.list(
                    InstanceFilter(
                        userId = userId,
                        reminderKind = ReminderKind.Medication,
                        since = window.start,
                        until = window.end,
                    ),
                )
            val projected =
                projectTimeline(
                    ProjectTimelineInput(
                        reminders = reminders,
                        instances = instances,
                        window = TimelineWindow(window.start, window.end),
                        now = now,
                        zone = currentZone,
                    ),
                )
            val spacingRules = app.spacingRules.active(userId, profileId)
            val rows =
                projected
                    .filter { row ->
                        row.kind == ReminderKind.Medication &&
                            row.scheduledTime == scheduledTime &&
                            batchGroupForReminder(profileId, row.reminderId, spacingRules)?.trim()?.ifEmpty { null } == batchGroup
                    }
                    .sortedWith(compareBy<TimelineRow>({ it.name }, { it.reminderId }))

            val activeProfiles = app.profiles.active(userId)
            val profileName =
                if (activeProfiles.size > 1) {
                    activeProfiles.firstOrNull { it.id == profileId }?.name?.trim()?.ifEmpty { null }
                        ?: if (profileId == DEFAULT_PROFILE_ID) DEFAULT_PROFILE_NAME else null
                } else {
                    null
                }

            SlotAnswerState.Loaded(
                profileId = profileId,
                profileName = profileName,
                scheduledTime = scheduledTime,
                batchGroup = batchGroup,
                rows = rows,
            )
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            log("loading slot doses failed", e)
            SlotAnswerState.Failed(e.message ?: app.appContext.getString(R.string.answer_load_failed_fallback))
        }
}
