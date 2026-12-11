package com.taskrx.mobile.ui.today

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.onLongClick
import com.taskrx.mobile.ui.forms.TimeDialog
import java.time.Instant
import kotlinx.coroutines.delay
import java.time.ZoneId
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.taskrx.core.asneeded.asNeededStatus
import com.taskrx.core.asneeded.showsOnToday
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.batch.BatchSlot
import com.taskrx.core.batch.batchSlotsWithSpacing
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.isAnswerable
import com.taskrx.core.snooze.DEFAULT_SNOOZE_MINUTES
import com.taskrx.core.tasks.UpcomingDay
import com.taskrx.core.time.localCalendarDaysBetween
import com.taskrx.core.time.localDayBounds
import com.taskrx.core.timeline.TimelineRow
import com.taskrx.core.timeline.timelineRowKey
import com.taskrx.core.undo.undoWillBeMissed
import com.taskrx.mobile.R
import com.taskrx.mobile.asneeded.AsNeededEntry
import com.taskrx.mobile.format.asNeededLines
import com.taskrx.mobile.format.dayHeading
import com.taskrx.mobile.format.emptyDayBody
import com.taskrx.mobile.format.formatTime
import com.taskrx.mobile.format.kindLabel
import com.taskrx.mobile.format.rowDescription
import com.taskrx.mobile.format.spacingStatusLine
import com.taskrx.mobile.format.statusLabel
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.Centered
import com.taskrx.mobile.ui.components.KindTabs
import com.taskrx.mobile.ui.components.SectionHeader
import com.taskrx.mobile.ui.components.SkeletonList
import com.taskrx.mobile.ui.components.tabWordRes

/** Where each footer link goes. */
data class TodayActions(
    val onPreviousDay: () -> Unit,
    val onNextDay: () -> Unit,
    val onToday: () -> Unit,
    val onToggleHideCompleted: () -> Unit,
    val onSelectKind: (ReminderKind) -> Unit = {},
    /**
     * Take, snooze or skip every dose in a slot: the rows share one moment. A Take of missed
     * doses carries the hour and minute the person said they were taken at; otherwise both are null.
     */
    val onAnswerSlot: (List<TimelineRow>, BatchAction, Int?, Int?) -> Unit,
    val onRefresh: () -> Unit,
    val onOpenAnswer: (TimelineRow) -> Unit,
    /** Move the time a completed dose was taken to this hour and minute, on its own day. */
    val onChangeTime: (TimelineRow, Int, Int) -> Unit,
    val onUndo: (TimelineRow) -> Unit,
    val onAdd: () -> Unit,
    val onNewTask: () -> Unit,
    val onNewMedication: () -> Unit,
    val onAddDose: () -> Unit,
    val onReminders: () -> Unit,
    val onBacklog: () -> Unit,
    val onAdherence: () -> Unit,
    val onSupplies: () -> Unit,
    val onHistory: () -> Unit,
    val onSettings: () -> Unit,
    val onCatchUp: () -> Unit = {},
    val onNotices: () -> Unit = {},
    val onSpacingRules: () -> Unit = {},
    val onPlans: () -> Unit = {},
    val onAppointments: () -> Unit = {},
    /** Answer a task from its Overdue row: Done or Skip, without the answer screen. */
    val onAnswerTask: (TimelineRow, BatchAction) -> Unit = { _, _ -> },
    /** Record a dose of an as-needed medication as taken now. */
    val onTakeAsNeeded: (Reminder) -> Unit = {},
    /** Open the move dialog for one task occurrence. */
    val onMoveTask: (TimelineRow) -> Unit = {},
    /** Open the edit form for a task reminder. */
    val onEditReminder: (String) -> Unit = {},
    /** Move the occurrence the open dialog is showing to this moment. */
    val onConfirmMove: (Long) -> Unit = {},
    val onCancelMove: () -> Unit = {},
)

/**
 * The Today timeline, drawn from [state]. Mirrors the render half of
 * archive/expo-rn:apps/mobile/app/(app)/index.tsx; the banner above it is the caller's, passed as [banner]
 * because its subject is whether any row can reach the person, not the day itself.
 */
