package com.taskrx.mobile.ui.forms

import androidx.annotation.StringRes
import com.taskrx.core.parser.DEFAULT_AS_NEEDED_GAP_MINUTES
import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.CycleTimes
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
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.phasedTimes
import com.taskrx.core.domain.weeklyTimes
import com.taskrx.mobile.R
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.util.Locale

/*
 * The editing helpers behind the schedule picker. Mirrors the non-visual half of
 * archive/expo-rn:apps/mobile/src/components/SchedulePicker.tsx.
 *
 * What makes a schedule SAVABLE is :core's `isWellFormedSchedule`; nothing here decides
 * that. These are presentation: where a form starts someone off, how a picked date and time
 * become an instant, and the hints shown beside a field.
 */

/** The variants the picker edits, in the order a person is likely to want them. */
enum class ScheduleType(@StringRes val labelRes: Int) {
    Daily(R.string.form_schedule_daily),
    Weekly(R.string.form_schedule_weekly),
    Monthly(R.string.form_schedule_monthly),
    Interval(R.string.form_schedule_interval),
    Cycle(R.string.form_schedule_cycle),
    Phased(R.string.form_schedule_phased),
    Once(R.string.form_schedule_once),
    None(R.string.form_schedule_none),

    /** A medication only: no times, a rule about how soon the next dose is allowed. */
    AsNeeded(R.string.form_schedule_as_needed),
}

fun scheduleTypeOf(schedule: ScheduleTimes): ScheduleType =
    when (schedule) {
        is DailyTimes -> ScheduleType.Daily
        is WeeklyTimes -> ScheduleType.Weekly
        is MonthlyTimes -> ScheduleType.Monthly
        is IntervalTimes -> ScheduleType.Interval
        is CycleTimes -> ScheduleType.Cycle
        is PhasedTimes -> ScheduleType.Phased
        is OnceTimes -> ScheduleType.Once
        NoneTimes -> ScheduleType.None
        is AsNeededTimes -> ScheduleType.AsNeeded
    }

/**
 * A fresh value of [type], used when the person switches variant. Switching replaces the
 * value rather than carrying fields across, because the variants share no field: an hours
 * count means nothing to a single moment.
 */
fun defaultSchedule(
    type: ScheduleType,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): ScheduleTimes =
    when (type) {
        ScheduleType.Daily -> dailyTimes(listOf("09:00"))
        // Weekdays, which is what "weekly rather than daily" almost always means: the
        // person is excluding the weekend. Sunday is 0.
        ScheduleType.Weekly -> weeklyTimes(listOf(1, 2, 3, 4, 5), listOf("09:00"))
        // No date pre-selected: the monthly grid is multi-select, so pre-selecting the 1st
        // meant tapping the 31st silently produced "1st and 31st". Starting empty lets the
        // person pick the exact date(s) they want.
        ScheduleType.Monthly -> monthlyTimes(emptyList(), listOf("09:00"))
        ScheduleType.Interval -> intervalTimes(8, now)
        ScheduleType.Cycle -> cycleTimes(defaultAnchorDate(now, zone), 21, 7, listOf("09:00"))
        ScheduleType.Phased -> phasedTimes(defaultAnchorDate(now, zone), listOf(PhaseRule(5, listOf("09:00"))))
        // An hour out, so the moment is ahead of the person filling the form in.
        ScheduleType.Once -> onceTimes(now + 3_600_000L)
        ScheduleType.None -> noneTimes()
        // Four hours is what the label of most over-the-counter pain relief says; no daily limit until one is typed.
        ScheduleType.AsNeeded -> asNeededTimes(DEFAULT_AS_NEEDED_GAP_MINUTES)
    }

/** Sunday first; the index is the domain's weekday number. */
val WEEKDAY_LABEL_RES: List<Int> =
    listOf(
        R.string.form_weekday_sun,
        R.string.form_weekday_mon,
        R.string.form_weekday_tue,
        R.string.form_weekday_wed,
        R.string.form_weekday_thu,
        R.string.form_weekday_fri,
        R.string.form_weekday_sat,
    )

