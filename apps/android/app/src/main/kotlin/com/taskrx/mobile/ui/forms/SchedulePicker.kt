package com.taskrx.mobile.ui.forms

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TimeInput
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDialog
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.CycleTimes
import com.taskrx.core.domain.DAYS_OF_MONTH
import com.taskrx.core.domain.DailyTimes
import com.taskrx.core.domain.IntervalTimes
import com.taskrx.core.domain.MonthlyTimes
import com.taskrx.core.domain.NoneTimes
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.PhasedTimes
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.WeeklyTimes
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.cycleTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.intervalTimes
import com.taskrx.core.domain.monthlyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.phasedTimes
import com.taskrx.core.domain.weeklyTimes
import com.taskrx.mobile.R
import com.taskrx.mobile.format.describeInterval
import com.taskrx.mobile.format.formatFullDayTime
import com.taskrx.mobile.format.formatSupplyCount
import com.taskrx.mobile.format.formatTime
import com.taskrx.mobile.format.ordinalOf
import com.taskrx.mobile.ui.TaskRxColors
import com.taskrx.mobile.ui.components.ChoiceRow
import com.taskrx.mobile.ui.components.ErrorText
import com.taskrx.mobile.ui.components.FieldLabel
import com.taskrx.mobile.ui.components.HintText
import java.time.ZoneOffset

/**
 * Schedule picker for the reminder forms. Mirrors archive/expo-rn:apps/mobile SchedulePicker.tsx.
 *
 * It speaks :core's `ScheduleTimes` directly, one value discriminated by its own type, and
 * every variant is editable:
 *   - daily: a list of time slots
 *   - weekly: a set of weekdays, and the same slots on each
 *   - monthly: a set of dates of the month, and the same slots on each
 *   - interval: an hours field and a start instant
 *   - once: a single instant (ADR 0006: an instant, never a bare date)
 *   - none: nothing to edit; the reminder goes to the Backlog
 *
 * Times and dates are picked, never typed: no phone keyboard has a colon on its number pad, and
 * a typed "2026-08-04T09:30" asks for a hyphen, a letter T and a colon. The stored shapes are
 * unchanged ("HH:MM", an epoch instant).
 *
 * Whether the result can be saved is :core's `isWellFormedSchedule`; the hints here only
 * explain a field.
 */
@Composable
fun ScheduleTypeChooser(
    value: ScheduleType,
    onChange: (ScheduleTimes) -> Unit,
    now: () -> Long,
    modifier: Modifier = Modifier,
    /** "As needed" is a way to take a medication; a task has no doses to space out, and the Backlog is for things with no rule. */
    offerAsNeeded: Boolean = false,
) {
    ChoiceRow(
        options = ScheduleType.entries.filter { offerAsNeeded || it != ScheduleType.AsNeeded }.map { it to stringResource(it.labelRes) },
        value = value,
        // Receives a fresh default for the chosen variant, not the bare type.
        onChange = { onChange(defaultSchedule(it, now())) },
        modifier = modifier,
    )
}

@Composable
fun SchedulePicker(
    value: ScheduleTimes,
    onChange: (ScheduleTimes) -> Unit,
    modifier: Modifier = Modifier,
    now: () -> Long = System::currentTimeMillis,
    offerDoseUnits: Boolean = true,
) {
    Column(modifier.fillMaxWidth()) {
        when (value) {
            is DailyTimes -> TimesEditor(value.times) { onChange(dailyTimes(it)) }
            is WeeklyTimes -> WeeklyPicker(value, onChange)
            is MonthlyTimes -> MonthlyPicker(value, onChange)
            is IntervalTimes -> IntervalPicker(value, onChange, now)
            is CycleTimes -> CyclePicker(value, onChange, now, offerDoseUnits)
            is PhasedTimes -> PhasedPicker(value, onChange, now, offerDoseUnits)
            is OnceTimes ->
                InstantField(
                    label = stringResource(R.string.form_once_label),
                    hint = stringResource(R.string.form_once_hint),
                    value = value.at,
                    onChange = { onChange(onceTimes(it)) },
                    now = now,
                )
            NoneTimes ->
                HintText(stringResource(R.string.form_none_hint))
            is AsNeededTimes -> AsNeededPicker(value, onChange)
        }
    }
}