@Composable
fun TodayContent(
    state: TodayState,
    actions: TodayActions,
    modifier: Modifier = Modifier,
    banner: @Composable () -> Unit = {},
    /** Read when a button is pressed, so a screen left open for hours still judges by the real time. */
    now: () -> Long = System::currentTimeMillis,
    snoozeMinutes: Int = DEFAULT_SNOOZE_MINUTES,
) {
    Box(modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            banner()
            Row(verticalAlignment = Alignment.CenterVertically) {
                KindTabs(state.kind, state.toDoByKind, actions.onSelectKind, Modifier.weight(1f))
                MoreMenu(actions, state.noticeCount)
            }
            DayBar(state, actions)
            // Outside the list, so an as-needed medication on its own does not read as "no medications scheduled".
            if (state.kind == ReminderKind.Medication && state.dayOffset == 0 && state.asNeeded.isNotEmpty()) {
                AsNeededCards(state.asNeeded, actions.onTakeAsNeeded, now)
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                Timeline(state, actions, now, snoozeMinutes)
            }
        }
        AddButton(actions, Modifier.align(Alignment.BottomEnd).padding(16.dp))
    }

    state.move?.let { draft ->
        MoveOccurrenceDialog(
            draft = draft,
            now = now(),
            onConfirm = actions.onConfirmMove,
            onDismiss = actions.onCancelMove,
            snoozeMinutes = snoozeMinutes,
        )
    }
}

/**
 * The medications taken as needed whose window is open: a dose is allowed now, and became so
 * within the last hour. A medication waiting for its next dose stays off the screen, so a long
 * gap is not a countdown taking up the day. Read from the takings every minute rather than
 * stored, so a card appears when its window opens and goes when it closes.
 */
@Composable
private fun AsNeededCards(entries: List<AsNeededEntry>, onTake: (Reminder) -> Unit, now: () -> Long) {
    var current by remember(entries) { mutableLongStateOf(now()) }
    LaunchedEffect(entries) {
        while (true) {
            current = now()
            delay(60_000L - current % 60_000L)
        }
    }
    val showing = entries.filter { shows(it, current) }
    if (showing.isEmpty()) return
    Text(
        stringResource(R.string.today_as_needed_heading),
        Modifier.padding(start = 16.dp, top = 8.dp),
        style = MaterialTheme.typography.labelLarge,
        color = TaskRxColors.Secondary,
    )
    for (entry in showing) {
        val status = asNeededStatus(entry.schedule, entry.takings, current)
        val lines = asNeededLines(entry.schedule, status, current)
        val name = entry.reminder.name + (entry.reminder.dosage?.let { " ($it)" } ?: "")
        val takeNowCd = stringResource(R.string.today_take_now_cd, entry.reminder.name)
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 6.dp)
                .semantics(mergeDescendants = true) { contentDescription = "$name. ${lines.headline}. ${lines.detail}" },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
                Text(lines.headline, fontWeight = FontWeight.SemiBold, color = TaskRxColors.Completed)
                if (lines.detail.isNotEmpty()) Text(lines.detail, color = TaskRxColors.Secondary, fontSize = 14.sp)
            }
            Button(
                onClick = { onTake(entry.reminder) },
                shape = RoundedCornerShape(6.dp),
                modifier = Modifier.semantics { contentDescription = takeNowCd },
            ) { Text(stringResource(R.string.today_take)) }
        }
        HorizontalDivider(color = TaskRxColors.Divider)
    }
}

/** A card is shown only while its window is open (`showsOnToday`). */
private fun shows(entry: AsNeededEntry, now: Long): Boolean = showsOnToday(asNeededStatus(entry.schedule, entry.takings, now), now)

@Composable
private fun DayBar(state: TodayState, actions: TodayActions) {
    // The Tasks tab has no day: Overdue is the days behind and Upcoming is the week
    // ahead. Only Medications page by day, and only they are headed by one.
    if (state.kind == ReminderKind.Medication) DayNav(state, actions)
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), horizontalArrangement = Arrangement.End) {
        FilterChip(
            selected = state.hideCompleted,
            onClick = actions.onToggleHideCompleted,
            // Says what a tap does: while done rows are hidden it offers to show them.
            label = { Text(stringResource(if (state.hideCompleted) R.string.today_show_done else R.string.today_hide_done)) },
        )
    }
    HorizontalDivider(color = TaskRxColors.Divider, modifier = Modifier.padding(top = 4.dp))
}

