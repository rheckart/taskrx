package com.taskrx.mobile.ui.supplies

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.FilterChip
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.Reminder
import com.taskrx.core.refill.DEFAULT_REFILL_REMINDER_DAYS
import com.taskrx.core.refill.RefillProjection
import com.taskrx.core.refill.SupplyNeed
import com.taskrx.core.refill.projectRefill
import com.taskrx.core.refill.supplyAfterRefill
import com.taskrx.mobile.R
import com.taskrx.mobile.format.RefillUrgency
import com.taskrx.mobile.format.formatSupplyCount
import com.taskrx.mobile.format.refillDetail
import com.taskrx.mobile.format.refillHeadline
import com.taskrx.mobile.format.refillUrgency
import com.taskrx.mobile.refill.RefillRow
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.components.NumberField
import com.taskrx.mobile.ui.dose.RecordDialog
import java.time.ZoneId

private val REFILL_PRESETS = listOf(30, 60, 90)
private val PACKING_PRESETS = listOf(7, 14, 30)

data class SuppliesActions(
    val onRefresh: () -> Unit,
    val onSort: (SupplySort) -> Unit,
    val onEdit: (String, SupplyEditMode) -> Unit,
    val onEditMode: (SupplyEditMode) -> Unit,
    val onCancelEdit: () -> Unit,
    val onCollectRefill: (String, Double) -> Unit,
    val onSave: (String, SupplyDraft) -> Unit,
    val onOpenBacklog: () -> Unit,
    val onRecordDose: (Reminder, Int, Int, Double?) -> Unit,
    /** Open the edit form: name, dosage and schedule, including taking it as needed. */
    val onEditMedication: (Reminder) -> Unit = {},
    val onTogglePacking: () -> Unit = {},
    val onPackingDays: (String) -> Unit = {},
)

/**
 * The Supplies screen, drawn from [state]. Mirrors the render half of
 * archive/expo-rn:apps/mobile/app/(app)/refill.tsx. A medication whose supply nobody recorded shows no
 * number: not a zero, not "0 days", which are the shape of an empty bottle. It gets a
 * sentence saying what is missing and the same box to put it right.
 */