/**
 * [dates] with [date] switched on or off, in ascending order.
 *
 * Ordering is the same argument as [toggleDay]'s: the stored list is canonical, so
 * two schedules naming the same dates are the same JSON however they were picked.
 */
fun toggleMonthDay(dates: List<Int>, date: Int): List<Int> {
    val selected = dates.toMutableSet()
    if (!selected.add(date)) selected.remove(date)
    return selected.sorted()
}

/**
 * [day] switched on or off, rebuilt from the canonical order rather than appended to, so
 * the stored order is Sunday-first however the person tapped them. Two schedules covering
 * the same days should not differ as JSON.
 */
fun toggleDay(days: List<Int>, day: Int): List<Int> {
    val selected = days.toMutableSet()
    if (!selected.add(day)) selected.remove(day)
    return WEEKDAY_LABEL_RES.indices.filter { it in selected }
}

private val TIME_PATTERN = Regex("""^([01]\d|2[0-3]):([0-5]\d)$""")

/** Whether a stored time is the strict 24-hour HH:MM the schedule holds. */
fun isValidTimeInput(value: String): Boolean = TIME_PATTERN.matches(value)

/** The hour and minute a stored "HH:MM" names, or null when it is not one. */
fun timeInputToHourMinute(value: String): Pair<Int, Int>? =
    TIME_PATTERN.matchEntire(value)?.let { it.groupValues[1].toInt() to it.groupValues[2].toInt() }

/** The stored "HH:MM" for a picked [hour] and [minute]: 24-hour and zero-padded, whatever the device shows. */
fun hourMinuteToTimeInput(hour: Int, minute: Int): String = String.format(Locale.ROOT, "%02d:%02d", hour, minute)

/**
 * What an interval is counted in on the form. The schedule itself only holds hours (the same
 * JSON the server stores), so a day is 24 of them and a week 168: the unit is how a person
 * says it, and [hours] is how it is kept.
 */
enum class IntervalUnit(@StringRes val labelRes: Int, val hours: Int) {
    Hours(R.string.form_unit_hours, 1),
    Days(R.string.form_unit_days, 24),
    Weeks(R.string.form_unit_weeks, 7 * 24),
}

/** The largest unit that counts [hours] exactly, so 336 reads back as 2 weeks and 36 as 36 hours. */
fun bestIntervalUnit(hours: Int): IntervalUnit =
    IntervalUnit.entries.reversed().firstOrNull { hours > 0 && hours % it.hours == 0 } ?: IntervalUnit.Hours

/** [amount] of [unit] as the hours the schedule keeps, held at the largest Int rather than wrapping round to a negative. */
fun intervalHours(amount: Int, unit: IntervalUnit): Int =
    minOf(amount.toLong() * unit.hours, Int.MAX_VALUE.toLong()).toInt()

/** The amount field of an interval: a positive whole number, or 0 (which the schedule then refuses to save). */
fun parseIntervalHours(text: String): Int {
    // Leading digits, as JavaScript's parseInt read them.
    val parsed = Regex("""^\s*\d+""").find(text)?.value?.trim()?.toIntOrNull() ?: return 0
    return if (parsed > 0) parsed else 0
}

/** What the least time between as-needed doses is counted in on the form. The schedule keeps minutes. */
enum class GapUnit(@StringRes val labelRes: Int, val minutes: Int) {
    Minutes(R.string.form_unit_minutes, 1),
    Hours(R.string.form_unit_hours, 60),
}

/** Hours when [minutes] is a whole number of them, so 240 reads back as 4 hours and 90 as 90 minutes. */
fun bestGapUnit(minutes: Int): GapUnit = if (minutes > 0 && minutes % GapUnit.Hours.minutes == 0) GapUnit.Hours else GapUnit.Minutes

/** [amount] of [unit] as the minutes the schedule keeps, held at the largest Int rather than wrapping round to a negative. */
fun gapMinutes(amount: Int, unit: GapUnit): Int = minOf(amount.toLong() * unit.minutes, Int.MAX_VALUE.toLong()).toInt()

