package com.taskrx.mobile.ui.forms

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.ReminderKind
import com.taskrx.mobile.R
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.PrimaryButton
import com.taskrx.mobile.ui.add.copyResFor

/**
 * The manual new-reminder form for either Kind. Mirrors archive/expo-rn:apps/mobile `meds/new.tsx` and
 * `tasks/new.tsx`.
 *
 * All five Schedule variants are offered to both Kinds. `once` gives a medication a single
 * dose (a short course, a one-off injection), `none` puts it in the Backlog ("I have this,
 * I take it when I need it"), and `weekly` is what a task most often needs ("bins out on
 * Tuesday") and a weekly injection needs too.
 */
@Composable
fun NewReminderContent(
    state: NewReminderState,
    vm: NewReminderViewModel,
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
    onScanBarcode: (() -> Unit)? = null,
) {
    val isTask = state.kind == ReminderKind.Task
    val copy = copyResFor(state.kind)

    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
        TemplatePickerRow(
            templates = state.templates,
            onApply = vm::applyTemplate,
            onDelete = vm::deleteTemplate,
            modifier = Modifier.padding(bottom = 8.dp),
        )
        if (!isTask && onScanBarcode != null) {
            OutlinedButton(
                onClick = onScanBarcode,
                modifier = Modifier.fillMaxWidth().padding(bottom = 12.dp).testTag("scan_barcode_button"),
            ) {
                Text(stringResource(R.string.common_scan_barcode))
            }
        }
        if (state.profiles.size > 1) {
            FieldLabel(stringResource(R.string.common_profile), Modifier.padding(top = 0.dp))
            ChoiceRow(state.profiles.map { it.id to it.name }, state.profileId, vm::setProfileId, Modifier.padding(bottom = 12.dp))
        }
        ReminderFields(
            kind = state.kind,
            name = state.name,
            onName = vm::setName,
            detail = if (isTask) state.notes else state.dosage,
            onDetail = if (isTask) vm::setNotes else vm::setDosage,
            schedule = state.schedule,
            onSchedule = vm::setSchedule,
            now = now,
            useFixedTimezone = state.useFixedTimezone,
            fixedZoneId = state.fixedZoneId,
            onUseFixedTimezone = vm::setUseFixedTimezone,
            onFixedZoneId = vm::setFixedZoneId,
        )

        if (isTask) {
            HintText(stringResource(R.string.add_task_delivery_note), Modifier.padding(top = 20.dp))
        }

        state.error?.let { ErrorText(stringResource(R.string.common_save_failed_fmt, it), Modifier.padding(top = 16.dp)) }

        PrimaryButton(stringResource(copy.saveButtonRes), vm::save, Modifier.padding(top = 24.dp), enabled = state.canSave, busy = state.saving)
    }
}
