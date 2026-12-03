package com.taskrx.core.notices

import com.taskrx.core.domain.MoveRefusal
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import uniffi.taskrx_core.noticeText as ffiNoticeText
import uniffi.taskrx_core.occurrenceOptionsAround as ffiOccurrenceOptionsAround
import uniffi.taskrx_core.proposalForReading as ffiProposalForReading
import uniffi.taskrx_core.proposalsFor as ffiProposalsFor
import uniffi.taskrx_core.ruleMatches as ffiRuleMatches

sealed interface ProposalRefusal {
    data object NoOccurrence : ProposalRefusal
    data class Move(val reason: MoveRefusal) : ProposalRefusal
}

data class Proposal(
    val reminder: Reminder,
    val from: Long?,
    val to: Long,
    val date: LocalDate,
    val time: LocalTime?,
    val matchedText: String,
    val refusal: ProposalRefusal?,
) {
    /** Whether the person can confirm this move. */
    val applies: Boolean get() = from != null && refusal == null
}

/** The proposals every task's rules make for [notice], in the order the tasks were given. */
fun proposalsFor(
    notice: Notice,
    reminders: List<Reminder>,
    instances: List<ReminderInstance>,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): List<Proposal> {
    val byId = reminders.associateBy { it.id }
    return ffiCall {
        ffiProposalsFor(
            notice = notice.toFfi(),
            reminders = reminders.map(Reminder::toFfi),
            instances = instances.map(ReminderInstance::toFfi),
            now = now,
            zoneId = zone.id,
        )
    }.map { it.toDomain(byId.getValue(it.reminderId)) }
}

/** The move [notice] asks of [reminder], with [reading] already read. */
@Suppress("UNUSED_PARAMETER")
fun proposalFor(
    notice: Notice,
    reminder: Reminder,
    instances: List<ReminderInstance>,
    now: Long,
    zone: ZoneId,
    reading: ReadDate.Found,
    source: Long? = null,
): Proposal =
    ffiCall {
        ffiProposalForReading(
            reminder = reminder.toFfi(),
            instances = instances.map(ReminderInstance::toFfi),
            now = now,
            zoneId = zone.id,
            date = reading.date.toFfi(),
            time = reading.time?.toFfi(),
            matchedText = reading.matchedText,
            source = source,
        )
    }.toDomain(reminder)

/** The moments around [around] the screen offers as "a different occurrence". */
fun occurrenceOptionsAround(
    reminder: Reminder,
    around: Long,
    zone: ZoneId = ZoneId.systemDefault(),
    before: Int = 3,
    after: Int = 3,
): List<Long> = ffiCall { ffiOccurrenceOptionsAround(reminder.toFfi(), around, zone.id, before, after) }

/** Whether [rule] admits [notice]: same source, and one of its terms (if any) in the kept words. */
fun NoticeRule.matches(notice: Notice): Boolean = ffiRuleMatches(toFfi(), notice.toFfi())

/** The words a notice is matched and read from: its subject and the sentence kept from its body. */
fun noticeText(notice: Notice): String = ffiNoticeText(notice.toFfi())
