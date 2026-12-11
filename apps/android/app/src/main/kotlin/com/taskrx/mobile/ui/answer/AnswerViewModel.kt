package com.taskrx.mobile.ui.answer

import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.taskrx.core.domain.ANSWERABLE_STATUSES
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.schedule.scheduledDoseUnitsAt
import com.taskrx.mobile.AppContainer
import com.taskrx.mobile.R
import com.taskrx.mobile.data.CreateReminderInstanceInput
import com.taskrx.core.snooze.rescheduleInstant
import com.taskrx.core.time.takenAtOrNull
import com.taskrx.mobile.format.formatDayTime
import com.taskrx.mobile.format.formatTime
import com.taskrx.mobile.format.undoToast
import com.taskrx.mobile.undo.UndoResult
import com.taskrx.mobile.format.wordsFor
import com.taskrx.mobile.images.LabelImage
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.components.ToastRequest
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** What the answer screen is showing. */
sealed interface AnswerState {
    data object Loading : AnswerState

    /** The link named no Reminder and moment: opened from somewhere other than the timeline or a notification. */
    data object InvalidLink : AnswerState

    data class Failed(val message: String) : AnswerState

    data class Loaded(
        val reminder: Reminder,
        val scheduledTime: Long,
        val instance: ReminderInstance,
        val action: Action = Action.Idle,
        /** Set once an answer has been recorded: when, for the confirmation card. */
        val recordedAt: Long? = null,
        /** An answer that failed to record. The buttons are live again. */
        val error: String? = null,
        /** Scheduled step dose (or `pillsPerDose` fallback) for medication answers. */
        val defaultDoseUnits: Double? = null,
        /** Official manufacturer label image when `rxcui` is present and cached/fetched. */
        val labelImage: LabelImage? = null,
    ) : AnswerState
}

enum class Action { Idle, Completing, Skipping, Snoozing, Undoing, Done }

/**
 * The answer surface: what became of one Occurrence, of either Kind. Mirrors
 * archive/expo-rn:apps/mobile/app/(app)/dose/log.tsx.
 *
 * Reached from a tap on the timeline and from a notification tap; both carry the same
 * pairing of Reminder and scheduled time. Nothing about it is medication-specific except
 * its words (see `wordsFor`), which is why a task is completed, skipped and snoozed
 * through exactly these buttons.
 *
 * Every answer is followed by a reschedule, so what is armed never lags what is stored.
 */
