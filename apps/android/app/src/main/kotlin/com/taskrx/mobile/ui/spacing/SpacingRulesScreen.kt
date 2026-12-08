package com.taskrx.mobile.ui.spacing

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.SpacingRule
import com.taskrx.mobile.format.describeMinutes
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.components.PrimaryButton

private val QUICK_GAPS = listOf(30 to "30 min", 60 to "1 hour", 120 to "2 hours", 240 to "4 hours")

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SpacingRulesContent(
    state: SpacingRulesState,
    onRefresh: () -> Unit,
    onStartAdd: () -> Unit,
    onStartEdit: (SpacingRule) -> Unit,
    onCancelForm: () -> Unit,
    onReminderA: (String) -> Unit,
    onReminderB: (String) -> Unit,
    onMinGapMinutesText: (String) -> Unit,
    onLabel: (String) -> Unit,
    onSave: () -> Unit,
    onDelete: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (state.adding) {
        Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            Text(
                if (state.editingRuleId == null) "New spacing rule" else "Edit spacing rule",
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            HintText("Your own minimum gap between two reminders in this profile. Shared batches split automatically.")

            if (state.reminders.size < 2) {
                HintText("Add at least two active reminders in this profile first.", Modifier.padding(top = 12.dp))
                TextButton(onClick = onCancelForm, modifier = Modifier.padding(top = 8.dp)) { Text("Back") }
                return
            }

            FieldLabel("First reminder")
            val aSelected = state.reminderAId ?: state.reminders.first().id
            ChoiceRow(
                options = state.reminders.map { it.id to it.name },
                value = aSelected,
                onChange = onReminderA,
            )

            FieldLabel("Second reminder")
            val bOptions = state.reminders.filter { it.id != aSelected }
            val bSelected = state.reminderBId?.takeIf { b -> bOptions.any { it.id == b } } ?: bOptions.first().id
            ChoiceRow(
                options = bOptions.map { it.id to it.name },
                value = bSelected,
                onChange = onReminderB,
            )

            FieldLabel("Minimum gap (minutes)")
            FlowRow(
                Modifier.fillMaxWidth().padding(top = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for ((minutes, label) in QUICK_GAPS) {
                    FilterChip(
                        selected = state.parsedGapMinutes == minutes,
                        onClick = { onMinGapMinutesText(minutes.toString()) },
                        label = { Text(label) },
                    )
                }
            }
            OutlinedTextField(
                value = state.minGapMinutesText,
                onValueChange = onMinGapMinutesText,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp).testTag("spacing_gap_input"),
                singleLine = true,
                placeholder = { Text("e.g. 240") },
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Number),
            )

            FieldLabel("Note (optional)")
            OutlinedTextField(
                value = state.label,
                onValueChange = onLabel,
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp).testTag("spacing_label_input"),
                singleLine = true,
                placeholder = { Text("e.g. Take separately") },
            )

            state.error?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }

            PrimaryButton(
                label = if (state.editingRuleId == null) "Save spacing rule" else "Save changes",
                onClick = onSave,
                modifier = Modifier.padding(top = 20.dp),
                enabled = state.canSave,
                busy = state.saving,
            )
            TextButton(onClick = onCancelForm, modifier = Modifier.padding(top = 8.dp)) { Text("Cancel") }
        }
        return
    }

    ListScaffold(
        loading = state.loading,
        error = state.error,
        refreshing = state.refreshing,
        onRefresh = onRefresh,
        skeletonRows = 4,
        loadingDescription = "Loading spacing rules",
        modifier = modifier,
    ) {
        item(key = "header") {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
                HintText("Your own timing gaps between two reminders in this profile. TaskRx splits shared batches automatically and shows remaining wait time.")
                TextButton(
                    onClick = onStartAdd,
                    enabled = state.reminders.size >= 2,
                    modifier = Modifier.padding(top = 4.dp).testTag("add_spacing_rule_button"),
                ) { Text("+ Add spacing rule") }
            }
            HorizontalDivider(color = TaskRxColors.Divider)
        }
        if (state.rules.isEmpty()) {
            item {
                EmptyState(
                    "No spacing rules",
                    if (state.reminders.size < 2) {
                        "Add at least two active reminders in this profile to declare a spacing rule."
                    } else {
                        "Add a spacing rule to keep two reminders out of the same Take-all batch."
                    },
                    Modifier.fillParentMaxSize(),
                )
            }
        } else {
            items(state.rules, key = { it.id }) { rule ->
                SpacingRuleRow(
                    rule = rule,
                    namesById = state.reminderNamesById,
                    onEdit = { onStartEdit(rule) },
                    onDelete = { onDelete(rule.id) },
                )
            }
        }
    }
}

@Composable
private fun SpacingRuleRow(
    rule: SpacingRule,
    namesById: Map<String, String>,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
) {
    val nameA = namesById[rule.reminderAId] ?: rule.reminderAId
    val nameB = namesById[rule.reminderBId] ?: rule.reminderBId
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text("$nameA ↔ $nameB", style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
        Text(
            "At least ${describeMinutes(rule.minGapMinutes)} apart",
            Modifier.padding(top = 2.dp),
            color = TaskRxColors.BodyText,
            style = MaterialTheme.typography.bodyMedium,
        )
        rule.label?.let {
            Text(it, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary, style = MaterialTheme.typography.bodySmall)
        }
        Row(
            Modifier.padding(top = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = onEdit) { Text("Edit") }
            TextButton(onClick = onDelete) { Text("Remove", color = TaskRxColors.Error) }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}
