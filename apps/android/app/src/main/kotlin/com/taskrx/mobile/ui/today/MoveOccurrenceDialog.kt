package com.taskrx.mobile.ui.today

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.snooze.DEFAULT_SNOOZE_MINUTES
import com.taskrx.core.snooze.snoozeUntil
import com.taskrx.core.tasks.TaskRescheduleOutcome
import com.taskrx.core.tasks.TaskRescheduleRefusal
import com.taskrx.core.tasks.planTaskReschedule
import com.taskrx.core.tasks.plusDaysAtSameTime
import com.taskrx.core.tasks.tomorrowAtSameTime
import com.taskrx.mobile.R
import com.taskrx.mobile.format.formatDay
import com.taskrx.mobile.format.formatFullDayTime
import com.taskrx.mobile.format.formatTime
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.forms.TimeDialog
import com.taskrx.mobile.ui.forms.instantHourMinute
import com.taskrx.mobile.ui.forms.pickedInstant
import com.taskrx.mobile.ui.forms.pickerDateMillis
import java.time.ZoneOffset

private enum class Picking { None, Day }

/** What a reschedule dialog needs to say: the moment it starts from, and the Reminder's facts around it. */
data class MoveDraft(
    val row: com.taskrx.core.timeline.TimelineRow,
    val reminder: com.taskrx.core.domain.Reminder,
    val instances: List<com.taskrx.core.domain.ReminderInstance>,
)