@Composable
private fun DayNav(state: TodayState, actions: TodayActions) {
    val heading = dayHeading(state.dayOffset, state.windowStart)
    val prevDayCd = stringResource(R.string.today_previous_day_cd)
    val backToTodayCd = stringResource(R.string.today_back_to_today_cd)
    val nextDayCd = stringResource(R.string.today_next_day_cd)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TextButton(onClick = actions.onPreviousDay, modifier = Modifier.semantics { contentDescription = prevDayCd }) {
            Text("‹", fontSize = 44.sp)
        }
        TextButton(onClick = actions.onToday, modifier = Modifier.semantics { contentDescription = backToTodayCd }) {
            Text(heading, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        }
        // Medications stop at today; tasks can look ahead.
        TextButton(
            onClick = actions.onNextDay,
            enabled = state.canGoForward,
            modifier = Modifier.semantics { contentDescription = nextDayCd },
        ) {
            Text("›", fontSize = 44.sp)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Timeline(state: TodayState, actions: TodayActions, now: () -> Long, snoozeMinutes: Int) {
    // The dose whose time is being changed, if any.
    var editing by remember { mutableStateOf<TimelineRow?>(null) }
    // The slot whose overdue doses are waiting to be told when they were taken.
    var takingAll by remember { mutableStateOf<List<TimelineRow>?>(null) }
    takingAll?.let { rows ->
        val opened = Instant.ofEpochMilli(now()).atZone(ZoneId.systemDefault())
        TimeDialog(
            hour = opened.hour,
            minute = opened.minute,
            title = stringResource(R.string.today_when_did_you_take_them),
            onDismiss = { takingAll = null },
            onConfirm = { hour, minute ->
                takingAll = null
                actions.onAnswerSlot(rows, BatchAction.Take, hour, minute)
            },
        )
    }
    editing?.let { row ->
        val at = (row.completedAt ?: row.scheduledTime).let { Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault()) }
        TimeDialog(
            hour = at.hour,
            minute = at.minute,
            onDismiss = { editing = null },
            onConfirm = { hour, minute ->
                editing = null
                actions.onChangeTime(row, hour, minute)
            },
        )
    }
    when {
        state.loading -> SkeletonList(rows = 5, description = stringResource(R.string.today_loading_day_cd))
        state.error != null ->
            Centered {
                Text(stringResource(R.string.common_failed_to_load, state.error), color = TaskRxColors.Error, textAlign = TextAlign.Center)
            }
        state.kind == ReminderKind.Task ->
            TaskTimeline(
                state = state,
                actions = actions,
                now = now,
                snoozeMinutes = snoozeMinutes,
            )
        else ->
            MedicationTimeline(
                state = state,
                actions = actions,
                now = now,
                onTakeAll = { takingAll = it },
                onEdit = { editing = it },
            )
    }
}

/** The Medications tab: one day, slot bars, and the day's empty states. Unchanged by the Tasks sections. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MedicationTimeline(
    state: TodayState,
    actions: TodayActions,
    now: () -> Long,
    onTakeAll: (List<TimelineRow>) -> Unit,
    onEdit: (TimelineRow) -> Unit,
) {
    PullToRefreshBox(isRefreshing = state.refreshing, onRefresh = actions.onRefresh, modifier = Modifier.fillMaxSize()) {
        val visible = state.visibleRows
        if (visible.isEmpty()) {
            // Inside the refresh box so an empty day can still be pulled.
            val allDone = state.tabRows.isNotEmpty()
            LazyColumn(Modifier.fillMaxSize()) {
                item {
                    Centered(Modifier.fillParentMaxSize()) {
                        // With as-needed medications above, "no medications" would sit under a card that says
                        // "Ready now": it is the scheduled doses there are none of.
                        val asNeededAbove = state.kind == ReminderKind.Medication && state.dayOffset == 0 && state.asNeeded.any { shows(it, now()) }
                        val kindWordLower = stringResource(tabWordRes(state.kind)).lowercase()
                        Text(
                            when {
                                allDone -> stringResource(R.string.today_all_done_title)
                                asNeededAbove -> stringResource(R.string.today_no_scheduled_doses_title)
                                else -> stringResource(R.string.today_no_kind_scheduled, kindWordLower)
                            },
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                        )
                        Text(
                            when {
                                allDone -> stringResource(R.string.today_all_done_day_body)
                                asNeededAbove -> stringResource(R.string.today_no_scheduled_doses_body)
                                else -> emptyDayBody(state.dayOffset, dayHeading(state.dayOffset, state.windowStart))
                            },
                            Modifier.padding(top = 8.dp),
                            color = TaskRxColors.Secondary,
                            textAlign = TextAlign.Center,
                        )
                    }
                }
            }
        } else {
            // A slot's buttons sit above its own member rows, keyed by `(scheduledTime, batchGroup)`
            // so spaced doses split into independent batches never collide (ADR 0024).
            val slots = batchSlotsWithSpacing(visible, state.spacingRules)
            val slotByRowKey = HashMap<String, BatchSlot>()
            for (slot in slots) {
                for (slotRow in slot.rows) {
                    slotByRowKey[timelineRowKey(slotRow.reminderId, slotRow.scheduledTime)] = slot
                }
            }
            val emittedSlots = HashSet<Pair<Long, String?>>()
            val emittedRows = HashSet<String>()
            val entries = mutableListOf<Entry>()
            for (row in visible) {
                val key = timelineRowKey(row.reminderId, row.scheduledTime)
                if (key in emittedRows) continue
                val slot = slotByRowKey[key]
                if (slot != null && emittedSlots.add(slot.scheduledTime to slot.batchGroup)) {
                    entries += Entry.Slot(slot.scheduledTime, slot.batchGroup, slot.rows)
                    for (slotRow in slot.rows) {
                        val slotKey = timelineRowKey(slotRow.reminderId, slotRow.scheduledTime)
                        if (emittedRows.add(slotKey)) entries += Entry.Dose(slotRow)
                    }
                } else {
                    emittedRows += key
                    entries += Entry.Dose(row)
                }
            }
            // Room under the last row for the + button to float over.
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 88.dp)) {
                items(entries, key = { it.key }) { entry ->
                    when (entry) {
                        is Entry.Slot ->
                            SlotBar(
                                entry,
                                onAnswer = {
                                    // Past its Grace Period the app can only guess; ask rather than record now.
                                    if (it == BatchAction.Take && entry.rows.any { row -> isPastGrace(row, now()) }) {
                                        onTakeAll(entry.rows)
                                    } else {
                                        actions.onAnswerSlot(entry.rows, it, null, null)
                                    }
                                },
                            )
                        is Entry.Dose -> {
                            val currentNow = now()
                            val spacingLine =
                                if (state.dayOffset == 0 && isAnswerable(entry.row.status)) {
                                    state.spacingByReminderId[entry.row.reminderId]?.let { status ->
                                        spacingStatusLine(status, currentNow, state.reminderNamesById)
                                    }
                                } else {
                                    null
                                }
                            TimelineRowView(
                                shownStatus(entry.row, currentNow),
                                onPress = { actions.onOpenAnswer(entry.row) },
                                onLongPress = if (entry.row.status == InstanceStatus.Completed) ({ onEdit(entry.row) }) else null,
                                onUndo = if (entry.row.instanceId in state.undoable) ({ actions.onUndo(entry.row) }) else null,
                                spacingNotice = spacingLine,
                                fixedZoneBadge = state.fixedZonesByReminderId[entry.row.reminderId],
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * The Tasks tab: Overdue, Due today and Upcoming, each always headed. Each is filtered by
 * Hide done on its own, and one that is empty after filtering says so rather than vanishing.
 * When Hide done empties every section, "All done" says the person finished rather than that
 * nothing was ever there.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TaskTimeline(
    state: TodayState,
    actions: TodayActions,
    now: () -> Long,
    snoozeMinutes: Int,
) {
    PullToRefreshBox(isRefreshing = state.refreshing, onRefresh = actions.onRefresh, modifier = Modifier.fillMaxSize()) {
        val sections = state.sections
        val overdue = sections.overdue
        val dueToday = shownTasks(sections.dueToday, state.hideCompleted)
        val upcoming = shownUpcoming(sections.upcoming, state.hideCompleted)
        val anyRow = overdue.isNotEmpty() || sections.dueToday.isNotEmpty() || sections.upcoming.any { it.rows.isNotEmpty() }
        val anyVisible = overdue.isNotEmpty() || dueToday.isNotEmpty() || upcoming.isNotEmpty()

        if (!anyVisible && anyRow) {
            // Everything the tab has is done or skipped, and Hide done is on.
            LazyColumn(Modifier.fillMaxSize()) {
                item {
                    Centered(Modifier.fillParentMaxSize()) {
                        Text(stringResource(R.string.today_all_done_title), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        Text(
                            stringResource(R.string.today_all_done_list_body),
                            Modifier.padding(top = 8.dp),
                            color = TaskRxColors.Secondary,
                            textAlign = TextAlign.Center,
                        )
                    }
                }
            }
            return@PullToRefreshBox
        }

        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 88.dp)) {
            item(key = "header-overdue") { SectionHeader(stringResource(R.string.today_section_overdue)) }
            if (overdue.isEmpty()) {
                item(key = "empty-overdue") { EmptySection(stringResource(R.string.today_empty_overdue)) }
            } else {
                items(overdue, key = { "overdue-${it.reminderId}-${it.scheduledTime}" }) { row ->
                    OverdueTaskRow(
                        row = row,
                        now = now(),
                        snoozeMinutes = snoozeMinutes,
                        canUndo = row.instanceId in state.undoable,
                        actions = actions,
                    )
                }
            }

            item(key = "header-today") { SectionHeader(stringResource(R.string.today_section_due_today)) }
            if (dueToday.isEmpty()) {
                item(key = "empty-today") { EmptySection(stringResource(R.string.today_empty_due_today)) }
            } else {
                items(dueToday, key = { "today-${it.reminderId}-${it.scheduledTime}" }) { row ->
                    TaskRow(row, state, actions, snoozeMinutes)
                }
            }

            item(key = "header-upcoming") { SectionHeader(stringResource(R.string.today_section_upcoming)) }
            if (upcoming.isEmpty()) {
                item(key = "empty-upcoming") { EmptySection(stringResource(R.string.today_empty_upcoming)) }
            } else {
                for (day in upcoming) {
                    item(key = "upcoming-day-${day.dayStart}") { UpcomingDayHeader(day, now()) }
                    items(day.rows, key = { "upcoming-${it.reminderId}-${it.scheduledTime}" }) { row ->
                        TaskRow(row, state, actions, snoozeMinutes)
                    }
                }
            }
        }
    }
}

private fun shownTasks(rows: List<TimelineRow>, hideCompleted: Boolean): List<TimelineRow> =
    if (hideCompleted) rows.filter { it.status != InstanceStatus.Completed && it.status != InstanceStatus.Skipped } else rows

private fun shownUpcoming(days: List<UpcomingDay>, hideCompleted: Boolean): List<UpcomingDay> =
    days
        .map { UpcomingDay(it.dayStart, shownTasks(it.rows, hideCompleted)) }
        .filter { it.rows.isNotEmpty() }

@Composable
private fun EmptySection(text: String) {
    Text(
        text,
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
        color = TaskRxColors.Secondary,
    )
}

@Composable
private fun UpcomingDayHeader(day: UpcomingDay, now: Long) {
    val offset = localCalendarDaysBetween(now, day.dayStart)
    Text(
        dayHeading(offset, day.dayStart),
        Modifier.fillMaxWidth().padding(start = 16.dp, top = 10.dp, bottom = 2.dp),
        style = MaterialTheme.typography.labelLarge,
        fontWeight = FontWeight.Bold,
        color = TaskRxColors.Secondary,
    )
}

/** Long-pressing any task row opens its option menu: Snooze & Reschedule when answerable, plus Edit task. */
@Composable
private fun TaskRowWithMenu(
    row: TimelineRow,
    snoozeMinutes: Int,
    actions: TodayActions,
    content: @Composable (onLongPress: () -> Unit, longPressLabel: String) -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val answerable = isAnswerable(row.status)
    val taskOptionsLabel = stringResource(R.string.today_task_options_cd)
    Box {
        content({ menuOpen = true }, taskOptionsLabel)
        DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
            if (answerable) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.today_snooze_min, snoozeMinutes)) },
                    onClick = {
                        menuOpen = false
                        actions.onAnswerTask(row, BatchAction.Snooze)
                    },
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.today_reschedule_ellipsis)) },
                    onClick = {
                        menuOpen = false
                        actions.onMoveTask(row)
                    },
                )
            }
            DropdownMenuItem(
                text = { Text(stringResource(R.string.today_edit_task)) },
                onClick = {
                    menuOpen = false
                    actions.onEditReminder(row.reminderId)
                },
            )
        }
    }
}

