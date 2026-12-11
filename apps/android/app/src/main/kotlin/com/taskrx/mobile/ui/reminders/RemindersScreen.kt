package com.taskrx.mobile.ui.reminders

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.CycleTimes
import com.taskrx.core.domain.DailyTimes
import com.taskrx.core.domain.IntervalTimes
import com.taskrx.core.domain.MonthlyTimes
import com.taskrx.core.domain.NoneTimes
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.PhasedTimes
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderAction
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ReminderPhase
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.WeeklyTimes
import com.taskrx.mobile.R
import com.taskrx.mobile.format.describeSchedule
import com.taskrx.mobile.format.formatDayTime
import com.taskrx.mobile.format.kindLabel
import com.taskrx.mobile.format.pauseLine
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.EmptyState
import com.taskrx.mobile.ui.components.KindTabs
import com.taskrx.mobile.ui.components.ListScaffold
import com.taskrx.mobile.ui.components.tabWordRes

data class RemindersActions(
    val onRefresh: () -> Unit,
    val onEdit: (Reminder) -> Unit,
    val onStop: (Reminder) -> Unit,
    val onPause: (Reminder, PauseChoice) -> Unit,
    val onResume: (Reminder) -> Unit,
    val onSearchDrug: () -> Unit,
    val onSpacingRules: () -> Unit = {},
    val onSaveAsTemplate: ((Reminder) -> Unit)? = null,
    val onScanBarcode: (() -> Unit)? = null,
)

/** Schedule filter for the Reminders list. Tasks default to [Recurring] so one-time tasks stay hidden. */
enum class ReminderScheduleFilter(val wire: String, @StringRes val labelRes: Int) {
    All("all", R.string.reminders_filter_all),
    Recurring("recurring", R.string.reminders_filter_recurring),
    AsNeeded("as_needed", R.string.reminders_filter_as_needed),
    Backlog("backlog", R.string.reminders_filter_backlog),
    Once("once", R.string.reminders_filter_once),
    ;

    fun matches(schedule: ScheduleTimes): Boolean =
        when (this) {
            All -> true
            Recurring ->
                schedule is DailyTimes ||
                    schedule is WeeklyTimes ||
                    schedule is MonthlyTimes ||
                    schedule is IntervalTimes ||
                    schedule is CycleTimes ||
                    schedule is PhasedTimes
            AsNeeded -> schedule is AsNeededTimes
            Backlog -> schedule is NoneTimes
            Once -> schedule is OnceTimes
        }

    companion object {
        fun fromWire(wire: String): ReminderScheduleFilter? = entries.firstOrNull { it.wire == wire }
    }
}

private fun offeredFiltersFor(
    kind: ReminderKind,
    entries: List<ReminderEntry>,
    selected: ReminderScheduleFilter,
): List<ReminderScheduleFilter> =
    when (kind) {
        ReminderKind.Task ->
            listOf(
                ReminderScheduleFilter.Recurring,
                ReminderScheduleFilter.Backlog,
                ReminderScheduleFilter.Once,
                ReminderScheduleFilter.All,
            )
        ReminderKind.Medication ->
            buildList {
                add(ReminderScheduleFilter.All)
                add(ReminderScheduleFilter.Recurring)
                add(ReminderScheduleFilter.AsNeeded)
                if (selected == ReminderScheduleFilter.Backlog || entries.any { ReminderScheduleFilter.Backlog.matches(it.reminder.schedule) }) {
                    add(ReminderScheduleFilter.Backlog)
                }
                if (selected == ReminderScheduleFilter.Once || entries.any { ReminderScheduleFilter.Once.matches(it.reminder.schedule) }) {
                    add(ReminderScheduleFilter.Once)
                }
            }
    }

private fun sortEntries(
    entries: List<ReminderEntry>,
    filter: ReminderScheduleFilter,
    now: Long,
): List<ReminderEntry> =
    if (filter == ReminderScheduleFilter.Once) {
        entries.sortedWith(
            Comparator { a, b ->
                val atA = (a.reminder.schedule as? OnceTimes)?.at ?: Long.MIN_VALUE
                val atB = (b.reminder.schedule as? OnceTimes)?.at ?: Long.MIN_VALUE
                val upA = atA >= now
                val upB = atB >= now
                val group = upB.compareTo(upA)
                if (group != 0) {
                    group
                } else {
                    val time = if (upA) atA.compareTo(atB) else atB.compareTo(atA)
                    if (time != 0) {
                        time
                    } else {
                        val name = a.reminder.name.lowercase().compareTo(b.reminder.name.lowercase())
                        if (name != 0) name else a.reminder.id.compareTo(b.reminder.id)
                    }
                }
            },
        )
    } else {
        entries.sortedWith(compareBy<ReminderEntry>({ it.reminder.name.lowercase() }, { it.reminder.id }))
    }

