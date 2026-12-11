package com.taskrx.mobile.ui.dose

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.window.DialogProperties
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.taskrx.core.asneeded.asNeededStatus
import com.taskrx.core.domain.Reminder
import com.taskrx.mobile.R
import com.taskrx.mobile.format.asNeededLines
import com.taskrx.mobile.format.formatSupplyCount
import com.taskrx.mobile.format.formatTime
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.forms.TimeDialog
import java.time.Instant
import java.time.ZoneId

/**
 * Pick a medication, say when you took it (it opens on now), record it. Drawn from [state].
 * [now] is a parameter so the time it opens on is the app's clock, not the device's.
 */
@Composable
fun AddDoseContent(
    state: AddDoseState,
    onRefresh: () -> Unit,
    onRecord: (Reminder, Int, Int, Double?) -> Unit,
    now: () -> Long,
    modifier: Modifier = Modifier,
) {
    var picked by remember { mutableStateOf<Reminder?>(null) }
    ListScaffold(
        loading = state.loading,
        error = state.error,
        refreshing = state.refreshing,
        onRefresh = onRefresh,
        skeletonRows = 5,
        loadingDescription = stringResource(R.string.dose_loading_cd),
        modifier = modifier,
    ) {
        if (state.medications.isEmpty()) {
            item {
                EmptyState(
                    stringResource(R.string.dose_empty_title),
                    stringResource(R.string.dose_empty_body),
                    Modifier.fillParentMaxSize(),
                )
            }
        } else {
            items(state.medications, key = { it.id }) { medication ->
                // An as-needed medication says where its spacing stands: when the last dose was
                // taken and when the next is allowed. A scheduled one just says its dosage.
                val spacing = state.asNeeded.firstOrNull { it.reminder.id == medication.id }
                val at = now()
                val recordClickLabel = stringResource(R.string.dose_record_click_label)
                val stoppedBadge = stringResource(R.string.dose_stopped_badge)
                Column(Modifier.fillMaxWidth().clickable(role = Role.Button, onClickLabel = recordClickLabel) { picked = medication }) {
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 14.dp)) {
                        Text(medication.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
                        val detail = listOfNotNull(medication.dosage, if (medication.active) null else stoppedBadge).joinToString(" · ")
                        if (detail.isNotEmpty()) Text(detail, color = TaskRxColors.Secondary)
                        if (spacing != null) {
                            val lines = asNeededLines(spacing.schedule, asNeededStatus(spacing.schedule, spacing.takings, at), at)
                            Text(lines.headline, Modifier.padding(top = 4.dp), fontWeight = FontWeight.SemiBold)
                            if (lines.detail.isNotEmpty()) Text(lines.detail, color = TaskRxColors.Secondary, fontSize = 14.sp)
                        }
                    }
                    HorizontalDivider(color = TaskRxColors.Divider)
                }
            }
        }
    }
    picked?.let { medication ->
        RecordDialog(
            medication,
            now(),
            onDismiss = { picked = null },
            onRecord = { h, m, units ->
                picked = null
                onRecord(medication, h, m, units)
            },
        )
    }
}

/** Says when a dose was taken (it opens on [now]) and records it. Also the Supplies screen's. */
@Composable
internal fun RecordDialog(
    medication: Reminder,
    now: Long,
    onDismiss: () -> Unit,
    onRecord: (Int, Int, Double?) -> Unit,
) {
    val start = Instant.ofEpochMilli(now).atZone(ZoneId.systemDefault())
    var hour by remember { mutableStateOf(start.hour) }
    var minute by remember { mutableStateOf(start.minute) }
    var changing by remember { mutableStateOf(false) }
    val defaultUnits = medication.pillsPerDose?.takeIf { it.isFinite() && it > 0.0 }
    var unitsText by remember(medication.id) { mutableStateOf(defaultUnits?.let(::formatSupplyCount) ?: "") }
    if (changing) {
        TimeDialog(hour, minute, onDismiss = { changing = false }, onConfirm = { h, m -> hour = h; minute = m; changing = false })
        return
    }
    val trimmedUnits = unitsText.trim()
    val parsedUnits =
        if (trimmedUnits.isEmpty()) {
            null
        } else {
            trimmedUnits.toDoubleOrNull()?.takeIf { it.isFinite() && it > 0.0 }
        }
    val unitsError = trimmedUnits.isNotEmpty() && parsedUnits == null
    val defaultPlaceholder = stringResource(R.string.common_default)
    val taken = formatTime(start.toLocalDate().atTime(hour, minute).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli())
    AlertDialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
        modifier = Modifier.padding(horizontal = 24.dp).widthIn(min = 280.dp, max = 420.dp),
        title = { Text(stringResource(R.string.dose_record_dialog_title, medication.name)) },
        text = {
            Column(Modifier.fillMaxWidth()) {
                Text(stringResource(R.string.dose_taken_today_at, taken))
                OutlinedTextField(
                    value = unitsText,
                    onValueChange = { unitsText = it },
                    label = { Text(stringResource(R.string.common_units_taken)) },
                    placeholder = { Text(defaultUnits?.let(::formatSupplyCount) ?: defaultPlaceholder) },
                    singleLine = true,
                    isError = unitsError,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
                )
                if (unitsError) {
                    ErrorText(stringResource(R.string.common_units_taken_error))
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onRecord(hour, minute, parsedUnits) },
                enabled = !unitsError,
            ) { Text(stringResource(R.string.dose_record_confirm)) }
        },
        dismissButton = {
            Column {
                TextButton(onClick = { changing = true }) { Text(stringResource(R.string.dose_change_time)) }
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) }
            }
        },
    )
}