/** One task in Due today or Upcoming: tap opens the answer screen, hold opens the task options menu. */
@Composable
private fun TaskRow(row: TimelineRow, state: TodayState, actions: TodayActions, snoozeMinutes: Int) {
    val displayTime = if (row.status == InstanceStatus.Snoozed) row.snoozedUntil ?: row.scheduledTime else row.scheduledTime
    TaskRowWithMenu(row, snoozeMinutes, actions) { onLongPress, longPressLabel ->
        TimelineRowView(
            row = row,
            onPress = { actions.onOpenAnswer(row) },
            onLongPress = onLongPress,
            longPressLabel = longPressLabel,
            onUndo = if (row.instanceId in state.undoable) ({ actions.onUndo(row) }) else null,
            displayTime = displayTime,
        )
    }
}

/**
 * An Overdue task. The word is the screen's, not a stored status: the row is still `pending` or
 * `missed` underneath, and Done, Reschedule or Skip answers it in place without a trip to the answer screen.
 *
 * The day is named as well as the time. Overdue can reach back arbitrarily far, so "09:00" alone
 * would read as this morning's and hide how late the task is.
 */
@Composable
private fun OverdueTaskRow(
    row: TimelineRow,
    now: Long,
    snoozeMinutes: Int,
    canUndo: Boolean,
    actions: TodayActions,
) {
    val dayStart = localDayBounds(row.scheduledTime, 0).start
    val dayText = dayHeading(localCalendarDaysBetween(now, dayStart), dayStart)
    val overdueStatus = stringResource(R.string.today_status_overdue)
    val doneCd = stringResource(R.string.today_done_task_cd, row.name)
    val rescheduleCd = stringResource(R.string.today_reschedule_task_cd, row.name)
    val skipCd = stringResource(R.string.today_skip_task_cd, row.name)
    TaskRowWithMenu(row, snoozeMinutes, actions) { onLongPress, longPressLabel ->
        TimelineRowView(
            row = row,
            onPress = { actions.onOpenAnswer(row) },
            statusText = overdueStatus,
            dayText = dayText,
            onLongPress = onLongPress,
            longPressLabel = longPressLabel,
            onUndo = if (canUndo) ({ actions.onUndo(row) }) else null,
            actions = {
                Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.End) {
                    TextButton(
                        onClick = { actions.onAnswerTask(row, BatchAction.Take) },
                        modifier = Modifier.semantics { contentDescription = doneCd },
                    ) { Text(stringResource(R.string.today_done)) }
                    TextButton(
                        onClick = { actions.onMoveTask(row) },
                        modifier = Modifier.semantics { contentDescription = rescheduleCd },
                    ) { Text(stringResource(R.string.today_reschedule_confirm)) }
                    TextButton(
                        onClick = { actions.onAnswerTask(row, BatchAction.Skip) },
                        modifier = Modifier.semantics { contentDescription = skipCd },
                    ) { Text(stringResource(R.string.today_skip)) }
                }
            },
        )
    }
}

