package com.taskrx.mobile.ui.reminders

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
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
import com.taskrx.core.domain.Reminder
import com.taskrx.mobile.R
import com.taskrx.mobile.format.formatDay
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import java.time.ZoneOffset

private enum class Picking { None, Start, Resume }

/**
 * Pause [reminder]: from now or from a later day, until a day the person names or until they
 * resume. Both days are optional, so "stop today, I'll tell you when" is two taps.
 *
 * The dates are kept as the date picker gave them (UTC midnight of the tapped day) and only
 * turned into instants by [resolvePause], which also says when the two contradict.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PauseDialog(reminder: Reminder, now: Long, onConfirm: (PauseChoice) -> Unit, onDismiss: () -> Unit) {
    var start by rememberSaveable { mutableStateOf<Long?>(null) }
    var resume by rememberSaveable { mutableStateOf<Long?>(null) }
    var picking by rememberSaveable { mutableStateOf(Picking.None) }
    val choice = resolvePause(start, resume, now)

    val pauseFromLabel = stringResource(R.string.reminders_pause_from_label)
    val startAgainLabel = stringResource(R.string.reminders_pause_start_again_label)
    val pauseNowLabel = stringResource(R.string.reminders_pause_now)
    val whenResumedLabel = stringResource(R.string.reminders_pause_when_resumed)

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.reminders_pause_dialog_title, reminder.name)) },
        text = {
            Column {
                Text(stringResource(R.string.reminders_pause_dialog_body))
                FieldLabel(pauseFromLabel, Modifier.padding(top = 16.dp))
                DayButton(pauseFromLabel, start?.let(::dayText) ?: pauseNowLabel) { picking = Picking.Start }
                FieldLabel(startAgainLabel, Modifier.padding(top = 12.dp))
                DayButton(startAgainLabel, resume?.let(::dayText) ?: whenResumedLabel) { picking = Picking.Resume }
                if (choice == null) {
                    ErrorText(stringResource(R.string.reminders_pause_date_error))
                } else {
                    HintText(stringResource(R.string.reminders_pause_hint))
                }
            }
        },
        confirmButton = {
            TextButton(enabled = choice != null, onClick = { choice?.let(onConfirm) }) { Text(stringResource(R.string.reminders_pause_confirm)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
    )

    if (picking != Picking.None) {
        val current = if (picking == Picking.Start) start else resume
        val state = rememberDatePickerState(initialSelectedDateMillis = current)
        DatePickerDialog(
            onDismissRequest = { picking = Picking.None },
            confirmButton = {
                TextButton(
                    enabled = state.selectedDateMillis != null,
                    onClick = {
                        if (picking == Picking.Start) start = state.selectedDateMillis else resume = state.selectedDateMillis
                        picking = Picking.None
                    },
                ) { Text(stringResource(R.string.common_ok)) }
            },
            dismissButton = {
                TextButton(onClick = {
                    // Clearing is how "now" and "when I resume it" are chosen again.
                    if (picking == Picking.Start) start = null else resume = null
                    picking = Picking.None
                }) { Text(stringResource(if (picking == Picking.Start) R.string.reminders_pause_use_now else R.string.reminders_pause_no_date)) }
            },
        ) { DatePicker(state) }
    }
}

@Composable
private fun DayButton(label: String, shown: String, onClick: () -> Unit) {
    val cd = stringResource(R.string.reminders_pause_day_button_cd, label, shown)
    OutlinedButton(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = cd },
    ) { Text(shown) }
}

/** The picker's UTC-midnight answer, named by the calendar day it stands for. */
private fun dayText(dateMillis: Long): String = formatDay(dateMillis, ZoneOffset.UTC)