@Composable
private fun filteredEmptyCopy(kind: ReminderKind, filter: ReminderScheduleFilter): Pair<String, String> =
    when (kind to filter) {
        ReminderKind.Task to ReminderScheduleFilter.Recurring ->
            stringResource(R.string.reminders_empty_recurring_tasks_title) to stringResource(R.string.reminders_empty_recurring_tasks_body)
        ReminderKind.Task to ReminderScheduleFilter.Backlog ->
            stringResource(R.string.reminders_empty_backlog_tasks_title) to stringResource(R.string.reminders_empty_backlog_tasks_body)
        ReminderKind.Task to ReminderScheduleFilter.Once ->
            stringResource(R.string.reminders_empty_once_tasks_title) to stringResource(R.string.reminders_empty_once_tasks_body)
        ReminderKind.Medication to ReminderScheduleFilter.Recurring ->
            stringResource(R.string.reminders_empty_recurring_meds_title) to stringResource(R.string.reminders_empty_recurring_meds_body)
        ReminderKind.Medication to ReminderScheduleFilter.AsNeeded ->
            stringResource(R.string.reminders_empty_as_needed_meds_title) to stringResource(R.string.reminders_empty_as_needed_meds_body)
        ReminderKind.Medication to ReminderScheduleFilter.Backlog ->
            stringResource(R.string.reminders_empty_backlog_meds_title) to stringResource(R.string.reminders_empty_backlog_meds_body)
        ReminderKind.Medication to ReminderScheduleFilter.Once ->
            stringResource(R.string.reminders_empty_once_meds_title) to stringResource(R.string.reminders_empty_once_meds_body)
        else ->
            stringResource(R.string.reminders_empty_kind_title, stringResource(tabWordRes(kind)).lowercase()) to
                stringResource(R.string.reminders_empty_kind_body)
    }

@Composable
private fun lastCompletedLabel(entry: ReminderEntry): String {
    val whenText = entry.lastCompleted?.completedAt?.let { formatDayTime(it) } ?: stringResource(R.string.reminders_last_never)
    return stringResource(
        if (entry.reminder.kind == ReminderKind.Medication) R.string.reminders_last_taken else R.string.reminders_last_done,
        whenText,
    )
}

/** "Last taken: Never" / "Last done: Aug 4, 09:00": the Kind's word, ADR 0001. */
fun lastCompletedLine(entry: ReminderEntry): String {
    val word = if (entry.reminder.kind == ReminderKind.Medication) "taken" else "done"
    return "Last $word: ${entry.lastCompleted?.completedAt?.let { formatDayTime(it) } ?: "Never"}"
}