/**
 * The list of time slots, shared by the variants that carry one: the picking, the
 * validation hint and the add/remove affordances are written once. A slot is shown the way the
 * device shows a time and stored as "HH:MM".
 */
@Composable
private fun TimesEditor(
    times: List<String>,
    emptyHint: String = stringResource(R.string.form_times_empty_hint),
    onChange: (List<String>) -> Unit,
) {
    var editing by remember { mutableStateOf<Int?>(null) }
    FieldLabel(stringResource(R.string.form_times_label))
    if (times.isEmpty()) {
        HintText(emptyHint)
    }
    times.forEachIndexed { index, time ->
        val shown = timeInputToHourMinute(time)?.let { (hour, minute) -> clockLabel(hour, minute) } ?: time
        val timeItemCd = stringResource(R.string.form_time_item_cd, index + 1, shown)
        val removeTimeCd = stringResource(R.string.form_remove_time_cd, index + 1)
        Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton(
                onClick = { editing = index },
                modifier = Modifier.semantics { contentDescription = timeItemCd },
            ) { Text(shown) }
            TextButton(
                onClick = { onChange(times.filterIndexed { i, _ -> i != index }) },
                modifier = Modifier.semantics { contentDescription = removeTimeCd },
            ) { Text(stringResource(R.string.common_remove), color = TaskRxColors.Error) }
        }
        if (!isValidTimeInput(time)) ErrorText(stringResource(R.string.form_invalid_time_error))
    }
    TextButton(onClick = { onChange(times + "09:00") }) { Text(stringResource(R.string.form_add_time)) }

    editing?.takeIf { it in times.indices }?.let { index ->
        // A stored time that is not one opens the picker on 09:00 rather than crashing it.
        val (hour, minute) = timeInputToHourMinute(times[index]) ?: (9 to 0)
        TimeDialog(
            hour = hour,
            minute = minute,
            onDismiss = { editing = null },
            onConfirm = { h, m ->
                editing = null
                onChange(times.mapIndexed { i, t -> if (i == index) hourMinuteToTimeInput(h, m) else t })
            },
        )
    }
}

/** "9:00 AM" or "09:00": a clock time as the device shows it. The date is a stand-in; only the time is read. */
private fun clockLabel(hour: Int, minute: Int): String = formatTime((hour * 60L + minute) * 60_000L, ZoneOffset.UTC)

