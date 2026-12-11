package com.taskrx.mobile.ui.forms

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.schedule.isValidTimezone
import com.taskrx.mobile.R
import com.taskrx.mobile.ui.add.copyResFor
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText

/**
 * The fields a Reminder is typed in, shared by the new and edit forms so the two cannot
 * drift: the name, the one optional detail that depends on the Kind (a medication's dosage,
 * a task's notes), the Schedule, and the Timezone policy (ADR 0024).
 */
@Composable
fun ReminderFields(
    kind: ReminderKind,
    name: String,
    onName: (String) -> Unit,
    detail: String,
    onDetail: (String) -> Unit,
    schedule: ScheduleTimes,
    onSchedule: (ScheduleTimes) -> Unit,
    now: () -> Long,
    modifier: Modifier = Modifier,
    useFixedTimezone: Boolean = false,
    fixedZoneId: String = "",
    onUseFixedTimezone: ((Boolean) -> Unit)? = null,
    onFixedZoneId: ((String) -> Unit)? = null,
) {
    val isTask = kind == ReminderKind.Task
    val copy = copyResFor(kind)

    Column(modifier.fillMaxWidth()) {
        FieldLabel(stringResource(if (isTask) R.string.form_task_name_label else R.string.form_med_name_label), Modifier.padding(top = 0.dp))
        OutlinedTextField(
            value = name,
            onValueChange = onName,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = true,
            placeholder = { Text(stringResource(copy.namePlaceholderRes)) },
        )

        FieldLabel(stringResource(if (isTask) R.string.form_task_notes_label else R.string.form_med_dosage_label))
        OutlinedTextField(
            value = detail,
            onValueChange = onDetail,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = !isTask,
            maxLines = if (isTask) 6 else 1,
            placeholder = { Text(stringResource(if (isTask) R.string.form_task_notes_placeholder else R.string.form_med_dosage_placeholder)) },
        )

        FieldLabel(stringResource(R.string.form_schedule_type_label))
        ScheduleTypeChooser(scheduleTypeOf(schedule), onSchedule, now, offerAsNeeded = !isTask)
        SchedulePicker(schedule, onSchedule, now = now, offerDoseUnits = !isTask)

        if (onUseFixedTimezone != null && onFixedZoneId != null) {
            TimezonePolicyPicker(
                useFixedTimezone = useFixedTimezone,
                fixedZoneId = fixedZoneId,
                onUseFixedTimezone = onUseFixedTimezone,
                onFixedZoneId = onFixedZoneId,
            )
        }
    }
}

@Composable
fun TimezonePolicyPicker(
    useFixedTimezone: Boolean,
    fixedZoneId: String,
    onUseFixedTimezone: (Boolean) -> Unit,
    onFixedZoneId: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxWidth()) {
        FieldLabel(stringResource(R.string.form_timezone_label))
        ChoiceRow(
            options =
                listOf(
                    false to stringResource(R.string.form_timezone_follow_local),
                    true to stringResource(R.string.form_timezone_fixed),
                ),
            value = useFixedTimezone,
            onChange = onUseFixedTimezone,
            modifier = Modifier.testTag("timezone_policy_choices"),
        )
        if (useFixedTimezone) {
            OutlinedTextField(
                value = fixedZoneId,
                onValueChange = onFixedZoneId,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp).testTag("fixed_timezone_input"),
                singleLine = true,
                placeholder = { Text(stringResource(R.string.form_timezone_placeholder)) },
            )
            val trimmed = fixedZoneId.trim()
            if (trimmed.isEmpty() || !isValidTimezone(trimmed)) {
                ErrorText(stringResource(R.string.form_timezone_invalid))
            } else {
                HintText(stringResource(R.string.form_timezone_fixed_hint, trimmed))
            }
        } else {
            HintText(stringResource(R.string.form_timezone_local_hint))
        }
    }
}
