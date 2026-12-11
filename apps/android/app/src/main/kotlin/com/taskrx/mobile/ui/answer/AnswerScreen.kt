package com.taskrx.mobile.ui.answer

import com.taskrx.core.domain.InstanceStatus
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.schedule.scheduledDoseUnitsAt
import com.taskrx.core.snooze.canPickATimeToday
import com.taskrx.core.tasks.tomorrowAtSameTime
import com.taskrx.core.undo.undoWillBeMissed
import com.taskrx.mobile.R
import com.taskrx.mobile.format.formatSupplyCount
import com.taskrx.mobile.format.undoPastGrace
import com.taskrx.mobile.ui.forms.TimeDialog
import com.taskrx.mobile.ui.forms.instantHourMinute
import com.taskrx.mobile.ui.forms.pickedInstant
import com.taskrx.mobile.ui.forms.pickerDateMillis
import com.taskrx.mobile.format.formatDayTime
import com.taskrx.mobile.format.isOverdue
import com.taskrx.mobile.format.urgencyLabel
import com.taskrx.mobile.format.wordsFor
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.PillLabelImage
import com.taskrx.mobile.ui.components.PrimaryButton

/**
 * The answer surface, drawn from [state]. Mirrors the render half of
 * archive/expo-rn:apps/mobile/app/(app)/dose/log.tsx. [now] is read for the urgency line only.
 *
 * Kind-neutral in structure, Kind-specific only in words: a medication reads "Mark taken",
 * a task "Mark done" (see `wordsFor`), and the stored answer is Completed either way.
 */
@Composable
fun AnswerContent(
    state: AnswerState,
    now: Long,
    snoozeMinutes: Int,
    onComplete: (Double?) -> Unit,
    /** A missed dose asks when it was taken first; this is that answer. */
    onCompleteAt: (hour: Int, minute: Int, unitsConsumed: Double?) -> Unit,
    onSkip: () -> Unit,
    onSnooze: () -> Unit,
    onReschedule: (hour: Int, minute: Int) -> Unit,
    onUndo: () -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
    onRescheduleToInstant: (Long) -> Unit = {},
) {
    when (state) {
        AnswerState.Loading -> {
            val loadingCd = stringResource(R.string.common_loading)
            Column(modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                CircularProgressIndicator(Modifier.semantics { contentDescription = loadingCd })
            }
        }
        AnswerState.InvalidLink ->
            Problem(
                stringResource(R.string.answer_invalid_link_title),
                stringResource(R.string.answer_invalid_link_body),
                onDone,
                modifier,
            )
        is AnswerState.Failed -> Problem(stringResource(R.string.answer_load_failed_title), state.message, onDone, modifier)
        is AnswerState.Loaded ->
            Loaded(
                state,
                now,
                snoozeMinutes,
                onComplete,
                onCompleteAt,
                onSkip,
                onSnooze,
                onReschedule,
                onRescheduleToInstant,
                onUndo,
                onDone,
                modifier,
            )
    }
}