/**
 * The time picker in a dialog, on the device's 12 or 24 hour clock. It opens on the dial; "Type it"
 * swaps in two boxes for the hour and the minute, for someone who would rather use the number pad.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TimeDialog(
    hour: Int,
    minute: Int,
    onDismiss: () -> Unit,
    onConfirm: (hour: Int, minute: Int) -> Unit,
    title: String = stringResource(R.string.form_pick_time_title),
) {
    val state = rememberTimePickerState(hour, minute, android.text.format.DateFormat.is24HourFormat(LocalContext.current))
    var dial by rememberSaveable { mutableStateOf(true) }
    TimePickerDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        confirmButton = { TextButton(onClick = { onConfirm(state.hour, state.minute) }) { Text(stringResource(R.string.common_ok)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.common_cancel)) } },
        modeToggleButton = {
            TextButton(onClick = { dial = !dial }) {
                Text(stringResource(if (dial) R.string.form_time_type_it else R.string.form_time_use_dial))
            }
        },
    ) {
        if (dial) TimePicker(state) else TimeInput(state)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WeeklyPicker(value: WeeklyTimes, onChange: (ScheduleTimes) -> Unit) {
    FieldLabel(stringResource(R.string.form_days_label))
    FlowRow(
        Modifier.padding(top = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        WEEKDAY_LABEL_RES.forEachIndexed { day, labelRes ->
            val on = day in value.daysOfWeek
            val label = stringResource(labelRes)
            // A checkbox, spoken by the full label ("Mon"), with its state.
            androidx.compose.material3.Surface(
                shape = androidx.compose.foundation.shape.RoundedCornerShape(6.dp),
                color = if (on) TaskRxColors.Accent else androidx.compose.ui.graphics.Color.Transparent,
                contentColor = if (on) androidx.compose.ui.graphics.Color.White else androidx.compose.material3.MaterialTheme.colorScheme.onSurface,
                border =
                    androidx.compose.foundation.BorderStroke(
                        1.dp,
                        if (on) TaskRxColors.Accent else TaskRxColors.Outline,
                    ),
                modifier =
                    Modifier.toggleable(
                        value = on,
                        role = Role.Checkbox,
                        onValueChange = { onChange(weeklyTimes(toggleDay(value.daysOfWeek, day), value.times)) },
                    ),
            ) {
                Text(label, Modifier.padding(horizontal = 10.dp, vertical = 10.dp))
            }
        }
    }
    if (value.daysOfWeek.isEmpty()) ErrorText(stringResource(R.string.form_pick_one_day_error))
    TimesEditor(value.times) { onChange(weeklyTimes(value.daysOfWeek, it)) }
}

/**
 * The dates of the month, as a grid of 1 to 31, and the same time slots on each.
 *
 * A grid rather than a 31-row list, because picking the 1st and the 15th is two taps on a
 * sheet of dates and a scroll in a list. The dates are shown as `WeekdayPicker` shows its
 * days — a checkbox, spoken by its label — with the ordinal a person would say ("1st").
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MonthlyPicker(value: MonthlyTimes, onChange: (ScheduleTimes) -> Unit) {
    val heading =
        if (value.daysOfMonth.isEmpty()) {
            stringResource(R.string.form_dates_of_month_label)
        } else {
            stringResource(R.string.form_dates_of_month_selected, value.daysOfMonth.joinToString(", ") { ordinalOf(it) })
        }
    FieldLabel(heading)
    FlowRow(
        Modifier.padding(top = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        DAYS_OF_MONTH.forEach { date ->
            val on = date in value.daysOfMonth
            val label = ordinalOf(date)
            androidx.compose.material3.Surface(
                shape = androidx.compose.foundation.shape.RoundedCornerShape(6.dp),
                color = if (on) TaskRxColors.Accent else androidx.compose.ui.graphics.Color.Transparent,
                contentColor = if (on) androidx.compose.ui.graphics.Color.White else androidx.compose.material3.MaterialTheme.colorScheme.onSurface,
                border =
                    androidx.compose.foundation.BorderStroke(
                        1.dp,
                        if (on) TaskRxColors.Accent else TaskRxColors.Outline,
                    ),
                modifier =
                    Modifier.toggleable(
                        value = on,
                        role = Role.Checkbox,
                        onValueChange = { onChange(monthlyTimes(toggleMonthDay(value.daysOfMonth, date), value.times)) },
                    ),
            ) {
                Text(label, Modifier.padding(horizontal = 10.dp, vertical = 10.dp))
            }
        }
    }
    if (value.daysOfMonth.isEmpty()) HintText(stringResource(R.string.form_pick_one_date_hint))
    HintText(stringResource(R.string.form_month_last_day_hint))
    TimesEditor(value.times) { onChange(monthlyTimes(value.daysOfMonth, it)) }
}

/**
 * How soon the next dose of an as-needed medication is allowed: the least time between doses and,
 * if wanted, the most doses in 24 hours. No times at all; the app says when the next dose can be taken.
 */
@Composable
private fun AsNeededPicker(value: AsNeededTimes, onChange: (ScheduleTimes) -> Unit) {
    var unit by rememberSaveable { mutableStateOf(bestGapUnit(value.minGapMinutes)) }
    var gapText by rememberSaveable { mutableStateOf((value.minGapMinutes / unit.minutes).toString()) }
    var limitText by rememberSaveable { mutableStateOf(value.maxPer24h?.toString() ?: "") }
    fun changed(gap: String, to: GapUnit, limit: String) {
        gapText = gap
        unit = to
        limitText = limit
        onChange(asNeededTimes(gapMinutes(parseIntervalHours(gap), to), parseDailyLimit(limit)))
    }
    FieldLabel(stringResource(R.string.form_as_needed_gap_label))
    OutlinedTextField(
        value = gapText,
        onValueChange = { changed(it, unit, limitText) },
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
        singleLine = true,
        placeholder = { Text("4") },
        isError = parseIntervalHours(gapText) == 0,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
    )
    ChoiceRow(GapUnit.entries.map { it to stringResource(it.labelRes) }, unit, { changed(gapText, it, limitText) })
    FieldLabel(stringResource(R.string.form_as_needed_limit_label))
    OutlinedTextField(
        value = limitText,
        onValueChange = { changed(gapText, unit, it) },
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
        singleLine = true,
        placeholder = { Text(stringResource(R.string.form_as_needed_no_limit)) },
        isError = limitText.isNotBlank() && parseDailyLimit(limitText) == 0,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
    )
    HintText(stringResource(R.string.form_as_needed_hint))
}

