package com.taskrx.mobile.ui.reminders

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.WatchedSource
import com.taskrx.mobile.R
import com.taskrx.mobile.format.formatFullDayTime
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.Centered
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import com.taskrx.mobile.ui.components.PillLabelImage
import com.taskrx.mobile.ui.components.PrimaryButton
import com.taskrx.mobile.ui.forms.ReminderFields

/** The edit form, drawn from [state]. The same fields as the new-reminder form, started from what is stored. */
@Composable
fun EditReminderContent(
    state: EditState,
    vm: EditReminderViewModel,
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
) {
    when (state) {
        EditState.Loading -> Centered(modifier) { Text(stringResource(R.string.reminders_loading_ellipsis)) }
        EditState.NotFound ->
            Centered(modifier) {
                Text(stringResource(R.string.reminders_not_found))
            }
        is EditState.Editing ->
            Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
                state.profileName?.let { profileName ->
                    FieldLabel(stringResource(R.string.common_profile), Modifier.padding(top = 0.dp))
                    Text(
                        profileName,
                        Modifier.padding(top = 4.dp, bottom = 12.dp),
                        style = MaterialTheme.typography.bodyLarge,
                    )
                }
                if (state.reminder.kind == ReminderKind.Medication) {
                    PillLabelImage(
                        labelImage = state.labelImage,
                        medicationName = state.reminder.name,
                        modifier = Modifier.padding(bottom = 12.dp),
                    )
                }
                ReminderFields(
                    kind = state.reminder.kind,
                    name = state.name,
                    onName = vm::setName,
                    detail = state.detail,
                    onDetail = vm::setDetail,
                    schedule = state.schedule,
                    onSchedule = vm::setSchedule,
                    now = now,
                    useFixedTimezone = state.useFixedTimezone,
                    fixedZoneId = state.fixedZoneId,
                    onUseFixedTimezone = vm::setUseFixedTimezone,
                    onFixedZoneId = vm::setFixedZoneId,
                )
                if (state.reminder.kind == ReminderKind.Task && state.reminder.overrides.isNotEmpty()) {
                    MovedOccurrences(state.reminder, vm::removeOverride, now = now)
                }
                if (state.reminder.kind == ReminderKind.Task) {
                    NoticeRules(state, vm)
                }
                state.error?.let { ErrorText(stringResource(R.string.common_save_failed_fmt, it), Modifier.padding(top = 16.dp)) }
                PrimaryButton(stringResource(R.string.reminders_save_changes), vm::save, Modifier.padding(top = 24.dp), enabled = state.canSave, busy = state.saving)
                OutlinedButton(
                    onClick = vm::saveAsTemplate,
                    enabled = state.canSave,
                    modifier = Modifier.fillMaxWidth().padding(top = 10.dp).testTag("save_as_template_button"),
                ) {
                    Text(stringResource(R.string.reminders_save_as_template))
                }
            }
    }
}

/**
 * The occurrences of this task that were moved off their scheduled moment.
 *
 * Shown so the list never becomes a mystery: an override whose source the Schedule no longer
 * produces (because the rule was edited) is inert, and this is where it can be removed. Each
 * row names both moments, because "moved" alone does not say from where.
 */
@Composable
private fun MovedOccurrences(
    reminder: Reminder,
    onRemove: (Long) -> Unit,
    now: () -> Long,
) {
    FieldLabel(stringResource(R.string.reminders_moved_occurrences_label), Modifier.padding(top = 24.dp))
    HintText(stringResource(R.string.reminders_moved_occurrences_hint))
    for (override in reminder.overrides) {
        val fromFormatted = formatFullDayTime(override.from)
        val removeMoveCd = stringResource(R.string.reminders_remove_move_cd, fromFormatted)
        Row(
            Modifier.fillMaxWidth().padding(top = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(formatFullDayTime(override.to), style = MaterialTheme.typography.bodyMedium)
                Text(
                    stringResource(R.string.reminders_moved_was, fromFormatted),
                    style = MaterialTheme.typography.bodySmall,
                    color = TaskRxColors.Secondary,
                )
            }
            TextButton(
                onClick = { onRemove(override.from) },
                modifier = Modifier.semantics { contentDescription = removeMoveCd },
            ) { Text(stringResource(R.string.common_remove)) }
        }
    }
}

/**
 * The rules that let a notice be proposed against this task: a watched source, and the words
 * that make a notice about it. A rule proposes; it never applies. An empty set of words means
 * "any notice from this source".
 */
@Composable
private fun NoticeRules(state: EditState.Editing, vm: EditReminderViewModel) {
    FieldLabel(stringResource(R.string.reminders_notice_rules_label), Modifier.padding(top = 24.dp))
    HintText(stringResource(R.string.reminders_notice_rules_hint))

    for ((index, rule) in state.reminder.noticeRules.withIndex()) {
        val removeRuleCd = stringResource(R.string.reminders_remove_rule_cd, rule.sourceValue)
        Row(
            Modifier.fillMaxWidth().padding(top = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(ruleDescription(rule), style = MaterialTheme.typography.bodyMedium)
                Text(
                    if (rule.terms.isEmpty()) stringResource(R.string.reminders_any_notice_from_source) else rule.terms.joinToString(", "),
                    style = MaterialTheme.typography.bodySmall,
                    color = TaskRxColors.Secondary,
                )
            }
            TextButton(
                onClick = { vm.removeNoticeRule(index) },
                modifier = Modifier.semantics { contentDescription = removeRuleCd },
            ) { Text(stringResource(R.string.common_remove)) }
        }
    }

    if (state.watchedSources.isEmpty()) {
        HintText(stringResource(R.string.reminders_no_watched_sources_hint))
        return
    }

    var selected by rememberSaveable { mutableStateOf(0) }
    var terms by rememberSaveable { mutableStateOf("") }
    val source = state.watchedSources[selected.coerceIn(0, state.watchedSources.lastIndex)]
    val addRuleCd = stringResource(R.string.reminders_add_rule_cd, source.label)
    ChoiceRow(
        state.watchedSources.map { it to it.label },
        source,
        { picked -> selected = state.watchedSources.indexOfFirst { it.id == picked.id }.coerceAtLeast(0) },
        Modifier.padding(top = 8.dp),
    )
    OutlinedTextField(
        value = terms,
        onValueChange = { terms = it },
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
        singleLine = true,
        placeholder = { Text(stringResource(R.string.reminders_terms_placeholder)) },
    )
    TextButton(
        onClick = { vm.addNoticeRule(source, terms) },
        modifier = Modifier.semantics { contentDescription = addRuleCd },
    ) { Text(stringResource(R.string.reminders_add_rule)) }
}

@Composable
private fun ruleDescription(rule: NoticeRule): String =
    when (rule.sourceKind) {
        com.taskrx.core.domain.SourceKind.Email -> stringResource(R.string.reminders_source_email, rule.sourceValue)
        com.taskrx.core.domain.SourceKind.App -> stringResource(R.string.reminders_source_app, rule.sourceValue)
        com.taskrx.core.domain.SourceKind.Share -> stringResource(R.string.reminders_source_share)
    }