@Composable
private fun Problem(title: String, body: String, onDone: () -> Unit, modifier: Modifier) {
    Column(
        modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Text(body, Modifier.padding(top = 8.dp), color = TaskRxColors.Secondary, textAlign = TextAlign.Center)
        PrimaryButton(stringResource(R.string.answer_go_to_my_day), onDone, Modifier.padding(top = 16.dp))
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Loaded(
    state: AnswerState.Loaded,
    now: Long,
    snoozeMinutes: Int,
    onComplete: (Double?) -> Unit,
    onCompleteAt: (hour: Int, minute: Int, unitsConsumed: Double?) -> Unit,
    onSkip: () -> Unit,
    onSnooze: () -> Unit,
    onReschedule: (hour: Int, minute: Int) -> Unit,
    onRescheduleToInstant: (Long) -> Unit,
    onUndo: () -> Unit,
    onDone: () -> Unit,
    modifier: Modifier,
) {
    var picking by rememberSaveable { mutableStateOf(false) }
    var askingWhen by rememberSaveable { mutableStateOf(false) }
    var pickingDate by rememberSaveable { mutableStateOf(false) }
    var pickedDateMillis by rememberSaveable { mutableStateOf<Long?>(null) }
    val missed = state.instance.status == InstanceStatus.Missed
    val reminder = state.reminder
    val words = wordsFor(reminder.kind)
    val idle = state.action == Action.Idle
    val defaultUnits =
        if (reminder.kind == ReminderKind.Medication) {
            state.defaultDoseUnits ?: scheduledDoseUnitsAt(reminder, state.scheduledTime)
        } else {
            null
        }
    var unitsText by rememberSaveable(reminder.id, state.scheduledTime, defaultUnits) {
        mutableStateOf(defaultUnits?.let(::formatSupplyCount) ?: "")
    }
    val trimmedUnits = unitsText.trim()
    val parsedUnits =
        if (trimmedUnits.isEmpty()) {
            null
        } else {
            trimmedUnits.toDoubleOrNull()?.takeIf { it.isFinite() && it > 0.0 }
        }
    val unitsError = reminder.kind == ReminderKind.Medication && trimmedUnits.isNotEmpty() && parsedUnits == null

    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
        // The card is one thing to a screen reader: what it is, which, when, and how urgent.
        Column(
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(TaskRxColors.Panel)
                .padding(20.dp)
                .semantics(mergeDescendants = true) {},
        ) {
            Text(words.badge, color = TaskRxColors.Secondary, fontSize = 11.sp, fontWeight = FontWeight.Bold, letterSpacing = 1.sp)
            Text(reminder.name, Modifier.padding(top = 6.dp), fontSize = 22.sp, fontWeight = FontWeight.Bold)
            reminder.dosage?.let { Text(it, Modifier.padding(top = 4.dp), color = TaskRxColors.Secondary, fontSize = 16.sp) }
            Text(stringResource(R.string.answer_scheduled_label, formatDayTime(state.scheduledTime)), Modifier.padding(top = 12.dp), color = TaskRxColors.BodyText)
            if (state.instance.status == InstanceStatus.Snoozed) {
                state.instance.snoozedUntil?.let { until ->
                    Text(stringResource(R.string.answer_snoozed_until, formatDayTime(until)), Modifier.padding(top = 4.dp), color = TaskRxColors.Secondary)
                }
            }
            Text(
                urgencyLabel(state.scheduledTime, now, words),
                Modifier.padding(top = 8.dp),
                color = if (isOverdue(state.scheduledTime, now)) TaskRxColors.Error else TaskRxColors.Accent,
                fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp,
            )
        }

        if (reminder.kind == ReminderKind.Medication) {
            PillLabelImage(
                labelImage = state.labelImage,
                medicationName = reminder.name,
                modifier = Modifier.padding(top = 12.dp),
            )
        }

        if ((state.action == Action.Done || state.action == Action.Undoing) && state.recordedAt != null) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(top = 24.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(TaskRxColors.SuccessTint)
                    .padding(24.dp)
                    .semantics { liveRegion = LiveRegionMode.Polite },
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(stringResource(R.string.answer_recorded_title), color = TaskRxColors.SuccessText, fontSize = 18.sp, fontWeight = FontWeight.SemiBold)
                Text(formatDayTime(state.recordedAt), Modifier.padding(top = 4.dp), color = TaskRxColors.Secondary)
                if (reminder.kind == ReminderKind.Medication) {
                    state.instance.unitsConsumed?.takeIf { it.isFinite() && it > 0.0 }?.let { units ->
                        Text(
                            stringResource(
                                if (units == 1.0) R.string.answer_units_taken_single else R.string.answer_units_taken_plural,
                                formatSupplyCount(units),
                            ),
                            Modifier.padding(top = 4.dp),
                            color = TaskRxColors.Secondary,
                        )
                    }
                }
                // Once the answer is in, the moment can still be reopened: a mis-tap is not final.
                if (undoWillBeMissed(state.scheduledTime, now)) {
                    Text(undoPastGrace(reminder.kind), Modifier.padding(top = 12.dp), color = TaskRxColors.Secondary, textAlign = TextAlign.Center)
                }
                PrimaryButton(
                    stringResource(R.string.answer_undo),
                    onUndo,
                    Modifier.padding(top = 16.dp),
                    enabled = state.action == Action.Done,
                    busy = state.action == Action.Undoing,
                    color = TaskRxColors.SkipButton,
                )
                PrimaryButton(stringResource(R.string.answer_done), onDone, Modifier.padding(top = 12.dp), enabled = state.action == Action.Done)
            }
        } else {
            val askWhenCompleted = missed && reminder.kind == ReminderKind.Medication
            val canDefer = !missed || reminder.kind == ReminderKind.Task
            Column(Modifier.padding(top = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (reminder.kind == ReminderKind.Medication) {
                    val defaultPlaceholder = stringResource(R.string.common_default)
                    OutlinedTextField(
                        value = unitsText,
                        onValueChange = { unitsText = it },
                        label = { Text(stringResource(R.string.common_units_taken)) },
                        placeholder = { Text(defaultUnits?.let(::formatSupplyCount) ?: defaultPlaceholder) },
                        enabled = idle,
                        singleLine = true,
                        isError = unitsError,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (unitsError) {
                        ErrorText(stringResource(R.string.common_units_taken_error))
                    }
                }
                // The app only guesses a missed dose was taken now; the person knows when.
                PrimaryButton(
                    words.complete,
                    if (askWhenCompleted) ({ askingWhen = true }) else ({ onComplete(parsedUnits) }),
                    enabled = idle && !unitsError,
                    busy = state.action == Action.Completing,
                    color = TaskRxColors.CompleteButton,
                )
                PrimaryButton(stringResource(R.string.answer_skip), onSkip, enabled = idle, busy = state.action == Action.Skipping, color = TaskRxColors.SkipButton)
                // A missed medication is over; a missed task is still a commitment to snooze or reschedule.
                if (canDefer) {
                    PrimaryButton(
                        stringResource(R.string.answer_snooze_min, snoozeMinutes),
                        onSnooze,
                        enabled = idle,
                        busy = state.action == Action.Snoozing,
                        color = TaskRxColors.SnoozeButton,
                    )
                    // Later today only: a deferral past midnight belongs to the next day's timeline.
                    if (canPickATimeToday(now)) {
                        PrimaryButton(
                            stringResource(R.string.answer_pick_time),
                            { picking = true },
                            enabled = idle,
                            color = TaskRxColors.SnoozeButton,
                        )
                    }
                    if (reminder.kind == ReminderKind.Task) {
                        PrimaryButton(
                            stringResource(R.string.answer_pick_another_day),
                            { pickingDate = true },
                            enabled = idle,
                            color = TaskRxColors.SnoozeButton,
                        )
                    }
                }
            }
        }

        state.error?.let { Text(it, Modifier.fillMaxWidth().padding(top = 16.dp), color = TaskRxColors.Error, textAlign = TextAlign.Center) }
    }

    if (askingWhen) {
        // Opens on now, the likeliest answer; the title says what is being asked.
        val start = java.time.Instant.ofEpochMilli(now).atZone(java.time.ZoneId.systemDefault())
        TimeDialog(
            hour = start.hour,
            minute = start.minute,
            title = stringResource(R.string.answer_when_taken_title),
            onDismiss = { askingWhen = false },
            onConfirm = { hour, minute ->
                askingWhen = false
                onCompleteAt(hour, minute, parsedUnits)
            },
        )
    }

    if (picking) {
        // Opens on the time a plain snooze would land on, the likeliest thing someone wants to nudge.
        val start = java.time.Instant.ofEpochMilli(now + snoozeMinutes * 60_000L).atZone(java.time.ZoneId.systemDefault())
        TimeDialog(
            hour = start.hour,
            minute = start.minute,
            onDismiss = { picking = false },
            onConfirm = { hour, minute ->
                picking = false
                onReschedule(hour, minute)
            },
        )
    }

    if (pickingDate) {
        val defaultDay = pickerDateMillis(tomorrowAtSameTime(state.scheduledTime, now))
        val dateState = rememberDatePickerState(initialSelectedDateMillis = defaultDay)
        DatePickerDialog(
            onDismissRequest = { pickingDate = false },
            confirmButton = {
                TextButton(
                    enabled = dateState.selectedDateMillis != null,
                    onClick = {
                        pickedDateMillis = dateState.selectedDateMillis
                        pickingDate = false
                    },
                ) { Text(stringResource(R.string.common_next)) }
            },
            dismissButton = { TextButton(onClick = { pickingDate = false }) { Text(stringResource(R.string.common_cancel)) } },
        ) { DatePicker(dateState) }
    }

    pickedDateMillis?.let { chosenDay ->
        val (h, m) = instantHourMinute(state.scheduledTime)
        TimeDialog(
            hour = h,
            minute = m,
            title = stringResource(R.string.answer_pick_time),
            onDismiss = { pickedDateMillis = null },
            onConfirm = { pickedHour, pickedMinute ->
                pickedDateMillis = null
                onRescheduleToInstant(pickedInstant(chosenDay, pickedHour, pickedMinute))
            },
        )
    }
}