@Composable
private fun IntervalPicker(value: IntervalTimes, onChange: (ScheduleTimes) -> Unit, now: () -> Long) {
    // Opens in the unit the stored hours divide into evenly, so an edited 336 shows as 2 weeks.
    var unit by rememberSaveable { mutableStateOf(bestIntervalUnit(value.hours)) }
    var amountText by rememberSaveable { mutableStateOf((value.hours / unit.hours).toString()) }
    fun changed(text: String, to: IntervalUnit) {
        amountText = text
        unit = to
        onChange(intervalTimes(intervalHours(parseIntervalHours(text), to), value.startAt))
    }
    FieldLabel(stringResource(R.string.form_repeat_every_label))
    OutlinedTextField(
        value = amountText,
        onValueChange = { changed(it, unit) },
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
        singleLine = true,
        placeholder = { Text("1") },
        isError = parseIntervalHours(amountText) == 0,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
    )
    ChoiceRow(IntervalUnit.entries.map { it to stringResource(it.labelRes) }, unit, { changed(amountText, it) })
    InstantField(
        label = stringResource(R.string.form_first_reminder_at_label),
        hint = stringResource(R.string.form_interval_hint, describeInterval(value.hours)),
        value = value.startAt,
        onChange = { onChange(intervalTimes(value.hours, it)) },
        now = now,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CivilDateField(
    label: String,
    value: String,
    now: () -> Long,
    onChange: (String) -> Unit,
) {
    var picking by remember { mutableStateOf(false) }
    var text by remember { mutableStateOf(value) }
    LaunchedEffect(value) {
        if (value != text) text = value
    }
    FieldLabel(label)
    Row(
        Modifier.fillMaxWidth().padding(top = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = text,
            onValueChange = {
                text = it
                onChange(it)
            },
            modifier = Modifier.weight(1f).semantics { contentDescription = label },
            singleLine = true,
            placeholder = { Text(stringResource(R.string.form_civil_date_placeholder)) },
            isError = !isValidCivilDate(text),
        )
        OutlinedButton(onClick = { picking = true }) { Text(stringResource(R.string.form_pick_date)) }
    }
    if (!isValidCivilDate(text)) {
        ErrorText(stringResource(R.string.form_civil_date_error, defaultAnchorDate(now())))
    }
    if (picking) {
        val initialMillis = civilDateToPickerMillis(text) ?: pickerDateMillis(now())
        val state = rememberDatePickerState(initialSelectedDateMillis = initialMillis)
        DatePickerDialog(
            onDismissRequest = { picking = false },
            confirmButton = {
                TextButton(
                    enabled = state.selectedDateMillis != null,
                    onClick = {
                        val picked = state.selectedDateMillis ?: return@TextButton
                        val formatted = pickerMillisToCivilDate(picked)
                        text = formatted
                        onChange(formatted)
                        picking = false
                    },
                ) { Text(stringResource(R.string.common_ok)) }
            },
            dismissButton = { TextButton(onClick = { picking = false }) { Text(stringResource(R.string.common_cancel)) } },
        ) { DatePicker(state) }
    }
}

@Composable
private fun CyclePicker(
    value: CycleTimes,
    onChange: (ScheduleTimes) -> Unit,
    now: () -> Long,
    offerDoseUnits: Boolean,
) {
    var activeText by rememberSaveable { mutableStateOf(if (value.activeDays > 0) value.activeDays.toString() else "") }
    var offText by rememberSaveable { mutableStateOf(if (value.offDays > 0) value.offDays.toString() else "") }
    var doseText by rememberSaveable { mutableStateOf(value.doseUnits?.let(::formatSupplyCount) ?: "") }

    fun emit(
        anchor: String = value.anchorDate,
        active: String = activeText,
        off: String = offText,
        times: List<String> = value.times,
        dose: String = doseText,
    ) {
        activeText = active
        offText = off
        doseText = dose
        onChange(
            cycleTimes(
                anchorDate = anchor,
                activeDays = parseIntervalHours(active),
                offDays = parseIntervalHours(off),
                times = times,
                doseUnits = if (offerDoseUnits) parseOptionalDoseUnitsInput(dose) else value.doseUnits,
            ),
        )
    }

    val activeDaysLabel = stringResource(R.string.form_active_days_label)
    val offDaysLabel = stringResource(R.string.form_off_days_label)
    val doseUnitsCd = stringResource(R.string.form_dose_units_cd)
    CivilDateField(stringResource(R.string.form_start_date_label), value.anchorDate, now) { emit(anchor = it) }
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f)) {
            FieldLabel(activeDaysLabel)
            OutlinedTextField(
                value = activeText,
                onValueChange = { emit(active = it) },
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = activeDaysLabel },
                singleLine = true,
                placeholder = { Text("21") },
                isError = parseIntervalHours(activeText) == 0,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            )
            if (parseIntervalHours(activeText) == 0) ErrorText(stringResource(R.string.form_at_least_one_day_error))
        }
        Column(Modifier.weight(1f)) {
            FieldLabel(offDaysLabel)
            OutlinedTextField(
                value = offText,
                onValueChange = { emit(off = it) },
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = offDaysLabel },
                singleLine = true,
                placeholder = { Text("7") },
                isError = parseIntervalHours(offText) == 0,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            )
            if (parseIntervalHours(offText) == 0) ErrorText(stringResource(R.string.form_at_least_one_day_error))
        }
    }
    if (offerDoseUnits) {
        val doseInvalid = doseText.isNotBlank() && parseOptionalDoseUnitsInput(doseText) == 0.0
        FieldLabel(stringResource(R.string.form_dose_units_optional_label))
        OutlinedTextField(
            value = doseText,
            onValueChange = { emit(dose = it) },
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = doseUnitsCd },
            singleLine = true,
            placeholder = { Text(stringResource(R.string.common_default)) },
            isError = doseInvalid,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        )
        if (doseInvalid) ErrorText(stringResource(R.string.form_positive_dose_error))
    }
    TimesEditor(value.times) { emit(times = it) }
    if (value.times.isEmpty()) ErrorText(stringResource(R.string.form_add_one_time_error))
}

