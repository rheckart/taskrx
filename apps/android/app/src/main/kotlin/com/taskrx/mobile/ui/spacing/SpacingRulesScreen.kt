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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.SpacingRule
import com.taskrx.mobile.R
import com.taskrx.mobile.format.describeMinutes
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.components.PrimaryButton

private val QUICK_GAPS =
    listOf(
        30 to R.string.spacing_gap_30_min,
        60 to R.string.spacing_gap_1_hour,
        120 to R.string.spacing_gap_2_hours,
        240 to R.string.spacing_gap_4_hours,
    )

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
                stringResource(if (state.editingRuleId == null) R.string.spacing_form_title_new else R.string.spacing_form_title_edit),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            HintText(stringResource(R.string.spacing_form_hint))

            if (state.reminders.size < 2) {
                HintText(stringResource(R.string.spacing_form_need_two_hint), Modifier.padding(top = 12.dp))
                TextButton(onClick = onCancelForm, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.spacing_action_back)) }
                return
            }

            FieldLabel(stringResource(R.string.spacing_field_first_reminder))
            val aSelected = state.reminderAId ?: state.reminders.first().id
            ChoiceRow(
                options = state.reminders.map { it.id to it.name },
                value = aSelected,
                onChange = onReminderA,
            )

            FieldLabel(stringResource(R.string.spacing_field_second_reminder))
            val bOptions = state.reminders.filter { it.id != aSelected }
            val bSelected = state.reminderBId?.takeIf { b -> bOptions.any { it.id == b } } ?: bOptions.first().id
            ChoiceRow(
                options = bOptions.map { it.id to it.name },
                value = bSelected,
                onChange = onReminderB,
            )

            FieldLabel(stringResource(R.string.spacing_field_min_gap))
            FlowRow(
                Modifier.fillMaxWidth().padding(top = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for ((minutes, labelRes) in QUICK_GAPS) {
                    FilterChip(
                        selected = state.parsedGapMinutes == minutes,
                        onClick = { onMinGapMinutesText(minutes.toString()) },
                        label = { Text(stringResource(labelRes)) },
                    )
                }
            }
            OutlinedTextField(
                value = state.minGapMinutesText,
                onValueChange = onMinGapMinutesText,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp).testTag("spacing_gap_input"),
                singleLine = true,
                placeholder = { Text(stringResource(R.string.spacing_field_min_gap_placeholder)) },
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Number),
            )

            FieldLabel(stringResource(R.string.spacing_field_note))
            OutlinedTextField(
                value = state.label,
                onValueChange = onLabel,
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp).testTag("spacing_label_input"),
                singleLine = true,
                placeholder = { Text(stringResource(R.string.spacing_field_note_placeholder)) },
            )

            state.error?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }

            PrimaryButton(
                label = stringResource(if (state.editingRuleId == null) R.string.spacing_action_save_new else R.string.spacing_action_save_edit),
                onClick = onSave,
                modifier = Modifier.padding(top = 20.dp),
                enabled = state.canSave,
                busy = state.saving,
            )
            TextButton(onClick = onCancelForm, modifier = Modifier.padding(top = 8.dp)) { Text(stringResource(R.string.spacing_action_cancel)) }
        }
        return
    }

    ListScaffold(
        loading = state.loading,
        error = state.error,
        refreshing = state.refreshing,
        onRefresh = onRefresh,
        skeletonRows = 4,
        loadingDescription = stringResource(R.string.spacing_loading),
        modifier = modifier,
    ) {
        item(key = "header") {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
                HintText(stringResource(R.string.spacing_header_hint))
                TextButton(
                    onClick = onStartAdd,
                    enabled = state.reminders.size >= 2,
                    modifier = Modifier.padding(top = 4.dp).testTag("add_spacing_rule_button"),
                ) { Text(stringResource(R.string.spacing_action_add)) }
            }
            HorizontalDivider(color = TaskRxColors.Divider)
        }
        if (state.rules.isEmpty()) {
            item {
                EmptyState(
                    stringResource(R.string.spacing_empty_title),
                    stringResource(if (state.reminders.size < 2) R.string.spacing_empty_need_two else R.string.spacing_empty_ready),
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
        Text(stringResource(R.string.spacing_pair_title, nameA, nameB), style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
        Text(
            stringResource(R.string.spacing_min_gap_apart, describeMinutes(rule.minGapMinutes)),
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
            TextButton(onClick = onEdit) { Text(stringResource(R.string.spacing_action_edit)) }
            TextButton(onClick = onDelete) { Text(stringResource(R.string.spacing_action_remove), color = TaskRxColors.Error) }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}
