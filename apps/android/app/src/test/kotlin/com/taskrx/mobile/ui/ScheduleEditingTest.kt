package com.taskrx.mobile.ui

import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.CycleTimes
import com.taskrx.core.domain.DailyTimes
import com.taskrx.core.domain.IntervalTimes
import com.taskrx.core.domain.MonthlyTimes
import com.taskrx.core.domain.NoneTimes
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.PhasedTimes
import com.taskrx.core.domain.WeeklyTimes
import com.taskrx.core.domain.isWellFormedSchedule
import com.taskrx.mobile.ui.forms.ScheduleType
import com.taskrx.mobile.ui.forms.civilDateToPickerMillis
import com.taskrx.mobile.ui.forms.defaultAnchorDate
import com.taskrx.mobile.ui.forms.defaultSchedule
import com.taskrx.mobile.ui.forms.hourMinuteToTimeInput
import com.taskrx.mobile.ui.forms.instantHourMinute
import com.taskrx.mobile.ui.forms.isValidCivilDate
import com.taskrx.mobile.ui.forms.isValidTimeInput
import com.taskrx.mobile.ui.forms.parseCount
import com.taskrx.mobile.ui.forms.parseOptionalDoseUnitsInput
import com.taskrx.mobile.ui.forms.pickerMillisToCivilDate
import com.taskrx.mobile.ui.forms.GapUnit
import com.taskrx.mobile.ui.forms.IntervalUnit
import com.taskrx.mobile.ui.forms.bestGapUnit
import com.taskrx.mobile.ui.forms.gapMinutes
import com.taskrx.mobile.ui.forms.parseDailyLimit
import com.taskrx.mobile.ui.forms.bestIntervalUnit
import com.taskrx.mobile.ui.forms.intervalHours
import com.taskrx.mobile.ui.forms.parseIntervalHours
import com.taskrx.mobile.ui.forms.pickedInstant
import com.taskrx.mobile.ui.forms.pickerDateMillis
import com.taskrx.mobile.ui.forms.scheduleTypeOf
import com.taskrx.mobile.ui.forms.timeInputToHourMinute
import com.taskrx.mobile.ui.forms.toggleDay
import com.taskrx.mobile.ui.forms.toggleMonthDay
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ScheduleEditingTest {
    private val now = 1_800_000_000_000L

    @Test
    fun `every variant starts from its expected default`() {
        for (type in ScheduleType.entries) {
            val schedule = defaultSchedule(type, now)
            assertEquals(type, scheduleTypeOf(schedule))
            if (type == ScheduleType.Monthly) {
                assertFalse(isWellFormedSchedule(schedule), "Monthly waits for the person to pick at least one date")
                val picked = (schedule as MonthlyTimes).let { MonthlyTimes(toggleMonthDay(it.daysOfMonth, 31), it.times) }
                assertEquals(listOf(31), picked.daysOfMonth)
                assertTrue(isWellFormedSchedule(picked))
            } else {
                assertTrue(isWellFormedSchedule(schedule), "$type")
            }
        }
    }

    @Test
    fun `as needed starts at four hours with no daily limit`() {
        assertEquals(AsNeededTimes(240, null), defaultSchedule(ScheduleType.AsNeeded, now))
        assertEquals(ScheduleType.AsNeeded, scheduleTypeOf(AsNeededTimes(90, 5)))
    }

    @Test
    fun `a gap reads back in hours when it is a whole number of them, else in minutes`() {
        assertEquals(GapUnit.Hours, bestGapUnit(240))
        assertEquals(GapUnit.Hours, bestGapUnit(60))
        assertEquals(GapUnit.Minutes, bestGapUnit(90))
        assertEquals(GapUnit.Minutes, bestGapUnit(0))
        assertEquals(240, gapMinutes(4, GapUnit.Hours))
        assertEquals(45, gapMinutes(45, GapUnit.Minutes))
        assertEquals(Int.MAX_VALUE, gapMinutes(Int.MAX_VALUE, GapUnit.Hours))
    }

    @Test
    fun `the daily limit box is no limit when empty and refused when it is not a count`() {
        assertNull(parseDailyLimit(""))
        assertNull(parseDailyLimit("  "))
        assertEquals(5, parseDailyLimit("5"))
        assertEquals(0, parseDailyLimit("abc"))
        assertEquals(0, parseDailyLimit("0"))
        assertFalse(isWellFormedSchedule(AsNeededTimes(240, parseDailyLimit("0"))))
    }

    @Test
    fun `the defaults are the common case for each variant`() {
        assertEquals(DailyTimes(listOf("09:00")), defaultSchedule(ScheduleType.Daily, now))
        assertEquals(WeeklyTimes(listOf(1, 2, 3, 4, 5), listOf("09:00")), defaultSchedule(ScheduleType.Weekly, now))
        assertEquals(MonthlyTimes(emptyList(), listOf("09:00")), defaultSchedule(ScheduleType.Monthly, now))
        assertEquals(IntervalTimes(8, now), defaultSchedule(ScheduleType.Interval, now))
        // An hour out, so the moment is ahead of the person filling the form in.
        assertEquals(OnceTimes(now + 3_600_000L), defaultSchedule(ScheduleType.Once, now))
        assertEquals(NoneTimes, defaultSchedule(ScheduleType.None, now))
    }

    @Test
    fun `toggling a day keeps Sunday-first order however the person tapped`() {
        assertEquals(listOf(0, 1, 2), toggleDay(listOf(2, 1), 0))
        assertEquals(listOf(1, 3), toggleDay(listOf(1, 2, 3), 2))
        assertEquals(emptyList(), toggleDay(listOf(4), 4))
    }

    @Test
    fun `a monthly schedule reads back as monthly, and toggling a date keeps it ascending`() {
        assertEquals(ScheduleType.Monthly, scheduleTypeOf(MonthlyTimes(listOf(1, 15), listOf("09:00"))))
        assertEquals(listOf(1, 15), toggleMonthDay(listOf(15), 1))
        assertEquals(listOf(1), toggleMonthDay(listOf(1, 15), 15))
        assertEquals(emptyList(), toggleMonthDay(listOf(31), 31))
    }

    @Test
    fun `a time is valid only as strict 24 hour HH colon MM`() {
        assertTrue(isValidTimeInput("00:00"))
        assertTrue(isValidTimeInput("23:59"))
        assertFalse(isValidTimeInput("24:00"))
        assertFalse(isValidTimeInput("09:60"))
        assertFalse(isValidTimeInput("9:00"))
        assertFalse(isValidTimeInput(""))
    }

    @Test
    fun `an interval opens in the largest unit that counts it exactly`() {
        assertEquals(IntervalUnit.Weeks, bestIntervalUnit(336))
        assertEquals(IntervalUnit.Days, bestIntervalUnit(72))
        assertEquals(IntervalUnit.Days, bestIntervalUnit(24))
        assertEquals(IntervalUnit.Hours, bestIntervalUnit(36))
        assertEquals(IntervalUnit.Hours, bestIntervalUnit(8))
        assertEquals(IntervalUnit.Hours, bestIntervalUnit(0))
    }

    @Test
    fun `an amount of days or weeks is kept as hours, and never wraps`() {
        assertEquals(5, intervalHours(5, IntervalUnit.Hours))
        assertEquals(72, intervalHours(3, IntervalUnit.Days))
        assertEquals(336, intervalHours(2, IntervalUnit.Weeks))
        assertEquals(0, intervalHours(0, IntervalUnit.Weeks))
        assertEquals(Int.MAX_VALUE, intervalHours(Int.MAX_VALUE, IntervalUnit.Weeks))
    }

    @Test
    fun `interval hours are leading digits, and anything else is zero`() {
        assertEquals(8, parseIntervalHours("8"))
        assertEquals(12, parseIntervalHours(" 12h"))
        assertEquals(0, parseIntervalHours(""))
        assertEquals(0, parseIntervalHours("0"))
        assertEquals(0, parseIntervalHours("abc"))
        assertEquals(0, parseIntervalHours("-3"))
    }

    @Test
    fun `a picked time is stored as 24-hour HH MM, padded`() {
        assertEquals("08:05", hourMinuteToTimeInput(8, 5))
        assertEquals("23:59", hourMinuteToTimeInput(23, 59))
        assertEquals("00:00", hourMinuteToTimeInput(0, 0))
    }

    @Test
    fun `a stored time is read back as an hour and a minute, or not at all`() {
        assertEquals(8 to 5, timeInputToHourMinute("08:05"))
        assertEquals(23 to 59, timeInputToHourMinute("23:59"))
        assertNull(timeInputToHourMinute("25:99"))
        assertNull(timeInputToHourMinute("9:00"))
        assertNull(timeInputToHourMinute(""))
    }

    @Test
    fun `the day the date picker returns is the day the person tapped, west of UTC`() {
        val newYork = ZoneId.of("America/New_York")
        // The picker answers midnight UTC of the tapped day. Read in New York that is 8 pm the day before.
        val tapped = java.time.LocalDate.of(2026, 8, 4).atStartOfDay(java.time.ZoneOffset.UTC).toInstant().toEpochMilli()

        val picked = pickedInstant(tapped, 9, 30, newYork)

        assertEquals(java.time.ZonedDateTime.of(2026, 8, 4, 9, 30, 0, 0, newYork).toInstant().toEpochMilli(), picked)
    }

    @Test
    fun `the day the date picker returns is the day the person tapped, east of UTC`() {
        val auckland = ZoneId.of("Pacific/Auckland")
        val tapped = java.time.LocalDate.of(2026, 8, 4).atStartOfDay(java.time.ZoneOffset.UTC).toInstant().toEpochMilli()

        val picked = pickedInstant(tapped, 9, 30, auckland)

        assertEquals(java.time.ZonedDateTime.of(2026, 8, 4, 9, 30, 0, 0, auckland).toInstant().toEpochMilli(), picked)
    }

    @Test
    fun `a moment opens the pickers on its own local day and time, and comes back unchanged`() {
        val newYork = ZoneId.of("America/New_York")
        // 9:30 pm in New York on Aug 4 is already Aug 5 in UTC: the case a wrong zone gets wrong.
        val ms = java.time.ZonedDateTime.of(2026, 8, 4, 21, 30, 0, 0, newYork).toInstant().toEpochMilli()
        val (hour, minute) = instantHourMinute(ms, newYork)

        assertEquals(21 to 30, hour to minute)
        assertEquals(ms, pickedInstant(pickerDateMillis(ms, newYork), hour, minute, newYork))
    }

    @Test
    fun `the date picker opens on midnight UTC of the person's local day, in any zone`() {
        val aug4 = java.time.LocalDate.of(2026, 8, 4).atStartOfDay(java.time.ZoneOffset.UTC).toInstant().toEpochMilli()
        for (name in listOf("America/New_York", "Pacific/Auckland", "UTC")) {
            val zone = ZoneId.of(name)
            val morning = java.time.ZonedDateTime.of(2026, 8, 4, 7, 15, 0, 0, zone).toInstant().toEpochMilli()
            val night = java.time.ZonedDateTime.of(2026, 8, 4, 23, 45, 0, 0, zone).toInstant().toEpochMilli()

            assertEquals(aug4, pickerDateMillis(morning, zone), "$name morning")
            assertEquals(aug4, pickerDateMillis(night, zone), "$name night")
        }
    }

    @Test
    fun `a count keeps a trailing point so 1 point 5 can be typed one character at a time`() {
        assertEquals(1.0, parseCount("1."))
        assertEquals(1.5, parseCount("1.5"))
        assertEquals(0.5, parseCount(".5"))
        assertEquals(7.0, parseCount("7abc"))
        assertEquals(0.0, parseCount("0"))
    }

    @Test
    fun `an empty or non-numeric count is no value, not zero`() {
        assertNull(parseCount(""))
        assertNull(parseCount("abc"))
        assertNull(parseCount("."))
    }

    @Test
    fun `cycle and phased defaults use the local civil date in the given zone`() {
        val newYork = ZoneId.of("America/New_York")
        // 2026-08-05T02:00:00Z is still 2026-08-04 22:00 in New York.
        val ms = ZonedDateTime.of(2026, 8, 4, 22, 0, 0, 0, newYork).toInstant().toEpochMilli()

        assertEquals("2026-08-04", defaultAnchorDate(ms, newYork))
        assertEquals("2026-08-05", defaultAnchorDate(ms, ZoneOffset.UTC))

        val cycle = defaultSchedule(ScheduleType.Cycle, ms, newYork) as CycleTimes
        assertEquals("2026-08-04", cycle.anchorDate)
        assertTrue(isWellFormedSchedule(cycle))

        val phased = defaultSchedule(ScheduleType.Phased, ms, newYork) as PhasedTimes
        assertEquals("2026-08-04", phased.anchorDate)
        assertEquals(listOf(PhaseRule(durationDays = 5, times = listOf("09:00"))), phased.phases)
        assertTrue(isWellFormedSchedule(phased))
    }

    @Test
    fun `civil date validation and date-picker UTC millis conversion round-trip cleanly`() {
        assertTrue(isValidCivilDate("2026-08-06"))
        assertTrue(isValidCivilDate("2024-02-29"))
        assertFalse(isValidCivilDate("2026-02-29"))
        assertFalse(isValidCivilDate("2026-8-6"))
        assertFalse(isValidCivilDate("not-a-date"))

        val millis = LocalDate.of(2026, 8, 6).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
        assertEquals(millis, civilDateToPickerMillis("2026-08-06"))
        assertNull(civilDateToPickerMillis("bad"))
        assertEquals("2026-08-06", pickerMillisToCivilDate(millis))
    }

    @Test
    fun `optional dose units accept blank as null, positive numbers, and flag invalid non-blank input as zero`() {
        assertNull(parseOptionalDoseUnitsInput(""))
        assertNull(parseOptionalDoseUnitsInput("   "))
        assertEquals(2.5, parseOptionalDoseUnitsInput(" 2.5 "))
        assertEquals(1.0, parseOptionalDoseUnitsInput("1."))
        assertEquals(0.0, parseOptionalDoseUnitsInput("0"))
        assertEquals(0.0, parseOptionalDoseUnitsInput("-2"))
        assertEquals(0.0, parseOptionalDoseUnitsInput("abc"))
    }
}