@Composable
private fun PhasedPicker(
    value: PhasedTimes,
    onChange: (ScheduleTimes) -> Unit,
    now: () -> Long,
    offerDoseUnits: Boolean,
) {
    var nextId by remember { mutableIntStateOf(0) }
    var stageIds by remember { mutableStateOf(List(value.phases.size) { nextId++ }) }
    if (stageIds.size != value.phases.size) {
        stageIds = List(value.phases.size) { nextId++ }
    }

    CivilDateField(stringResource(R.string.form_start_date_label), value.anchorDate, now) { onChange(phasedTimes(it, value.phases)) }
    HintText(stringResource(R.string.form_phased_hint))

    value.phases.forEachIndexed { index, phase ->
        val stageKey = stageIds[index]
        key(stageKey) {
            var durationText by remember { mutableStateOf(if (phase.durationDays > 0) phase.durationDays.toString() else "") }
            var doseText by remember { mutableStateOf(phase.doseUnits?.let(::formatSupplyCount) ?: "") }

            fun updateStage(newRule: PhaseRule) {
                onChange(
                    phasedTimes(
                        value.anchorDate,
                        value.phases.mapIndexed { i, existing -> if (i == index) newRule else existing },
                    ),
                )
            }

            val removeStageCd = stringResource(R.string.form_remove_stage_cd, index + 1)
            val stageDurationCd = stringResource(R.string.form_stage_duration_cd, index + 1)
            val stageDoseCd = stringResource(R.string.form_stage_dose_units_cd, index + 1)
            Surface(
                shape = RoundedCornerShape(8.dp),
                border = androidx.compose.foundation.BorderStroke(1.dp, TaskRxColors.Outline),
                modifier = Modifier.fillMaxWidth().padding(top = 12.dp),
            ) {
                Column(Modifier.fillMaxWidth().padding(12.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(stringResource(R.string.form_stage_title, index + 1), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        if (value.phases.size > 1) {
                            TextButton(
                                onClick = {
                                    stageIds = stageIds.filterIndexed { i, _ -> i != index }
                                    onChange(phasedTimes(value.anchorDate, value.phases.filterIndexed { i, _ -> i != index }))
                                },
                                modifier = Modifier.semantics { contentDescription = removeStageCd },
                            ) { Text(stringResource(R.string.form_remove_stage), color = TaskRxColors.Error) }
                        }
                    }

                    FieldLabel(stringResource(R.string.form_duration_days_label), Modifier.padding(top = 4.dp))
                    OutlinedTextField(
                        value = durationText,
                        onValueChange = {
                            durationText = it
                            updateStage(phase.copy(durationDays = parseIntervalHours(it)))
                        },
                        modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = stageDurationCd },
                        singleLine = true,
                        placeholder = { Text("5") },
                        isError = parseIntervalHours(durationText) == 0,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                    if (parseIntervalHours(durationText) == 0) ErrorText(stringResource(R.string.form_enter_one_day_error))

                    if (offerDoseUnits) {
                        val doseInvalid = doseText.isNotBlank() && parseOptionalDoseUnitsInput(doseText) == 0.0
                        FieldLabel(stringResource(R.string.form_dose_units_optional_label))
                        OutlinedTextField(
                            value = doseText,
                            onValueChange = {
                                doseText = it
                                updateStage(phase.copy(doseUnits = parseOptionalDoseUnitsInput(it)))
                            },
                            modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = stageDoseCd },
                            singleLine = true,
                            placeholder = { Text(stringResource(R.string.common_default)) },
                            isError = doseInvalid,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        )
                        if (doseInvalid) ErrorText(stringResource(R.string.form_positive_dose_error))
                    }

                    HorizontalDivider(color = TaskRxColors.Divider, modifier = Modifier.padding(top = 12.dp))
                    TimesEditor(
                        times = phase.times,
                        emptyHint = stringResource(R.string.form_rest_stage_hint),
                    ) { newTimes -> updateStage(phase.copy(times = newTimes)) }
                }
            }
        }
    }

    TextButton(
        onClick = {
            stageIds = stageIds + (nextId++)
            onChange(phasedTimes(value.anchorDate, value.phases + PhaseRule(5, listOf("09:00"))))
        },
        modifier = Modifier.padding(top = 8.dp),
    ) { Text(stringResource(R.string.form_add_stage)) }

    if (value.phases.isEmpty() || value.phases.none { it.times.isNotEmpty() }) {
        ErrorText(stringResource(R.string.form_phased_no_times_error))
    }
}