/**
 * Whether a dose is Missed, or will be as soon as the sweep next runs. The stored status
 * lags the clock (the sweep only runs when the app opens), so the time is checked too.
 */
private fun isPastGrace(row: TimelineRow, now: Long): Boolean =
    row.status == InstanceStatus.Missed || (isAnswerable(row.status) && undoWillBeMissed(row.scheduledTime, now))

/**
 * The row as it reads on screen. An unanswered dose past its Grace Period is shown Missed even
 * before the sweep has stored it, so one dose never says Missed while its neighbours at the same
 * moment say nothing. Only Pending: a snooze may run later than the dose's own moment.
 */
private fun shownStatus(row: TimelineRow, now: Long): TimelineRow =
    if (row.status == InstanceStatus.Pending && undoWillBeMissed(row.scheduledTime, now)) row.copy(status = InstanceStatus.Missed) else row

private sealed interface Entry {
    val key: String

    class Slot(val scheduledTime: Long, val batchGroup: String?, val rows: List<TimelineRow>) : Entry {
        override val key = "slot-$scheduledTime-${batchGroup ?: "default"}"
    }

    class Dose(val row: TimelineRow) : Entry {
        override val key = timelineRowKey(row.reminderId, row.scheduledTime)
    }
}

/** Three buttons that answer every dose due at one moment. */
@Composable
private fun SlotBar(slot: Entry.Slot, onAnswer: (BatchAction) -> Unit) {
    val time = formatTime(slot.scheduledTime)
    val slotActions =
        listOf(
            BatchAction.Take to stringResource(R.string.today_slot_take_all),
            BatchAction.Snooze to stringResource(R.string.today_slot_snooze_all),
            BatchAction.Skip to stringResource(R.string.today_slot_skip_all),
        )
    Column(Modifier.fillMaxWidth().background(TaskRxColors.NextTint).padding(horizontal = 16.dp, vertical = 4.dp)) {
        Text(stringResource(R.string.today_slot_doses_header, time, slot.rows.size), style = MaterialTheme.typography.labelLarge, color = TaskRxColors.Secondary)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            for ((action, label) in slotActions) {
                val cd = stringResource(R.string.today_slot_action_cd, label, slot.rows.size, time)
                TextButton(
                    onClick = { onAnswer(action) },
                    modifier = Modifier.semantics { contentDescription = cd },
                ) { Text(label, fontWeight = FontWeight.SemiBold) }
            }
        }
    }
    HorizontalDivider(color = TaskRxColors.Divider)
}