@Composable
fun SuppliesContent(state: SuppliesState, actions: SuppliesActions, now: () -> Long, modifier: Modifier = Modifier) {
    var recordingMedication by remember { mutableStateOf<Reminder?>(null) }
    ListScaffold(
        loading = state.loading,
        error = state.error,
        refreshing = state.refreshing,
        onRefresh = actions.onRefresh,
        skeletonRows = 5,
        loadingDescription = stringResource(R.string.supplies_loading),
        modifier = modifier,
    ) {
        if (state.raised.isNotEmpty() || state.retired.isNotEmpty()) {
            item(key = "changes") { BacklogChanges(state.raised, state.retired, actions.onOpenBacklog) }
        }
        if (state.rows.isEmpty()) {
            item {
                // Said here rather than left to be inferred: a person looking for a task
                // they added would otherwise read this screen as broken.
                EmptyState(
                    stringResource(R.string.supplies_empty_title),
                    stringResource(R.string.supplies_empty_body),
                    Modifier.fillParentMaxSize(),
                )
            }
        } else {
            item(key = "sort") { SortChips(state.sort, actions.onSort, state.packingOpen, actions.onTogglePacking) }
            if (state.packingOpen) {
                item(key = "packing") { SupplyPackingPanel(state, actions.onPackingDays) }
            }
            items(state.sortedRows, key = { it.medication.id }) { row ->
                MedicationRow(
                    row,
                    editing = state.editingId == row.medication.id,
                    editMode = state.editMode,
                    actions = actions,
                    now = now,
                    onRecordDoseClick = { recordingMedication = row.medication },
                )
            }
        }
    }
    recordingMedication?.let { medication ->
        RecordDialog(
            medication,
            now(),
            onDismiss = { recordingMedication = null },
            onRecord = { h, m, units ->
                recordingMedication = null
                actions.onRecordDose(medication, h, m, units)
            },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SortChips(
    selected: SupplySort,
    onSort: (SupplySort) -> Unit,
    packingOpen: Boolean,
    onTogglePacking: () -> Unit,
) {
    FlowRow(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        Text(stringResource(R.string.supplies_sort_by), color = TaskRxColors.Secondary, style = MaterialTheme.typography.labelLarge)
        for (sort in SupplySort.entries) {
            FilterChip(selected = sort == selected, onClick = { onSort(sort) }, label = { Text(stringResource(sort.labelRes)) })
        }
        FilterChip(
            selected = packingOpen,
            onClick = onTogglePacking,
            label = { Text(stringResource(R.string.supplies_pack_for_trip)) },
        )
    }
    HorizontalDivider(color = TaskRxColors.Divider, modifier = Modifier.padding(top = 4.dp))
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SupplyPackingPanel(
    state: SuppliesState,
    onPackingDays: (String) -> Unit,
) {
    Column(Modifier.fillMaxWidth().background(TaskRxColors.PanelBlue).padding(16.dp)) {
        Text(stringResource(R.string.supplies_packing_title), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        HintText(stringResource(R.string.supplies_packing_hint))
        FlowRow(
            Modifier.fillMaxWidth().padding(top = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            for (preset in PACKING_PRESETS) {
                FilterChip(
                    selected = state.packingDays == preset,
                    onClick = { onPackingDays(preset.toString()) },
                    label = { Text(stringResource(R.string.supplies_packing_preset_days, preset)) },
                )
            }
        }
        OutlinedTextField(
            value = state.packingDaysText,
            onValueChange = onPackingDays,
            label = { Text(stringResource(R.string.supplies_packing_custom_days)) },
            singleLine = true,
            isError = state.packingDays == null,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
        )
        val days = state.packingDays
        if (days == null) {
            ErrorText(stringResource(R.string.supplies_packing_invalid_days))
        } else if (state.packingNeeds.isEmpty()) {
            HintText(
                stringResource(
                    if (days == 1) R.string.supplies_packing_empty_one else R.string.supplies_packing_empty_other,
                    days,
                ),
            )
        } else {
            Column(Modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                for (need in state.packingNeeds) {
                    SupplyNeedRow(need)
                }
            }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}

@Composable
private fun SupplyNeedRow(need: SupplyNeed) {
    val unitsWord = stringResource(if (need.unitsNeeded == 1.0) R.string.supplies_unit_one else R.string.supplies_unit_other)
    val occWord = stringResource(if (need.occurrenceCount == 1L) R.string.supplies_occurrence_one else R.string.supplies_occurrence_other)
    val title = listOfNotNull(need.name, need.dosage).joinToString(" · ")
    val remaining = need.pillsRemaining
    val shortfall = need.shortfallUnits
    val statusText: String
    val statusColor: Color
    when {
        remaining == null || shortfall == null -> {
            statusText = stringResource(R.string.supplies_need_not_tracked)
            statusColor = TaskRxColors.Muted
        }
        shortfall == 0.0 -> {
            statusText = stringResource(R.string.supplies_need_enough, formatSupplyCount(remaining.coerceAtLeast(0.0)))
            statusColor = TaskRxColors.Completed
        }
        else -> {
            statusText =
                stringResource(
                    R.string.supplies_need_short,
                    formatSupplyCount(remaining.coerceAtLeast(0.0)),
                    formatSupplyCount(shortfall),
                )
            statusColor = TaskRxColors.Error
        }
    }
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surface)
            .padding(12.dp)
            .semantics(mergeDescendants = true) {},
    ) {
        Text(title, fontWeight = FontWeight.SemiBold)
        Text(
            stringResource(
                R.string.supplies_need_summary,
                need.occurrenceCount,
                occWord,
                formatSupplyCount(need.unitsNeeded),
                unitsWord,
            ),
            Modifier.padding(top = 2.dp),
            style = MaterialTheme.typography.bodySmall,
            color = TaskRxColors.BodyText,
        )
        Text(
            statusText,
            Modifier.padding(top = 2.dp),
            style = MaterialTheme.typography.bodySmall,
            fontWeight = FontWeight.SemiBold,
            color = statusColor,
        )
    }
}

/** Both directions, not just the raise: a task disappearing on its own is the one a person would assume they had done. */
@Composable
private fun BacklogChanges(raised: List<String>, retired: List<String>, onOpenBacklog: () -> Unit) {
    Column(Modifier.fillMaxWidth().background(TaskRxColors.NextTint).padding(16.dp)) {
        when (raised.size) {
            0 -> Unit
            1 -> Text(stringResource(R.string.supplies_backlog_added_one, raised[0]), fontWeight = FontWeight.SemiBold)
            else -> Text(stringResource(R.string.supplies_backlog_added_other, raised.size), fontWeight = FontWeight.SemiBold)
        }
        when (retired.size) {
            0 -> Unit
            1 -> Text(stringResource(R.string.supplies_backlog_cleared_one, retired[0]), fontWeight = FontWeight.SemiBold)
            else -> Text(stringResource(R.string.supplies_backlog_cleared_other, retired.size), fontWeight = FontWeight.SemiBold)
        }
        TextButton(onClick = onOpenBacklog) { Text(stringResource(R.string.supplies_open_backlog)) }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MedicationRow(
    row: RefillRow,
    editing: Boolean,
    editMode: SupplyEditMode,
    actions: SuppliesActions,
    now: () -> Long,
    onRecordDoseClick: () -> Unit,
) {
    val medication = row.medication
    val headline = refillHeadline(medication, row.projection)
    val detail = refillDetail(medication, row.projection)
    val rowCd = stringResource(R.string.supplies_row_cd, medication.name, headline, detail)
    val editCd = stringResource(R.string.supplies_cd_edit, medication.name)

    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp)) {
        // One sentence for a screen reader: name, headline and working, not three fragments.
        Column(Modifier.semantics(mergeDescendants = true) { contentDescription = rowCd }) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(medication.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
                RefillBadge(refillUrgency(row.projection))
            }
            medication.dosage?.let { Text(it, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary) }
            Text(
                headline,
                Modifier.padding(top = 6.dp),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = if (row.projection is RefillProjection.RefillOutlook) Color.Unspecified else TaskRxColors.Muted,
            )
            Text(detail, Modifier.padding(top = 2.dp), color = TaskRxColors.BodyText, style = MaterialTheme.typography.bodySmall)
        }
        if (editing) {
            SupplyEditorPanel(row, editMode, actions, now)
        } else {
            FlowRow(Modifier.padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(onClick = onRecordDoseClick) { Text(stringResource(R.string.supplies_action_record_dose)) }
                val doseSize = medication.pillsPerDose
                val hasDoseSize = doseSize != null && doseSize > 0.0
                if (hasDoseSize) {
                    // Named for the act rather than the fields: someone opens this because they have just come back from the pharmacy.
                    TextButton(onClick = { actions.onEdit(medication.id, SupplyEditMode.Refill) }) {
                        Text(stringResource(R.string.supplies_action_collect_refill))
                    }
                } else {
                    TextButton(onClick = { actions.onEdit(medication.id, SupplyEditMode.Details) }) {
                        Text(stringResource(R.string.supplies_action_setup_supply))
                    }
                }
                TextButton(
                    onClick = { actions.onEditMedication(medication) },
                    modifier = Modifier.semantics { contentDescription = editCd },
                ) { Text(stringResource(R.string.supplies_action_edit)) }
            }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}

/** Said only when there is something to say: a standing "you're fine" on every row hides the two that are not. */
@Composable
private fun RefillBadge(urgency: RefillUrgency) {
    if (urgency == RefillUrgency.None) return
    val out = urgency == RefillUrgency.Out
    Text(
        stringResource(if (out) R.string.supplies_badge_out_of_stock else R.string.supplies_badge_reorder_now),
        Modifier
            .clip(RoundedCornerShape(10.dp))
            .background(if (out) TaskRxColors.ErrorTint else TaskRxColors.WarnTint)
            .padding(horizontal = 8.dp, vertical = 2.dp),
        color = if (out) TaskRxColors.Error else TaskRxColors.Skipped,
        style = MaterialTheme.typography.labelSmall,
        fontWeight = FontWeight.Bold,
    )
}

@Composable
private fun SupplyEditorPanel(
    row: RefillRow,
    editMode: SupplyEditMode,
    actions: SuppliesActions,
    now: () -> Long,
) {
    Column(Modifier.padding(top = 8.dp)) {
        ChoiceRow(
            SupplyEditMode.entries.map { it to stringResource(it.labelRes) },
            editMode,
            actions.onEditMode,
        )
        when (editMode) {
            SupplyEditMode.Refill -> RefillEditor(row, actions, now)
            SupplyEditMode.Details -> SupplyDetailsEditor(row, actions)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RefillEditor(
    row: RefillRow,
    actions: SuppliesActions,
    now: () -> Long,
) {
    val medication = row.medication
    val currentSupply = medication.pillsRemaining
    var amountText by remember(medication.id) { mutableStateOf("") }
    val parsed = amountText.trim().toDoubleOrNull()?.takeIf { it.isFinite() }
    val newTotal = parsed?.let { supplyAfterRefill(medication.kind, currentSupply, it) }
    val at = remember(medication.id) { now() }

    Column(Modifier.padding(top = 12.dp)) {
        Text(
            if (currentSupply != null) {
                stringResource(R.string.supplies_refill_currently_on_hand, formatSupplyCount(currentSupply.coerceAtLeast(0.0)))
            } else {
                stringResource(R.string.supplies_refill_no_current_supply)
            },
            style = MaterialTheme.typography.bodySmall,
            color = TaskRxColors.Secondary,
        )
        FieldLabel(stringResource(R.string.supplies_refill_amount_received), Modifier.padding(top = 8.dp))
        OutlinedTextField(
            value = amountText,
            onValueChange = { amountText = it },
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = true,
            placeholder = { Text(stringResource(R.string.supplies_refill_amount_placeholder)) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { if (parsed != null && newTotal != null) actions.onCollectRefill(medication.id, parsed) }),
        )
        FlowRow(
            Modifier.fillMaxWidth().padding(top = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            for (preset in REFILL_PRESETS) {
                FilterChip(
                    selected = parsed == preset.toDouble(),
                    onClick = { amountText = preset.toString() },
                    label = { Text(stringResource(R.string.supplies_refill_preset_plus, preset)) },
                )
            }
        }
        if (amountText.isBlank()) {
            HintText(stringResource(R.string.supplies_refill_amount_hint))
        } else if (parsed == null || newTotal == null) {
            ErrorText(stringResource(R.string.supplies_refill_amount_error))
        } else {
            val previewMedication = medication.copy(pillsRemaining = newTotal)
            val previewProjection = remember(previewMedication, at) { projectRefill(previewMedication, at, ZoneId.systemDefault()) }
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(top = 8.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .background(TaskRxColors.NextTint)
                    .padding(12.dp)
                    .semantics(mergeDescendants = true) {},
            ) {
                Text(
                    if (currentSupply != null) {
                        stringResource(
                            R.string.supplies_refill_preview_sum,
                            formatSupplyCount(currentSupply.coerceAtLeast(0.0)),
                            formatSupplyCount(parsed),
                            formatSupplyCount(newTotal),
                        )
                    } else {
                        stringResource(R.string.supplies_refill_preview_total, formatSupplyCount(newTotal))
                    },
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    if (previewProjection is RefillProjection.RefillOutlook) {
                        stringResource(
                            R.string.supplies_refill_preview_outlook,
                            refillHeadline(previewMedication, previewProjection),
                            refillDetail(previewMedication, previewProjection),
                        )
                    } else {
                        stringResource(R.string.supplies_refill_preview_no_dose)
                    },
                    Modifier.padding(top = 2.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = TaskRxColors.BodyText,
                )
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = actions.onCancelEdit) { Text(stringResource(R.string.supplies_action_cancel)) }
            TextButton(
                onClick = { parsed?.let { actions.onCollectRefill(medication.id, it) } },
                enabled = newTotal != null,
            ) { Text(stringResource(R.string.supplies_action_add_refill), fontWeight = FontWeight.Bold) }
        }
    }
}

@Composable
private fun SupplyDetailsEditor(row: RefillRow, actions: SuppliesActions) {
    val medication = row.medication
    var draft by remember(medication.id) {
        mutableStateOf(SupplyDraft(medication.pillsRemaining, medication.pillsPerDose, medication.refillReminderDays))
    }
    Column(Modifier.padding(top = 8.dp)) {
        NumberField(stringResource(R.string.supplies_field_pills_remaining), medication.pillsRemaining, { draft = draft.copy(pillsRemaining = it) })
        NumberField(stringResource(R.string.supplies_field_pills_per_dose), medication.pillsPerDose, { draft = draft.copy(pillsPerDose = it) })
        NumberField(
            stringResource(R.string.supplies_field_refill_reminder_days),
            medication.refillReminderDays,
            // A whole number of days: the box reads a decimal, the column holds an integer.
            { draft = draft.copy(refillReminderDays = it?.toInt()?.coerceAtLeast(0)) },
        )
        // The default said out loud: a warning window has to be some number for a reminder
        // to ever be raised, so a blank one is silently seven days.
        HintText(stringResource(R.string.supplies_field_refill_reminder_hint, DEFAULT_REFILL_REMINDER_DAYS))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = actions.onCancelEdit) { Text(stringResource(R.string.supplies_action_cancel)) }
            TextButton(onClick = { actions.onSave(medication.id, draft) }) {
                Text(stringResource(R.string.supplies_action_save), fontWeight = FontWeight.Bold)
            }
        }
    }
}