/**
 * A local date and time, picked: the date first, then the time. Shared by the two variants that
 * carry one, so the picking and the "that is in the past" warning are written once.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun InstantField(label: String, hint: String, value: Long, onChange: (Long) -> Unit, now: () -> Long) {
    var step by remember { mutableStateOf(InstantStep.None) }
    var pickedDate by remember { mutableStateOf(0L) }
    val shown = formatFullDayTime(value)
    val instantCd = stringResource(R.string.form_instant_cd, label, shown)
    FieldLabel(label)
    OutlinedButton(
        onClick = { step = InstantStep.Date },
        modifier = Modifier.fillMaxWidth().padding(top = 4.dp).semantics { contentDescription = instantCd },
    ) { Text(shown) }
    if (value <= now()) ErrorText(stringResource(R.string.form_in_past_error))
    HintText(hint)

    when (step) {
        InstantStep.None -> Unit
        InstantStep.Date -> {
            val state = rememberDatePickerState(initialSelectedDateMillis = pickerDateMillis(value))
            DatePickerDialog(
                onDismissRequest = { step = InstantStep.None },
                confirmButton = {
                    TextButton(
                        enabled = state.selectedDateMillis != null,
                        onClick = {
                            pickedDate = state.selectedDateMillis ?: return@TextButton
                            step = InstantStep.Time
                        },
                    ) { Text(stringResource(R.string.common_next)) }
                },
                dismissButton = { TextButton(onClick = { step = InstantStep.None }) { Text(stringResource(R.string.common_cancel)) } },
            ) { DatePicker(state) }
        }
        InstantStep.Time -> {
            val (hour, minute) = instantHourMinute(value)
            TimeDialog(
                hour = hour,
                minute = minute,
                onDismiss = { step = InstantStep.None },
                onConfirm = { h, m ->
                    step = InstantStep.None
                    onChange(pickedInstant(pickedDate, h, m))
                },
            )
        }
    }
}

private enum class InstantStep { None, Date, Time }