/**
 * One row of the day.
 *
 * Three signals tell a dose from a task, because a single one always fails somebody: the
 * coloured edge carries a fast scan; the word beside the name carries a slow read and a
 * colour-blind one; and the same word is spoken in the row's description, the only channel
 * a screen reader has. The row is ONE target for a screen reader (Kind, name, time and
 * status as a phrase), not four.
 *
 * Whether it can be pressed is :core's `isAnswerable`, so the tap and the answer screen's
 * lookup ask the same question; an answered row is read but not offered as a button. A
 * snooze is a deferral, not an answer, so a snoozed moment stays open.
 */
@Composable
fun TimelineRowView(
    row: TimelineRow,
    onPress: () -> Unit,
    modifier: Modifier = Modifier,
    onLongPress: (() -> Unit)? = null,
    /** What a screen reader says the hold does. */
    longPressLabel: String = stringResource(R.string.today_change_time_taken),
    onUndo: (() -> Unit)? = null,
    /** Overrides the status word, for a display-only word such as an Overdue task's. */
    statusText: String? = null,
    /**
     * The day, for a row that is not on the day it sits under. An Overdue row can be days
     * back, and a bare time there reads as today's.
     */
    dayText: String? = null,
    /** Extra controls under the row, outside its merged description. */
    actions: (@Composable () -> Unit)? = null,
    /** The clock time shown on the row (a snoozed task shows when it was deferred to). */
    displayTime: Long = row.scheduledTime,
    /** Pure user-declared spacing wait line (ADR 0024); never a clinical claim. */
    spacingNotice: String? = null,
    /** Fixed IANA zone badge when the reminder uses TimezonePolicy.FixedZone. */
    fixedZoneBadge: String? = null,
) {
    val answered = !isAnswerable(row.status)
    val label = statusText ?: statusLabel(row)
    val kindColor = if (row.kind == ReminderKind.Medication) TaskRxColors.Medication else TaskRxColors.Task
    val baseDescription = rowDescription(row, statusText = statusText, dayText = dayText, displayTime = displayTime)
    val fixedZoneCd = fixedZoneBadge?.let { stringResource(R.string.today_fixed_timezone_cd, it) }
    val description =
        listOfNotNull(
            baseDescription,
            fixedZoneCd,
            spacingNotice,
        ).joinToString(". ")

    val answerCd = stringResource(R.string.today_answer_cd)
    val press =
        if (answered) {
            Modifier
        } else {
            // One gesture detector for both, so a tap is not swallowed by the long-press
            // detector: `detectTapGestures` consumes the down event and the click never fires.
            Modifier.combinedClickable(
                role = Role.Button,
                onClickLabel = answerCd,
                onLongClickLabel = onLongPress?.let { longPressLabel },
                onLongClick = onLongPress,
                onClick = onPress,
            )
        }
    // Held, not tapped, and not a click: an answered row still offers nothing to press, but
    // a held one can have the time it was taken changed. The same action is on the row's
    // semantics so a screen reader can reach it.
    val hold =
        if (onLongPress == null || !answered) {
            Modifier
        } else {
            Modifier
                .pointerInput(row.reminderId, row.scheduledTime, row.instanceId) { detectTapGestures(onLongPress = { onLongPress() }) }
                .semantics { onLongClick(label = longPressLabel) { onLongPress(); true } }
        }

    Column(modifier) {
        Row(
            Modifier
                .fillMaxWidth()
                .height(IntrinsicSize.Min)
                .then(press)
                .then(hold)
                .semantics(mergeDescendants = true) { contentDescription = description }
                .background(if (row.isNext) TaskRxColors.NextTint else Color.Transparent),
        ) {
            Box(Modifier.width(3.dp).fillMaxHeight().background(kindColor))
            Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
                Column(Modifier.width(84.dp)) {
                    if (dayText != null) {
                        Text(
                            dayText,
                            color = if (answered) TaskRxColors.Muted else TaskRxColors.Secondary,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                    Text(
                        formatTime(displayTime),
                        fontWeight = FontWeight.SemiBold,
                        color = if (answered) TaskRxColors.Muted else Color.Unspecified,
                    )
                    if (row.isNext) {
                        Text(stringResource(R.string.today_next_badge), color = TaskRxColors.Accent, fontSize = 11.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.5.sp)
                    }
                }
                Column(Modifier.weight(1f)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(
                            row.name,
                            style = MaterialTheme.typography.bodyLarge,
                            fontWeight = FontWeight.SemiBold,
                            color = if (answered) TaskRxColors.Muted else Color.Unspecified,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                        Text(
                            kindLabel(row.kind),
                            Modifier
                                .clip(RoundedCornerShape(4.dp))
                                .background(if (row.kind == ReminderKind.Medication) TaskRxColors.MedicationTint else TaskRxColors.TaskTint)
                                .padding(horizontal = 5.dp, vertical = 1.dp),
                            color = kindColor,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Bold,
                        )
                    }
                    row.dosage?.let { Text(it, Modifier.padding(top = 2.dp), color = TaskRxColors.Secondary, fontSize = 14.sp) }
                    fixedZoneBadge?.let { zone ->
                        Text(
                            stringResource(R.string.today_fixed_zone_badge, zone),
                            Modifier.padding(top = 2.dp),
                            color = TaskRxColors.Accent,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                    spacingNotice?.let { note ->
                        Text(
                            note,
                            Modifier
                                .padding(top = 4.dp)
                                .clip(RoundedCornerShape(4.dp))
                                .background(TaskRxColors.PanelBlue)
                                .padding(horizontal = 6.dp, vertical = 2.dp),
                            color = TaskRxColors.Accent,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                    if (label.isNotEmpty()) {
                        Text(label, Modifier.padding(top = 4.dp), color = statusColor(row.status), fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                    }
                }
            }
        }
        // Outside the row's merged description: it is a control of its own, not part of what the row says.
        if (onUndo != null) {
            val undoWord = stringResource(undoLabelRes(row.status, row.kind))
            Row(Modifier.fillMaxWidth().padding(end = 8.dp), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onUndo) { Text(stringResource(R.string.today_undo_action, undoWord)) }
            }
        }
        actions?.invoke()
        HorizontalDivider(color = TaskRxColors.Divider)
    }
}

/** What Undo takes back, named on the button so the row reads "Undo skip", not an unexplained "Undo". */
@StringRes
private fun undoLabelRes(status: InstanceStatus, kind: ReminderKind): Int =
    when (status) {
        InstanceStatus.Completed -> if (kind == ReminderKind.Medication) R.string.today_undo_take else R.string.today_undo_done
        InstanceStatus.Skipped -> R.string.today_undo_skip
        else -> R.string.today_undo_snooze
    }

@Composable
private fun statusColor(status: InstanceStatus): Color =
    when (status) {
        InstanceStatus.Completed -> TaskRxColors.Completed
        InstanceStatus.Missed -> TaskRxColors.Error
        InstanceStatus.Pending -> TaskRxColors.Secondary
        InstanceStatus.Skipped -> TaskRxColors.Skipped
        InstanceStatus.Snoozed -> TaskRxColors.Snoozed
    }

/**
 * The way to make something new, one round button over the list. "Add" is first and is the
 * only one that takes a phrase: natural-language entry is the primary creation surface for
 * both Kinds. The hand-entry forms stay reachable, because "New task" is still the shorter
 * road when there was never a phrase to type.
 */
@Composable
private fun AddButton(actions: TodayActions, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    val addCd = stringResource(R.string.today_add_cd)
    val items =
        listOf(
            stringResource(R.string.today_add_by_typing) to actions.onAdd,
            stringResource(R.string.today_new_task) to actions.onNewTask,
            stringResource(R.string.today_new_medication) to actions.onNewMedication,
            stringResource(R.string.today_log_dose) to actions.onAddDose,
        )
    Box(modifier) {
        FloatingActionButton(
            onClick = { open = true },
            modifier = Modifier.semantics { contentDescription = addCd },
        ) { Text("+", fontSize = 28.sp, fontWeight = FontWeight.Bold) }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for ((label, go) in items) {
                DropdownMenuItem(text = { Text(label) }, onClick = { open = false; go() })
            }
        }
    }
}

/** The screens that are not today: the rest of what the footer used to hold. */
@Composable
private fun MoreMenu(actions: TodayActions, noticeCount: Int) {
    var open by remember { mutableStateOf(false) }
    val moreCd = stringResource(R.string.today_more_cd)
    val noticesLabel =
        if (noticeCount > 0) stringResource(R.string.today_menu_notices_count, noticeCount)
        else stringResource(R.string.today_menu_notices)
    val items =
        listOf(
            noticesLabel to actions.onNotices,
            stringResource(R.string.today_menu_reminders) to actions.onReminders,
            stringResource(R.string.today_menu_spacing_rules) to actions.onSpacingRules,
            stringResource(R.string.today_menu_plans) to actions.onPlans,
            stringResource(R.string.today_menu_appointments) to actions.onAppointments,
            stringResource(R.string.today_menu_backlog) to actions.onBacklog,
            stringResource(R.string.today_menu_catch_up) to actions.onCatchUp,
            stringResource(R.string.today_menu_adherence) to actions.onAdherence,
            stringResource(R.string.today_menu_supplies) to actions.onSupplies,
            stringResource(R.string.today_menu_history) to actions.onHistory,
            stringResource(R.string.today_menu_settings) to actions.onSettings,
        )
    Box {
        TextButton(onClick = { open = true }, modifier = Modifier.semantics { contentDescription = moreCd }) {
            Text("⋮", fontSize = 28.sp)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for ((label, go) in items) {
                DropdownMenuItem(text = { Text(label) }, onClick = { open = false; go() })
            }
        }
    }
}