/**
 * The "no more than" box: empty is no limit (null), and anything else is read as a count, with 0
 * for what is not one, which the schedule then refuses to save.
 */
fun parseDailyLimit(text: String): Int? = if (text.isBlank()) null else parseIntervalHours(text)

/**
 * The instant for a day the date picker returned and a time the time picker returned, in [zone].
 *
 * The date picker answers in UTC: [dateMillis] is midnight UTC of the calendar day the person
 * tapped. Reading that day in [zone] would name the day before anywhere behind UTC, so the day
 * is read in UTC and only then given the local time.
 */
fun pickedInstant(dateMillis: Long, hour: Int, minute: Int, zone: ZoneId = ZoneId.systemDefault()): Long {
    val day = Instant.ofEpochMilli(dateMillis).atZone(ZoneOffset.UTC).toLocalDate()
    return LocalDateTime.of(day, LocalTime.of(hour, minute)).atZone(zone).toInstant().toEpochMilli()
}

/** What to hand the date picker so it opens on the local day [ms] falls on: that day's midnight, in UTC. */
fun pickerDateMillis(ms: Long, zone: ZoneId = ZoneId.systemDefault()): Long =
    Instant.ofEpochMilli(ms).atZone(zone).toLocalDate().atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()

/** The local hour and minute of [ms] in [zone], for opening the time picker on a moment. */
fun instantHourMinute(ms: Long, zone: ZoneId = ZoneId.systemDefault()): Pair<Int, Int> {
    val time = Instant.ofEpochMilli(ms).atZone(zone)
    return time.hour to time.minute
}

/**
 * A count the person can clear. An empty box means "no value", which is a different thing
 * from zero: a supply of 0 pills is a claim, a blank field is the absence of one. Leading
 * numeric text is read the way JavaScript's `parseFloat` read it ("1." is 1, "7abc" is 7),
 * which is what lets "1.5" be typed one character at a time.
 */
fun parseCount(text: String): Double? {
    val match = Regex("""^\s*[+-]?(\d+\.?\d*|\.\d+)""").find(text) ?: return null
    return match.value.trim().toDoubleOrNull()?.takeIf { it.isFinite() }
}

private val CIVIL_DATE_PATTERN = Regex("""^\d{4}-\d{2}-\d{2}$""")

/** Local `"YYYY-MM-DD"` calendar date for [ms] in [zone]. */
fun defaultAnchorDate(ms: Long, zone: ZoneId = ZoneId.systemDefault()): String =
    Instant.ofEpochMilli(ms).atZone(zone).toLocalDate().toString()

/** Whether [value] is a strict Gregorian `"YYYY-MM-DD"` civil date. */
fun isValidCivilDate(value: String): Boolean =
    CIVIL_DATE_PATTERN.matches(value) && runCatching { LocalDate.parse(value) }.isSuccess

/** Midnight UTC millis of [value] for opening Material DatePicker, or null when invalid. */
fun civilDateToPickerMillis(value: String): Long? =
    if (!isValidCivilDate(value)) {
        null
    } else {
        LocalDate.parse(value).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    }

/** Formats a Material DatePicker UTC midnight selection back as `"YYYY-MM-DD"`. */
fun pickerMillisToCivilDate(dateMillis: Long): String =
    Instant.ofEpochMilli(dateMillis).atZone(ZoneOffset.UTC).toLocalDate().toString()

/**
 * Parses an optional per-stage / per-cycle `doseUnits` field: blank means `null` (inherit
 * `pillsPerDose`), positive finite numbers parse to themselves, and invalid non-blank text
 * returns `0.0` so `:core`'s `isWellFormedSchedule` rejects saving until fixed.
 */
fun parseOptionalDoseUnitsInput(text: String): Double? {
    if (text.isBlank()) return null
    val parsed = text.trim().toDoubleOrNull() ?: return 0.0
    return if (parsed.isFinite() && parsed > 0.0) parsed else 0.0
}
