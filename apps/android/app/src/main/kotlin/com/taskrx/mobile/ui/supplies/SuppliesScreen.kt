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
        loadingDescription = "Loading your supplies",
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
                    "No medications yet",
                    "Supplies are a medication thing — a task has nothing to run out of.",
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
        Text("Sort by", color = TaskRxColors.Secondary, style = MaterialTheme.typography.labelLarge)
        for (sort in SupplySort.entries) {
            FilterChip(selected = sort == selected, onClick = { onSort(sort) }, label = { Text(sort.label) })
        }
        FilterChip(
            selected = packingOpen,
            onClick = onTogglePacking,
            label = { Text("Pack for trip") },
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
        Text("Plan supply", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        HintText("See how much you need for the next few days or a trip.")
        FlowRow(
            Modifier.fillMaxWidth().padding(top = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            for (preset in PACKING_PRESETS) {
                FilterChip(
                    selected = state.packingDays == preset,
                    onClick = { onPackingDays(preset.toString()) },
                    label = { Text("$preset days") },
                )
            }
        }
        OutlinedTextField(
            value = state.packingDaysText,
            onValueChange = onPackingDays,
            label = { Text("Custom days") },
            singleLine = true,
            isError = state.packingDays == null,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
        )
        val days = state.packingDays
        if (days == null) {
            ErrorText("Enter between 1 and 3650 days.")
        } else if (state.packingNeeds.isEmpty()) {
            HintText("No scheduled medications due in the next $days ${if (days == 1) "day" else "days"}.")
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
    val unitsWord = if (need.unitsNeeded == 1.0) "unit" else "units"
    val occWord = if (need.occurrenceCount == 1L) "occurrence" else "occurrences"
    val title = listOfNotNull(need.name, need.dosage).joinToString(" · ")
    val remaining = need.pillsRemaining
    val shortfall = need.shortfallUnits
    val statusText: String
    val statusColor: Color
    when {
        remaining == null || shortfall == null -> {
            statusText = "Supply not tracked"
            statusColor = TaskRxColors.Muted
        }
        shortfall == 0.0 -> {
            statusText = "On hand: ${formatSupplyCount(remaining.coerceAtLeast(0.0))} · Enough on hand"
            statusColor = TaskRxColors.Completed
        }
        else -> {
            statusText = "On hand: ${formatSupplyCount(remaining.coerceAtLeast(0.0))} · Short by ${formatSupplyCount(shortfall)}"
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
            "${need.occurrenceCount} $occWord · ${formatSupplyCount(need.unitsNeeded)} $unitsWord needed",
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
            1 -> Text("Added \"${raised[0]}\" to your backlog.", fontWeight = FontWeight.SemiBold)
            else -> Text("Added ${raised.size} reminders to your backlog.", fontWeight = FontWeight.SemiBold)
        }
        when (retired.size) {
            0 -> Unit
            1 -> Text("Cleared \"${retired[0]}\" — you have enough now.", fontWeight = FontWeight.SemiBold)
            else -> Text("Cleared ${retired.size} reminders you no longer need.", fontWeight = FontWeight.SemiBold)
        }
        TextButton(onClick = onOpenBacklog) { Text("Open the backlog") }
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

    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp)) {
        // One sentence for a screen reader: name, headline and working, not three fragments.
        Column(Modifier.semantics(mergeDescendants = true) { contentDescription = "${medication.name}: $headline, $detail" }) {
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
                TextButton(onClick = onRecordDoseClick) { Text("Record a dose") }
                val doseSize = medication.pillsPerDose
                val hasDoseSize = doseSize != null && doseSize > 0.0
                if (hasDoseSize) {
                    // Named for the act rather than the fields: someone opens this because they have just come back from the pharmacy.
                    TextButton(onClick = { actions.onEdit(medication.id, SupplyEditMode.Refill) }) { Text("I collected a refill") }
                } else {
                    TextButton(onClick = { actions.onEdit(medication.id, SupplyEditMode.Details) }) { Text("Set up supply") }
                }
                TextButton(
                    onClick = { actions.onEditMedication(medication) },
                    modifier = Modifier.semantics { contentDescription = "Edit ${medication.name}" },
                ) { Text("Edit") }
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
        if (out) "Out of stock" else "Reorder now",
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
            SupplyEditMode.entries.map { it to it.label },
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
                "Currently on hand: ${formatSupplyCount(currentSupply.coerceAtLeast(0.0))}"
            } else {
                "No current supply recorded"
            },
            style = MaterialTheme.typography.bodySmall,
            color = TaskRxColors.Secondary,
        )
        FieldLabel("Amount received", Modifier.padding(top = 8.dp))
        OutlinedTextField(
            value = amountText,
            onValueChange = { amountText = it },
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            singleLine = true,
            placeholder = { Text("e.g. 30") },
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
                    label = { Text("+$preset") },
                )
            }
        }
        if (amountText.isBlank()) {
            HintText("Type how many you received — it will be added to what you have.")
        } else if (parsed == null || newTotal == null) {
            ErrorText("Enter an amount greater than 0.")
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
                        "${formatSupplyCount(currentSupply.coerceAtLeast(0.0))} + ${formatSupplyCount(parsed)} = ${formatSupplyCount(newTotal)} remaining"
                    } else {
                        "New total: ${formatSupplyCount(newTotal)} remaining"
                    },
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    if (previewProjection is RefillProjection.RefillOutlook) {
                        "${refillHeadline(previewMedication, previewProjection)} — ${refillDetail(previewMedication, previewProjection)}"
                    } else {
                        "Set pills per dose under Supply details to see how long it lasts."
                    },
                    Modifier.padding(top = 2.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = TaskRxColors.BodyText,
                )
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = actions.onCancelEdit) { Text("Cancel") }
            TextButton(
                onClick = { parsed?.let { actions.onCollectRefill(medication.id, it) } },
                enabled = newTotal != null,
            ) { Text("Add refill", fontWeight = FontWeight.Bold) }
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
        NumberField("Pills remaining", medication.pillsRemaining, { draft = draft.copy(pillsRemaining = it) })
        NumberField("Pills per dose", medication.pillsPerDose, { draft = draft.copy(pillsPerDose = it) })
        NumberField(
            "Remind me to reorder this many days ahead",
            medication.refillReminderDays,
            // A whole number of days: the box reads a decimal, the column holds an integer.
            { draft = draft.copy(refillReminderDays = it?.toInt()?.coerceAtLeast(0)) },
        )
        // The default said out loud: a warning window has to be some number for a reminder
        // to ever be raised, so a blank one is silently seven days.
        HintText("Blank means $DEFAULT_REFILL_REMINDER_DAYS days.")
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = actions.onCancelEdit) { Text("Cancel") }
            TextButton(onClick = { actions.onSave(medication.id, draft) }) { Text("Save", fontWeight = FontWeight.Bold) }
        }
    }
}
