package com.taskrx.core.domain

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.parseJsonObject
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import uniffi.taskrx_core.isWellFormedSchedule as ffiIsWellFormedSchedule
import uniffi.taskrx_core.parseScheduleTimes as ffiParseScheduleTimes
import uniffi.taskrx_core.scheduleToEventJson as ffiScheduleToEventJson
import uniffi.taskrx_core.serializeScheduleTimes as ffiSerializeScheduleTimes

/** `DailyTimes(IReadOnlyList<TimeOnly> Times)` — fixed local times every day. */
data class DailyTimes(
    /** Local wall-clock times as `"HH:MM"`. */
    val times: List<String>,
) : ScheduleTimes

/** `IntervalTimes(int Hours, DateTimeOffset StartAtUtc)` — every N hours. */
data class IntervalTimes(
    val hours: Int,
    /** Unix ms of the first occurrence (C# `StartAtUtc`). */
    val startAt: Long,
) : ScheduleTimes

/** `WeeklyTimes(IReadOnlyList<DayOfWeek> DaysOfWeek, IReadOnlyList<TimeOnly> Times)`. */
data class WeeklyTimes(
    /** Day indices, Sunday = 0 … Saturday = 6, as in C#'s `DayOfWeek` and JS `Date.getDay()`. */
    val daysOfWeek: List<Int>,
    /** Local wall-clock times as `"HH:MM"`, applied on each selected day. */
    val times: List<String>,
) : ScheduleTimes

/** `MonthlyTimes(DaysOfMonth, Times)` — fixed days of the month, at fixed local times. */
data class MonthlyTimes(
    /** Dates of the month, 1..31, inclusive. */
    val daysOfMonth: List<Int>,
    /** Local wall-clock times as `"HH:MM"`, applied on each selected date. */
    val times: List<String>,
) : ScheduleTimes

/** A single moment, and then never again. */
data class OnceTimes(
    /** Unix ms of the one moment this Reminder comes due. */
    val at: Long,
) : ScheduleTimes

/** No schedule at all — the Backlog. */
data object NoneTimes : ScheduleTimes

/** A medication taken when it is needed, not at set times. */
data class AsNeededTimes(
    val minGapMinutes: Int,
    val maxPer24h: Int? = null,
) : ScheduleTimes

/** One finite stage in a [PhasedTimes] regimen. */
data class PhaseRule(
    val durationDays: Int,
    /** Local wall-clock times as `"HH:MM"`; empty represents a rest/off stage. */
    val times: List<String>,
    val doseUnits: Double? = null,
)

/** Repeating active/off calendar cycle anchored on a civil `"YYYY-MM-DD"` date. */
data class CycleTimes(
    val anchorDate: String,
    val activeDays: Int,
    val offDays: Int,
    val times: List<String>,
    val doseUnits: Double? = null,
) : ScheduleTimes

/** Ordered finite stages anchored on a civil `"YYYY-MM-DD"` date. */
data class PhasedTimes(
    val anchorDate: String,
    val phases: List<PhaseRule>,
) : ScheduleTimes

sealed interface ScheduleTimes

fun dailyTimes(times: List<String>): DailyTimes = DailyTimes(times.toList())

fun intervalTimes(hours: Int, startAt: Long): IntervalTimes = IntervalTimes(hours, startAt)

fun weeklyTimes(daysOfWeek: List<Int>, times: List<String>): WeeklyTimes =
    WeeklyTimes(daysOfWeek.toList(), times.toList())

fun monthlyTimes(daysOfMonth: List<Int>, times: List<String>): MonthlyTimes =
    MonthlyTimes(daysOfMonth.toList(), times.toList())

/** The month dates a schedule may name: the 1st to the 31st, not all of which every month has. */
val DAYS_OF_MONTH: IntRange = 1..31

fun onceTimes(at: Long): OnceTimes = OnceTimes(at)

fun noneTimes(): NoneTimes = NoneTimes

fun asNeededTimes(minGapMinutes: Int, maxPer24h: Int? = null): AsNeededTimes = AsNeededTimes(minGapMinutes, maxPer24h)

fun cycleTimes(
    anchorDate: String,
    activeDays: Int,
    offDays: Int,
    times: List<String>,
    doseUnits: Double? = null,
): CycleTimes = CycleTimes(anchorDate, activeDays, offDays, times.toList(), doseUnits)

fun phasedTimes(
    anchorDate: String,
    phases: List<PhaseRule>,
): PhasedTimes = PhasedTimes(anchorDate, phases.map { it.copy(times = it.times.toList()) })

/** Whether a schedule carries what its own variant needs to produce Occurrences. */
fun isWellFormedSchedule(schedule: ScheduleTimes): Boolean =
    ffiIsWellFormedSchedule(schedule.toFfi())

/** Serializes [schedule] to the C#/Expo `$type` wire shape via `taskrx_core`. */
fun serializeScheduleTimes(schedule: ScheduleTimes): JsonObject =
    parseJsonObject(ffiCall { ffiSerializeScheduleTimes(schedule.toFfi()) })

/** Reads the wire shape back into the domain union, or null when malformed. */
fun parseScheduleTimes(value: JsonElement?): ScheduleTimes? =
    ffiParseScheduleTimes(value?.toString())?.toDomain()

/** Serializes [schedule] to the E2EE event JSON shape (`{"type": ...}`) via `taskrx_core`. */
fun scheduleToEventJson(schedule: ScheduleTimes): JsonObject =
    parseJsonObject(ffiCall { ffiScheduleToEventJson(schedule.toFfi()) })
