package com.taskrx.mobile.ui.forms

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.schedule.isValidTimezone
import com.taskrx.mobile.ui.add.copyFor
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
    val copy = copyFor(kind)

    Column(modifier.fillMaxWidth()) {
        FieldLabel(if (isTask) "What do you need to do?" else "Name", Modifier.padding(top = 0.dp))
        OutlinedTextField(
            value = name,
            onValueChange = onName,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = true,
            placeholder = { Text(copy.namePlaceholder) },
        )

        FieldLabel(if (isTask) "Notes (optional)" else "Dosage (optional)")
        OutlinedTextField(
            value = detail,
            onValueChange = onDetail,
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = !isTask,
            maxLines = if (isTask) 6 else 1,
            placeholder = { Text(if (isTask) "e.g. ask about the repeat prescription" else "e.g. 500mg") },
        )

        FieldLabel("Schedule type")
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
        FieldLabel("Timezone")
        ChoiceRow(
            options = listOf(false to "Follow local clock", true to "Fixed timezone"),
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
                placeholder = { Text("e.g. America/New_York") },
            )
            val trimmed = fixedZoneId.trim()
            if (trimmed.isEmpty() || !isValidTimezone(trimmed)) {
                ErrorText("Enter a valid IANA timezone (e.g. America/New_York, Europe/London, UTC)")
            } else {
                HintText("Calendar times stay pinned to $trimmed even when you travel.")
            }
        } else {
            HintText("Calendar times follow whichever timezone your phone is currently in.")
        }
    }
}