class AnswerViewModel(
    private val app: AppContainer,
    private val toast: (ToastRequest) -> Unit,
    /**
     * Arms the deferred reminder: `(reminderId, scheduledTime, snoozeUntil)` to whether
     * anything was armed. False only for a Reminder this device cannot find, which this
     * screen cannot reach (it refuses to open on that same lookup); the toast still branches
     * on it, because the one thing worse than an unhelpful message is promising a reminder
     * that was never armed.
     */
    private val armSnooze: suspend (String, Long, Long) -> Boolean = app.notifications.scheduler::snooze,
    /** Takes an answer back, by Instance id. A parameter so a test can make it fail. */
    private val undoAnswer: suspend (String) -> UndoResult = app.undo::undo,
    /** Takes the answered dose out of the shade: `(scheduledTime, reminderIds)`. A parameter so a test can see it called. */
    private val dismiss: (Long, List<String>) -> Unit = app.notifications::dismissPosted,
    private val log: (String, Throwable) -> Unit = { what, e -> Log.e("answer", what, e) },
    private val zone: () -> ZoneId = { ZoneId.systemDefault() },
) : ViewModel() {
    private val mutable = MutableStateFlow<AnswerState>(AnswerState.Loading)
    val state: StateFlow<AnswerState> = mutable

    fun load(reminderId: String?, scheduledTime: Long?): Job =
        viewModelScope.launch {
            if (reminderId == null || scheduledTime == null) {
                mutable.value = AnswerState.InvalidLink
                return@launch
            }
            mutable.value =
                try {
                    open(reminderId, scheduledTime)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    AnswerState.Failed(e.message ?: app.appContext.getString(R.string.answer_load_failed_fallback))
                }
            val loaded = mutable.value as? AnswerState.Loaded ?: return@launch
            if (loaded.reminder.kind == ReminderKind.Medication) {
                val rxcui = runCatching { app.reminders.getRxcui(loaded.reminder.id) }.getOrNull()
                if (!rxcui.isNullOrBlank()) {
                    val bytes = runCatching { app.pillImages.getImageBytes(rxcui) }.getOrNull()
                    if (bytes != null) {
                        mutable.update { current ->
                            if (current is AnswerState.Loaded && current.reminder.id == loaded.reminder.id) {
                                current.copy(labelImage = LabelImage(bytes))
                            } else {
                                current
                            }
                        }
                    }
                }
            }
        }

    private suspend fun open(reminderId: String, scheduledTime: Long): AnswerState {
        val userId = app.session.userId
        val reminder =
            app.reminders.get(reminderId) ?: return AnswerState.Failed(app.appContext.getString(R.string.answer_not_found))

        // One lookup, not two: the unanswered Instance for this exact pairing is the row
        // the buttons act on. Minting it here rather than at alarm time keeps the table a
        // record of what the person did and not a materialized copy of the schedule.
        //
        // "Unanswered" includes Snoozed: a snooze is a deferral, so coming back to the
        // same moment must find the row it already made. A moment already Completed or
        // Skipped opens on its recorded answer, with Undo, rather than minting a second
        // pending Instance beside it (issue #21): one Occurrence is one Instance on every
        // device (ADR 0018).
        val defaultDoseUnits = scheduledDoseUnitsAt(reminder, scheduledTime, zone())
        val answered =
            app.instances.findAnswerableForOccurrence(userId, reminderId, scheduledTime)
                ?: app.instances.findAnyForOccurrence(userId, reminderId, scheduledTime)
        if (answered != null && answered.status !in ANSWERABLE_STATUSES) {
            return AnswerState.Loaded(
                reminder,
                scheduledTime,
                answered,
                action = Action.Done,
                recordedAt = answered.completedAt ?: answered.updatedAt,
                defaultDoseUnits = defaultDoseUnits,
            )
        }
        val instance =
            answered
                ?: app.instances.create(
                    CreateReminderInstanceInput(
                        userId = userId,
                        reminderId = reminderId,
                        // Off the Reminder, never hardcoded: it decides whether the
                        // Instance counts toward Adherence.
                        reminderKind = reminder.kind,
                        scheduledTime = scheduledTime,
                    ),
                )
        return AnswerState.Loaded(reminder, scheduledTime, instance, defaultDoseUnits = defaultDoseUnits)
    }

    /**
     * Records the answer as done now, or at [hour]:[minute] on the day it was scheduled for when
     * the person says when (the screen asks for a missed dose). A time still ahead writes nothing.
     * Optional [unitsConsumed] overrides the scheduled dose size for medications.
     */
    fun complete(hour: Int? = null, minute: Int? = null, unitsConsumed: Double? = null): Job {
        val stated = hour != null && minute != null
        if (stated) {
            val loaded = mutable.value as? AnswerState.Loaded
            if (loaded != null && takenAtOrNull(loaded.scheduledTime, hour, minute, app.clock(), zone()) == null) {
                toast(ToastRequest(app.appContext.getString(R.string.common_time_not_happened), ToastKind.Error))
                return Job().also { it.complete() }
            }
        }
        if (unitsConsumed != null && (!unitsConsumed.isFinite() || unitsConsumed <= 0.0)) {
            toast(ToastRequest(app.appContext.getString(R.string.common_dose_gt_zero), ToastKind.Error))
            return Job().also { it.complete() }
        }
        return answer(Action.Completing, failure = app.appContext.getString(R.string.answer_record_failed_retry)) { loaded ->
            val now = app.clock()
            val at = if (stated) takenAtOrNull(loaded.scheduledTime, hour, minute, now, zone()) ?: now else now
            val units =
                if (loaded.reminder.kind == ReminderKind.Medication) {
                    unitsConsumed ?: scheduledDoseUnitsAt(loaded.reminder, loaded.scheduledTime, zone())
                } else {
                    null
                }
            val updated = app.instances.markCompleted(loaded.instance.id, at, unitsConsumed = units)
            toast(ToastRequest(wordsFor(loaded.reminder.kind).completed, ToastKind.Success))
            at to updated
        }
    }

    fun skip(): Job =
        answer(Action.Skipping, failure = app.appContext.getString(R.string.answer_skip_failed_retry)) { loaded ->
            val updated = app.instances.markSkipped(loaded.instance.id)
            toast(ToastRequest(wordsFor(loaded.reminder.kind).skipped, ToastKind.Success))
            app.clock() to updated
        }

    /**
     * Writes the deferral down and then arms the deferred reminder. The row goes first,
     * so a failure to arm still leaves the deferral recorded (the row is what syncs).
     * One instant is decided here and used for both: two readings of the clock would let
     * the stored deferral and the armed alarm name different moments.
     */
    fun snooze(): Job {
        val minutes = app.settings.snoozeMinutes.value
        return putOff(
            Action.Snoozing,
            app.appContext.getString(R.string.answer_snooze_failed),
            { it + minutes * 60_000L },
        ) { app.appContext.getString(R.string.answer_snoozed_toast, minutes) }
    }

    /**
     * "Pick a time": the same deferral as [snooze], to a clock time later today. The person
     * chose a time, so the toast names it. A time that is not ahead of now writes nothing
     * and says so; the picker cannot tell the person it is behind them.
     */
    fun rescheduleTo(hour: Int, minute: Int): Job {
        val at = rescheduleInstant(app.clock(), hour, minute)
        if (at == null) {
            toast(ToastRequest(app.appContext.getString(R.string.answer_pick_time_later_today), ToastKind.Error))
            return Job().also { it.complete() }
        }
        return putOff(
            Action.Snoozing,
            app.appContext.getString(R.string.answer_reschedule_failed),
            { at },
        ) { app.appContext.getString(R.string.answer_set_for_toast, formatTime(at)) }
    }

    /**
     * "Pick another day": defers a task to any chosen instant in the future.
     */
    fun rescheduleToInstant(at: Long): Job {
        if (at <= app.clock()) {
            toast(ToastRequest(app.appContext.getString(R.string.answer_pick_future_moment), ToastKind.Error))
            return Job().also { it.complete() }
        }
        return putOff(
            Action.Snoozing,
            app.appContext.getString(R.string.answer_reschedule_failed),
            { at },
        ) { app.appContext.getString(R.string.answer_set_for_toast, formatDayTime(at)) }
    }

    /**
     * Takes the answer just recorded back (ADR 0008), so the moment can be answered again.
     * Acts on the Instance this screen opened, which is the row just answered. A refusal
     * (the moment was opened again somewhere else, say) leaves the answer as it was and says why.
     */
    fun undo(): Job =
        viewModelScope.launch {
            val loaded = mutable.value as? AnswerState.Loaded ?: return@launch
            if (loaded.action != Action.Done) return@launch
            mutable.value = loaded.copy(action = Action.Undoing, error = null)
            try {
                val result = undoAnswer(loaded.instance.id)
                toast(undoToast(result))
                mutable.update {
                    val current = it as AnswerState.Loaded
                    if (result is UndoResult.Reopened) {
                        current.copy(instance = result.instance, action = Action.Idle, recordedAt = null)
                    } else {
                        current.copy(action = Action.Done)
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { (it as AnswerState.Loaded).copy(action = Action.Done, error = e.message ?: app.appContext.getString(R.string.answer_undo_failed_fallback)) }
                toast(ToastRequest(app.appContext.getString(R.string.common_could_not_undo), ToastKind.Error))
            }
        }

    private fun putOff(action: Action, failure: String, until: (now: Long) -> Long, armedMessage: () -> String): Job =
        answer(action, failure) { loaded ->
            val snoozeUntil = until(app.clock())
            val updated = app.instances.markSnoozed(loaded.instance.id, snoozeUntil)
            val armed = armSnooze(loaded.reminder.id, loaded.scheduledTime, snoozeUntil)
            toast(ToastRequest(if (armed) armedMessage() else app.appContext.getString(R.string.common_put_off_for_now), ToastKind.Info))
            app.clock() to updated
        }

    private fun answer(
        action: Action,
        failure: String,
        write: suspend (AnswerState.Loaded) -> Pair<Long, ReminderInstance>,
    ): Job =
        viewModelScope.launch {
            val loaded = mutable.value as? AnswerState.Loaded ?: return@launch
            // One answer at a time: a second tap while one is in flight is a double-tap.
            if (loaded.action != Action.Idle) return@launch
            mutable.value = loaded.copy(action = action, error = null)
            try {
                val (at, updated) = write(loaded)
                // The write has happened; a reschedule failure must not read as one.
                app.notifications.rescheduleAfterWrite(app.session.userId)
                clearShade(loaded)
                mutable.update { (it as AnswerState.Loaded).copy(instance = updated, action = Action.Done, recordedAt = at) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                mutable.update { (it as AnswerState.Loaded).copy(action = Action.Idle, error = e.message ?: app.appContext.getString(R.string.answer_record_failed_fallback)) }
                toast(ToastRequest(failure, ToastKind.Error))
            }
        }

    /**
     * Any answer, taken or put off, ends the reminder still sitting in the shade for this moment.
     * Logged and dropped: the row is written, and a failure to tidy the shade is not a failed answer.
     */
    private fun clearShade(loaded: AnswerState.Loaded) {
        try {
            dismiss(loaded.scheduledTime, listOf(loaded.reminder.id))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            log("clearing the shade after answering ${loaded.reminder.id} failed", e)
        }
    }
}