/** The Reminder list, drawn from [state]. Stopping asks first; it cannot be undone from here. */
@Composable
fun RemindersContent(
    state: RemindersState,
    actions: RemindersActions,
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
) {
    // The id, not the Reminder, so the dialog survives rotation.
    var confirming by rememberSaveable { mutableStateOf<String?>(null) }
    var pausing by rememberSaveable { mutableStateOf<String?>(null) }
    val pending = state.entries.firstOrNull { it.reminder.id == confirming }?.reminder
    val toPause = state.entries.firstOrNull { it.reminder.id == pausing }?.reminder

    // The list is split by Kind, as Today is. Kept as its wire word so it survives rotation.
    var tab by rememberSaveable { mutableStateOf(ReminderKind.Medication.wire) }
    var medFilterWire by rememberSaveable { mutableStateOf(ReminderScheduleFilter.All.wire) }
    var taskFilterWire by rememberSaveable { mutableStateOf(ReminderScheduleFilter.Recurring.wire) }
    val kind = ReminderKind.fromWire(tab) ?: ReminderKind.Medication
    val filter =
        when (kind) {
            ReminderKind.Medication -> ReminderScheduleFilter.fromWire(medFilterWire) ?: ReminderScheduleFilter.All
            ReminderKind.Task -> ReminderScheduleFilter.fromWire(taskFilterWire) ?: ReminderScheduleFilter.Recurring
        }
    val kindEntries = state.entries.filter { it.reminder.kind == kind }
    val filters = offeredFiltersFor(kind, kindEntries, filter)
    val currentNow = now()
    val shown = sortEntries(kindEntries.filter { filter.matches(it.reminder.schedule) }, filter, currentNow)

    Column(modifier) {
        KindTabs(kind, emptyMap(), { tab = it.wire })
        ListScaffold(
            loading = state.loading,
            error = state.error,
            refreshing = state.refreshing,
            onRefresh = actions.onRefresh,
            skeletonRows = 6,
            loadingDescription = stringResource(R.string.reminders_loading_cd),
            modifier = Modifier.weight(1f),
        ) {
            if (kind == ReminderKind.Medication) {
                item(key = "search") {
                    @OptIn(ExperimentalLayoutApi::class)
                    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(onClick = actions.onSearchDrug) { Text(stringResource(R.string.reminders_find_medication)) }
                        if (actions.onScanBarcode != null) {
                            TextButton(onClick = actions.onScanBarcode) { Text(stringResource(R.string.common_scan_barcode)) }
                        }
                        TextButton(onClick = actions.onSpacingRules) { Text(stringResource(R.string.reminders_spacing_rules)) }
                    }
                    HorizontalDivider(color = TaskRxColors.Divider)
                }
            }
            if (kindEntries.isNotEmpty()) {
                item(key = "filters") {
                    ScheduleFilterChips(
                        filters = filters,
                        selected = filter,
                        countOf = { f -> kindEntries.count { f.matches(it.reminder.schedule) } },
                        onSelect = { chosen ->
                            when (kind) {
                                ReminderKind.Medication -> medFilterWire = chosen.wire
                                ReminderKind.Task -> taskFilterWire = chosen.wire
                            }
                        },
                    )
                }
            }
            if (shown.isEmpty()) {
                item {
                    val (title, body) =
                        if (kindEntries.isEmpty()) {
                            stringResource(R.string.reminders_empty_kind_title, stringResource(tabWordRes(kind)).lowercase()) to
                                stringResource(R.string.reminders_empty_kind_body)
                        } else {
                            filteredEmptyCopy(kind, filter)
                        }
                    EmptyState(title, body, Modifier.fillParentMaxSize())
                }
            } else {
                items(shown, key = { it.reminder.id }) { entry ->
                    ReminderRow(
                        entry,
                        now = currentNow,
                        onEdit = { actions.onEdit(entry.reminder) },
                        onStop = { confirming = entry.reminder.id },
                        onPause = { pausing = entry.reminder.id },
                        onResume = { actions.onResume(entry.reminder) },
                        onSaveAsTemplate = actions.onSaveAsTemplate?.let { save -> { save(entry.reminder) } },
                    )
                }
            }
        }
    }

    if (toPause != null) {
        PauseDialog(
            toPause,
            now = now(),
            onConfirm = {
                pausing = null
                actions.onPause(toPause, it)
            },
            onDismiss = { pausing = null },
        )
    }

    if (pending != null) {
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text(stringResource(R.string.reminders_stop_dialog_title, pending.name)) },
            text = { Text(stringResource(R.string.reminders_stop_dialog_body)) },
            confirmButton = {
                TextButton(onClick = {
                    confirming = null
                    actions.onStop(pending)
                }) { Text(stringResource(R.string.reminders_stop_confirm), color = TaskRxColors.Error) }
            },
            dismissButton = { TextButton(onClick = { confirming = null }) { Text(stringResource(R.string.reminders_keep_it)) } },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ScheduleFilterChips(
    filters: List<ReminderScheduleFilter>,
    selected: ReminderScheduleFilter,
    countOf: (ReminderScheduleFilter) -> Int,
    onSelect: (ReminderScheduleFilter) -> Unit,
) {
    FlowRow(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        for (option in filters) {
            val count = countOf(option)
            val label = stringResource(option.labelRes)
            val text = if (count > 0) stringResource(R.string.reminders_filter_count, label, count) else label
            FilterChip(
                selected = option == selected,
                onClick = { onSelect(option) },
                label = { Text(text) },
            )
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ReminderRow(
    entry: ReminderEntry,
    now: Long,
    onEdit: () -> Unit,
    onStop: () -> Unit,
    onPause: () -> Unit,
    onResume: () -> Unit,
    onSaveAsTemplate: (() -> Unit)? = null,
) {
    val reminder = entry.reminder
    val kindWord = kindLabel(reminder.kind)
    val scheduleText = describeSchedule(reminder.schedule)
    val editActionLabel = stringResource(R.string.reminders_edit_action)
    val rowCd = stringResource(R.string.reminders_row_cd, kindWord, reminder.name, scheduleText)
    val editCd = stringResource(R.string.reminders_edit_cd, reminder.name)
    val saveAsTemplateCd = stringResource(R.string.reminders_save_as_template_cd, reminder.name)
    val pauseCd = stringResource(R.string.reminders_pause_cd, reminder.name)
    val stopCd = stringResource(R.string.reminders_stop_cd, reminder.name)
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        Column(
            Modifier
                .fillMaxWidth()
                .clickable(onClickLabel = editActionLabel, onClick = onEdit)
                .semantics(mergeDescendants = true) {
                    contentDescription = rowCd
                },
        ) {
            Text(reminder.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
            reminder.dosage?.let { Text(it, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary) }
            Text(
                stringResource(R.string.reminders_kind_schedule, kindWord, scheduleText),
                Modifier.padding(top = 4.dp),
                color = TaskRxColors.BodyText,
            )
            (reminder.timezonePolicy as? TimezonePolicy.FixedZone)?.let { fixed ->
                Text(
                    stringResource(R.string.reminders_fixed_timezone, fixed.zoneId),
                    Modifier
                        .padding(top = 4.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(TaskRxColors.PanelBlue)
                        .padding(horizontal = 8.dp, vertical = 2.dp),
                    color = TaskRxColors.Accent,
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            entry.pause?.let { Text(pauseLine(it, now), Modifier.padding(top = 4.dp), fontWeight = FontWeight.SemiBold, color = TaskRxColors.Secondary) }
            if (entry.phase == ReminderPhase.CourseCompleted) {
                Text(
                    stringResource(R.string.reminders_course_completed),
                    Modifier
                        .padding(top = 4.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(TaskRxColors.SuccessTint)
                        .padding(horizontal = 8.dp, vertical = 2.dp),
                    color = TaskRxColors.SuccessText,
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.Bold,
                )
            }
            Text(lastCompletedLabel(entry), Modifier.padding(top = 4.dp), color = TaskRxColors.Accent, style = MaterialTheme.typography.bodySmall)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = onEdit, modifier = Modifier.semantics { contentDescription = editCd }) { Text(editActionLabel) }
            if (onSaveAsTemplate != null) {
                TextButton(
                    onClick = onSaveAsTemplate,
                    modifier = Modifier.semantics { contentDescription = saveAsTemplateCd },
                ) { Text(stringResource(R.string.reminders_save_as_template)) }
            }
            // What this row offers is `:core`'s lifecycle, not a Kind or Schedule test written
            // here: a Task and an as-needed medication are never offered Pause, and a paused
            // Reminder is offered Resume instead ("Cancel pause" before it starts).
            val actions = entry.actions
            if (ReminderAction.Resume in actions) {
                val window = entry.pause
                val word = stringResource(if (window != null && window.from > now) R.string.reminders_cancel_pause else R.string.reminders_resume)
                val resumeCd = stringResource(R.string.reminders_action_on_name_cd, word, reminder.name)
                TextButton(onClick = onResume, modifier = Modifier.semantics { contentDescription = resumeCd }) { Text(word) }
            } else if (ReminderAction.Pause in actions) {
                TextButton(onClick = onPause, modifier = Modifier.semantics { contentDescription = pauseCd }) { Text(stringResource(R.string.reminders_pause)) }
            }
            if (ReminderAction.Stop in actions) {
                TextButton(onClick = onStop, modifier = Modifier.semantics { contentDescription = stopCd }) {
                    Text(stringResource(R.string.reminders_stop_confirm), color = TaskRxColors.Error)
                }
            }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}