/**
 * Reschedule one Occurrence of a task to another day and time, leaving the recurring Schedule alone.
 *
 * Uses `planTaskReschedule` in `:core` so open future occurrences move cleanly via an override (or
 * updating `OnceTimes`), while overdue, opened, and already-snoozed occurrences defer cleanly via
 * a `Snoozed` Instance. Quick-pick buttons offer common offsets alongside the day/time pickers.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun MoveOccurrenceDialog(
    draft: MoveDraft,
    now: Long,
    onConfirm: (Long) -> Unit,
    onDismiss: () -> Unit,
    snoozeMinutes: Int = DEFAULT_SNOOZE_MINUTES,
) {
    val source = draft.row.scheduledTime
    val currentMoment =
        draft.instances.firstOrNull { it.status == InstanceStatus.Snoozed }?.snoozedUntil
            ?: draft.row.snoozedUntil?.takeIf { draft.row.status == InstanceStatus.Snoozed }
            ?: source
    // Overdue tasks default to tomorrow at the same clock time so the dialog opens actionable.
    val initialTarget =
        if (currentMoment <= now) tomorrowAtSameTime(currentMoment, now) else currentMoment
    val (hour, minute) = instantHourMinute(initialTarget)
    // The picker works in UTC-midnight days, as it does everywhere in this app.
    var day by rememberSaveable(draft.row.reminderId, source) { mutableStateOf(pickerDateMillis(initialTarget)) }
    var time by rememberSaveable(draft.row.reminderId, source) { mutableStateOf(hour to minute) }
    var picking by rememberSaveable { mutableStateOf(Picking.None) }
    var pickingTime by rememberSaveable { mutableStateOf(false) }

    val target = pickedInstant(day, time.first, time.second)
    val outcome = planTaskReschedule(draft.reminder, source, target, now, draft.instances)
    val refusal = (outcome as? TaskRescheduleOutcome.Refused)?.reason

    val presetInMinutes = stringResource(R.string.today_preset_in_minutes, snoozeMinutes)
    val presetInOneHour = stringResource(R.string.today_preset_in_one_hour)
    val presetTomorrow = stringResource(R.string.today_preset_tomorrow)
    val presetPlusOneDay = stringResource(R.string.today_preset_plus_one_day)
    val presets =
        buildList {
            add(presetInMinutes to snoozeUntil(now, snoozeMinutes))
            if (snoozeMinutes != 60) {
                add(presetInOneHour to snoozeUntil(now, 60))
            }
            val tomorrow = tomorrowAtSameTime(currentMoment, now)
            if (planTaskReschedule(draft.reminder, source, tomorrow, now, draft.instances) is TaskRescheduleOutcome.Allowed) {
                add(presetTomorrow to tomorrow)
            } else {
                add(presetPlusOneDay to plusDaysAtSameTime(currentMoment, 1))
            }
        }.filter { (_, instant) ->
            planTaskReschedule(draft.reminder, source, instant, now, draft.instances) is TaskRescheduleOutcome.Allowed
        }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.today_reschedule_dialog_title, draft.row.name)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(stringResource(R.string.today_reschedule_dialog_body))
                HintText(stringResource(R.string.today_reschedule_now, formatFullDayTime(currentMoment)), Modifier.padding(top = 8.dp))
                if (presets.isNotEmpty()) {
                    FlowRow(
                        Modifier.fillMaxWidth().padding(top = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        for ((label, instant) in presets) {
                            OutlinedButton(onClick = { onConfirm(instant) }) {
                                Text(label)
                            }
                        }
                    }
                }
                FieldLabel(stringResource(R.string.today_reschedule_pick_day_time), Modifier.padding(top = 8.dp))
                DayButton(stringResource(R.string.today_reschedule_to_day_label), formatDay(day, ZoneOffset.UTC)) { picking = Picking.Day }
                DayButton(stringResource(R.string.today_reschedule_to_time_label), formatTime(target)) { pickingTime = true }
                HintText(stringResource(R.string.today_reschedule_to_preview, formatFullDayTime(target)))
                refusal?.let { ErrorText(stringResource(reasonResFor(it)), Modifier.padding(top = 8.dp)) }
            }
        },
        confirmButton = {
            TextButton(enabled = refusal == null, onClick = { onConfirm(target) }) { Text(stringResource(R.string.today_reschedule_confirm)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
    )

    if (picking == Picking.Day) {
        val state = rememberDatePickerState(initialSelectedDateMillis = day)
        DatePickerDialog(
            onDismissRequest = { picking = Picking.None },
            confirmButton = {
                TextButton(
                    enabled = state.selectedDateMillis != null,
                    onClick = {
                        state.selectedDateMillis?.let { day = it }
                        picking = Picking.None
                    },
                ) { Text(stringResource(R.string.common_ok)) }
            },
            dismissButton = { TextButton(onClick = { picking = Picking.None }) { Text(stringResource(R.string.common_cancel)) } },
        ) { DatePicker(state) }
    }

    if (pickingTime) {
        TimeDialog(
            hour = time.first,
            minute = time.second,
            onDismiss = { pickingTime = false },
            onConfirm = { h, m ->
                time = h to m
                pickingTime = false
            },
            title = stringResource(R.string.today_reschedule_time_dialog_title),
        )
    }
}

/** The sentence the person can act on. Each is a different thing to do about it. */
@StringRes
private fun reasonResFor(refusal: TaskRescheduleRefusal): Int =
    when (refusal) {
        TaskRescheduleRefusal.NotATask -> R.string.today_reschedule_refusal_not_a_task
        TaskRescheduleRefusal.AlreadyAnswered -> R.string.today_reschedule_refusal_already_answered
        TaskRescheduleRefusal.Unchanged -> R.string.today_reschedule_refusal_unchanged
        TaskRescheduleRefusal.InThePast -> R.string.today_reschedule_refusal_in_the_past
        TaskRescheduleRefusal.NotAfter -> R.string.today_reschedule_refusal_not_after
        TaskRescheduleRefusal.InAPause -> R.string.today_reschedule_refusal_in_a_pause
    }

@Composable
private fun DayButton(label: String, shown: String, onClick: () -> Unit) {
    val cd = stringResource(R.string.today_day_button_cd, label, shown)
    OutlinedButton(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = cd },
    ) { Text(shown) }
}
